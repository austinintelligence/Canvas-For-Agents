use crate::app::AppError;
use crate::config;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
pub const SCHEMA_VERSION: &str = "canvas.student-context.v1";
const FILE_NAME: &str = "student-context.json";
const LOCK_SUFFIX: &str = ".lock";
const LOCK_RETRIES: usize = 64;
const LOCK_STALE_AFTER: Duration = Duration::from_secs(30);
const MAX_CONTEXT_BYTES: u64 = 1024 * 1024;
const MAX_HINT_CHARS: usize = 128;
const MAX_ALIASES_PER_COURSE: usize = 16;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct CourseFact {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aliases: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub teacher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub period: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<u64>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct StudentProfileContext {
    pub profile: String,
    pub base_url: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub courses: Vec<CourseFact>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct StudentContextFile {
    #[serde(default = "default_schema_version")]
    pub schema_version: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<StudentProfileContext>,
}
impl Default for StudentContextFile {
    fn default() -> Self {
        Self { schema_version: SCHEMA_VERSION.to_string(), profiles: Vec::new() }
    }
}
fn default_schema_version() -> String {
    SCHEMA_VERSION.to_string()
}
pub fn student_context_path() -> Option<PathBuf> {
    config::config_dir().map(|dir| dir.join(FILE_NAME))
}
pub fn load_student_context() -> Result<StudentContextFile, AppError> {
    let Some(path) = student_context_path() else {
        return Ok(StudentContextFile::default());
    };
    load_student_context_at(&path)
}
pub fn load_student_context_at(path: &Path) -> Result<StudentContextFile, AppError> {
    if !path.exists() {
        return Ok(StudentContextFile::default());
    }
    if fs::metadata(path)?.len() > MAX_CONTEXT_BYTES {
        return Err(AppError::Config("Student context exceeds its 1 MiB safety limit; move it aside and let Canvas rebuild it.".to_string()));
    }
    let text = fs::read_to_string(path)?;
    let context: StudentContextFile = serde_json::from_str(&text)?;
    if context.schema_version != SCHEMA_VERSION {
        return Err(AppError::Config(format!("Unsupported student context schema: {}", context.schema_version)));
    }
    Ok(context)
}
pub fn load_profile(profile: &str, base_url: &str) -> Result<Option<StudentProfileContext>, AppError> {
    Ok(load_student_context()?.profiles.into_iter().find(|item| item.profile == profile && item.base_url == base_url))
}
pub fn load_profile_at(path: &Path, profile: &str, base_url: &str) -> Result<Option<StudentProfileContext>, AppError> {
    Ok(load_student_context_at(path)?.profiles.into_iter().find(|item| item.profile == profile && item.base_url == base_url))
}
pub fn lookup_profile(profile: &str, base_url: &str) -> Result<Option<StudentProfileContext>, AppError> {
    load_profile(profile, base_url)
}
pub fn remember_course(profile: &str, base_url: &str, course: CourseFact) -> Result<StudentContextFile, AppError> {
    let Some(path) = student_context_path() else {
        return Err(AppError::Config("This computer does not provide a student context folder.".to_string()));
    };
    remember_course_at(&path, profile, base_url, course)
}
pub fn remember_courses(profile: &str, base_url: &str, courses: Vec<CourseFact>) -> Result<StudentContextFile, AppError> {
    let Some(path) = student_context_path() else {
        return Err(AppError::Config("This computer does not provide a student context folder.".to_string()));
    };
    let current = load_student_context_at(&path)?;
    let unchanged = current
        .profiles
        .iter()
        .find(|item| item.profile == profile && item.base_url == base_url)
        .is_some_and(|saved| courses.iter().all(|incoming| saved.courses.iter().any(|course| course.id == incoming.id && course.name == incoming.name && course.code == incoming.code && course.teacher == incoming.teacher && course.term == incoming.term && course.valid_from == incoming.valid_from && course.valid_to == incoming.valid_to)));
    if unchanged {
        return Ok(current);
    }
    with_lock(&path, || {
        let mut context = load_student_context_at(&path)?;
        let before = context.clone();
        let profile_index = ensure_profile(&mut context, profile, base_url);
        for mut course in courses {
            merge_course(&mut context.profiles[profile_index].courses, &mut course);
        }
        if context != before {
            write_student_context(&path, &context)?;
        }
        Ok(context)
    })
}
pub fn remember_course_at(path: &Path, profile: &str, base_url: &str, mut course: CourseFact) -> Result<StudentContextFile, AppError> {
    with_lock(path, || {
        let mut context = load_student_context_at(path)?;
        let profile_index = ensure_profile(&mut context, profile, base_url);
        merge_course(&mut context.profiles[profile_index].courses, &mut course);
        write_student_context(path, &context)?;
        Ok(context)
    })
}
pub fn remember_hint(profile: &str, base_url: &str, course_id: &str, alias: Option<&str>, period: Option<&str>, source: Option<&str>, confidence: Option<f32>) -> Result<StudentContextFile, AppError> {
    let Some(path) = student_context_path() else {
        return Err(AppError::Config("This computer does not provide a student context folder.".to_string()));
    };
    remember_hint_at(&path, profile, base_url, course_id, alias, period, source, confidence)
}
#[allow(clippy::too_many_arguments)]
pub fn remember_hint_at(path: &Path, profile: &str, base_url: &str, course_id: &str, alias: Option<&str>, period: Option<&str>, source: Option<&str>, confidence: Option<f32>) -> Result<StudentContextFile, AppError> {
    for (label, value) in [("alias", alias), ("period", period), ("source", source)] {
        if value.is_some_and(|value| value.chars().count() > MAX_HINT_CHARS) {
            return Err(AppError::InvalidInput(format!("student context {label} must be at most {MAX_HINT_CHARS} characters")));
        }
    }
    with_lock(path, || {
        let mut context = load_student_context_at(path)?;
        let profile_index = ensure_profile(&mut context, profile, base_url);
        let courses = &mut context.profiles[profile_index].courses;
        let course_index = courses.iter().position(|item| item.id.as_deref() == Some(course_id));
        let course = match course_index {
            Some(index) => &mut courses[index],
            None => {
                courses.push(CourseFact { id: Some(course_id.trim().to_string()), ..CourseFact::default() });
                courses.last_mut().expect("course was just pushed")
            }
        };
        if let Some(alias) = alias.filter(|value| !value.trim().is_empty()) {
            merge_alias(course, alias);
        }
        if let Some(period) = period.filter(|value| !value.trim().is_empty()) {
            course.period = Some(period.trim().to_string());
        }
        if let Some(source) = source.filter(|value| !value.trim().is_empty()) {
            course.source = Some(source.trim().to_string());
        }
        if confidence.is_some() {
            course.confidence = confidence;
        }
        course.updated_at = Some(now_seconds());
        write_student_context(path, &context)?;
        Ok(context)
    })
}
pub fn remember_alias(profile: &str, base_url: &str, course_id: &str, alias: &str) -> Result<StudentContextFile, AppError> {
    remember_hint(profile, base_url, course_id, Some(alias), None, None, None)
}
pub fn remember_alias_at(path: &Path, profile: &str, base_url: &str, course_id: &str, alias: &str) -> Result<StudentContextFile, AppError> {
    remember_hint_at(path, profile, base_url, course_id, Some(alias), None, None, None)
}
pub fn remember_period(profile: &str, base_url: &str, course_id: &str, period: &str) -> Result<StudentContextFile, AppError> {
    remember_hint(profile, base_url, course_id, None, Some(period), None, None)
}
pub fn remember_period_at(path: &Path, profile: &str, base_url: &str, course_id: &str, period: &str) -> Result<StudentContextFile, AppError> {
    remember_hint_at(path, profile, base_url, course_id, None, Some(period), None, None)
}
fn ensure_profile(context: &mut StudentContextFile, profile: &str, base_url: &str) -> usize {
    if let Some(index) = context.profiles.iter().position(|item| item.profile == profile && item.base_url == base_url) {
        return index;
    }
    context.profiles.push(StudentProfileContext { profile: profile.to_string(), base_url: base_url.to_string(), courses: Vec::new() });
    context.profiles.len() - 1
}
fn merge_course(courses: &mut Vec<CourseFact>, incoming: &mut CourseFact) {
    let index = courses.iter().position(|existing| (incoming.id.is_some() && existing.id == incoming.id) || (incoming.id.is_none() && ((incoming.code.is_some() && existing.code == incoming.code) || (incoming.name.is_some() && existing.name == incoming.name))));
    let Some(index) = index else {
        if incoming.updated_at.is_none() {
            incoming.updated_at = Some(now_seconds());
        }
        courses.push(incoming.clone());
        return;
    };
    let existing = &mut courses[index];
    let before = existing.clone();
    let requested_updated_at = incoming.updated_at.take();
    if incoming.aliases.is_some() {
        for alias in incoming.aliases.take().unwrap_or_default() {
            merge_alias(existing, &alias);
        }
    }
    merge_optional(&mut existing.id, incoming.id.take());
    merge_optional(&mut existing.name, incoming.name.take());
    merge_optional(&mut existing.code, incoming.code.take());
    merge_optional(&mut existing.teacher, incoming.teacher.take());
    merge_optional(&mut existing.period, incoming.period.take());
    merge_optional(&mut existing.term, incoming.term.take());
    merge_optional(&mut existing.valid_from, incoming.valid_from.take());
    merge_optional(&mut existing.valid_to, incoming.valid_to.take());
    merge_optional(&mut existing.source, incoming.source.take());
    if incoming.confidence.is_some() {
        existing.confidence = incoming.confidence;
    }
    if *existing != before {
        existing.updated_at = Some(requested_updated_at.unwrap_or_else(now_seconds));
    }
}
fn merge_optional<T>(current: &mut Option<T>, incoming: Option<T>) {
    if incoming.is_some() {
        *current = incoming;
    }
}
fn merge_alias(course: &mut CourseFact, alias: &str) {
    let alias = alias.trim();
    if alias.is_empty() {
        return;
    }
    let aliases = course.aliases.get_or_insert_with(Vec::new);
    if aliases.len() >= MAX_ALIASES_PER_COURSE {
        return;
    }
    if !aliases.iter().any(|existing| existing.eq_ignore_ascii_case(alias)) {
        aliases.push(alias.to_string());
    }
}
fn with_lock<T>(path: &Path, operation: impl FnOnce() -> Result<T, AppError>) -> Result<T, AppError> {
    let parent = path.parent().ok_or_else(|| AppError::Config("Student context path has no parent directory.".to_string()))?;
    fs::create_dir_all(parent)?;
    restrict_dir(parent);
    let lock_path = lock_path(path);
    let mut lock = None;
    for attempt in 0..LOCK_RETRIES {
        match OpenOptions::new().write(true).create_new(true).open(&lock_path) {
            Ok(file) => {
                restrict_file(&lock_path);
                lock = Some(file);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if stale_lock(&lock_path) {
                    let _ = fs::remove_file(&lock_path);
                    continue;
                }
                let delay = 2 + (attempt / 8).min(8) as u64;
                thread::sleep(Duration::from_millis(delay));
            }
            Err(error) => return Err(AppError::Io(error)),
        }
    }
    let Some(_lock) = lock else {
        return Err(AppError::Config("Student context is busy; retry the update.".to_string()));
    };
    let result = operation();
    let _ = fs::remove_file(&lock_path);
    result
}
fn write_student_context(path: &Path, context: &StudentContextFile) -> Result<(), AppError> {
    let parent = path.parent().ok_or_else(|| AppError::Config("Student context path has no parent directory.".to_string()))?;
    fs::create_dir_all(parent)?;
    restrict_dir(parent);
    let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let name = path.file_name().and_then(|value| value.to_str()).unwrap_or(FILE_NAME);
    let temporary = parent.join(format!(".{name}.tmp-{}-{sequence}", std::process::id()));
    let bytes = serde_json::to_vec(context)?;
    if bytes.len() as u64 > MAX_CONTEXT_BYTES {
        return Err(AppError::Config("Student context would exceed its 1 MiB safety limit.".to_string()));
    }
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
    restrict_file(&temporary);
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    if let Err(error) = crate::atomic::replace(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(AppError::Io(error));
    }
    restrict_file(path);
    Ok(())
}
fn lock_path(path: &Path) -> PathBuf {
    PathBuf::from(format!("{}{}", path.display(), LOCK_SUFFIX))
}
fn stale_lock(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    metadata.modified().ok().and_then(|modified| SystemTime::now().duration_since(modified).ok()).is_some_and(|age| age > LOCK_STALE_AFTER)
}
fn now_seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |duration| duration.as_secs())
}
fn restrict_dir(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o700);
            let _ = fs::set_permissions(path, permissions);
        }
    }
}
fn restrict_file(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o600);
            let _ = fs::set_permissions(path, permissions);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    fn test_path(label: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("canvas-student-context-{label}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("test directory");
        path.join(FILE_NAME)
    }
    #[test]
    fn roundtrip_keeps_versioned_course_facts() {
        let path = test_path("roundtrip");
        let course = CourseFact {
            id: Some("42".to_string()),
            name: Some("English III".to_string()),
            code: Some("ENG3".to_string()),
            aliases: Some(vec!["English".to_string()]),
            teacher: Some("Teacher".to_string()),
            period: Some("4".to_string()),
            term: Some("2026-fall".to_string()),
            valid_from: Some("2026-08-01".to_string()),
            valid_to: Some("2026-12-20".to_string()),
            source: Some("canvas".to_string()),
            confidence: Some(1.0),
            updated_at: Some(7),
        };
        let written = remember_course_at(&path, "main", "https://school.example", course.clone()).expect("write context");
        let loaded = load_student_context_at(&path).expect("read context");
        assert_eq!(written, loaded);
        assert_eq!(loaded.schema_version, SCHEMA_VERSION);
        assert_eq!(loaded.profiles[0].courses[0], course);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
    #[test]
    fn profile_and_base_url_isolation_is_exact() {
        let path = test_path("isolation");
        remember_course_at(&path, "main", "https://one.example", CourseFact { id: Some("one".to_string()), ..CourseFact::default() }).expect("first profile");
        remember_course_at(&path, "main", "https://two.example", CourseFact { id: Some("two".to_string()), ..CourseFact::default() }).expect("second base url");
        remember_course_at(&path, "other", "https://one.example", CourseFact { id: Some("other".to_string()), ..CourseFact::default() }).expect("second profile");
        assert_eq!(load_student_context_at(&path).expect("read").profiles.len(), 3);
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
    #[test]
    fn concurrent_hints_merge_without_corrupt_json() {
        let path = Arc::new(test_path("concurrent"));
        let mut workers = Vec::new();
        for index in 0..12 {
            let path = Arc::clone(&path);
            workers.push(thread::spawn(move || {
                let alias = format!("period-{index}");
                remember_alias_at(&path, "main", "https://school.example", "42", &alias).expect("concurrent update");
            }));
        }
        for worker in workers {
            worker.join().expect("worker");
        }
        let loaded = load_student_context_at(&path).expect("valid JSON");
        let aliases = loaded.profiles[0].courses[0].aliases.as_ref().unwrap();
        assert_eq!(aliases.len(), 12);
        let text = fs::read_to_string(&*path).expect("context bytes");
        assert!(serde_json::from_str::<StudentContextFile>(&text).is_ok());
        let _ = fs::remove_dir_all(path.parent().unwrap());
    }
    #[test]
    fn serialized_context_has_no_credential_fields() {
        let context = StudentContextFile { schema_version: SCHEMA_VERSION.to_string(), profiles: vec![StudentProfileContext { profile: "main".to_string(), base_url: "https://school.example".to_string(), courses: vec![CourseFact { id: Some("42".to_string()), source: Some("canvas".to_string()), ..CourseFact::default() }] }] };
        let text = serde_json::to_string(&context).expect("serialize");
        for forbidden in ["token", "session_url", "cookie", "password"] {
            assert!(!text.contains(forbidden), "found {forbidden} in {text}");
        }
    }
    #[test]
    fn oversized_context_and_hints_are_rejected() {
        let path = test_path("oversized");
        fs::write(&path, vec![b'x'; MAX_CONTEXT_BYTES as usize + 1]).expect("oversized file");
        assert!(matches!(load_student_context_at(&path), Err(AppError::Config(_))));
        let hint_path = test_path("long-hint");
        assert!(matches!(remember_hint_at(&hint_path, "default", "https://school.test", "1", Some(&"x".repeat(MAX_HINT_CHARS + 1)), None, None, Some(1.0)), Err(AppError::InvalidInput(_))));
    }
}
