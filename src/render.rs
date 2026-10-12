use crate::app::AppError;
use crate::model::{Artifact, ConflictMode, EntityRef, FileStamp, PlanRecord};
use scraper::{Html, Selector};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use tokio::fs;
use tokio::io::AsyncReadExt;
use uuid::Uuid;
/// HTML to readable text that keeps paragraph, line-break, and list structure.
pub fn plain_text(html: &str) -> String {
    let html = remove_html_blocks(html);
    if !html.contains('<') {
        return tidy_text(&html.replace(['\r', '\n'], BLOCK_BREAK_STR));
    }
    let document = Html::parse_fragment(&mark_block_boundaries(&html));
    let text = document.root_element().text().collect::<String>();
    tidy_text(&text)
}
/// Private-use sentinel for a block boundary; it survives HTML parsing and whitespace collapsing.
const BLOCK_BREAK: char = '\u{E000}';
const BLOCK_BREAK_STR: &str = "\u{E000}";
/// Insert a block-break sentinel at tags that start or end a visual line.
fn mark_block_boundaries(html: &str) -> String {
    const BREAKING: &[&str] = &["br", "p", "div", "li", "ul", "ol", "tr", "table", "h1", "h2", "h3", "h4", "h5", "h6", "blockquote", "pre", "hr", "section", "article", "header", "footer"];
    let mut output = String::with_capacity(html.len() + 64);
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        output.push_str(&rest[..start]);
        let tag = &rest[start + 1..];
        let closing = tag.starts_with('/');
        let name = tag.trim_start_matches('/').split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("").to_ascii_lowercase();
        // Line-level elements break before they open; paragraph-level ones also after they close,
        // so `</p><p>` leaves a blank line while `</li><li>` does not.
        const LINE_LEVEL: &[&str] = &["br", "li", "tr", "div", "hr"];
        if BREAKING.contains(&name.as_str()) && !(closing && LINE_LEVEL.contains(&name.as_str())) {
            output.push(BLOCK_BREAK);
            if name == "li" && !closing {
                output.push_str("- ");
            }
        }
        output.push('<');
        rest = tag;
    }
    output.push_str(rest);
    output
}
/// Collapse runs of whitespace within lines, turn sentinels into newlines, and keep at most one blank line.
fn tidy_text(text: &str) -> String {
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut lines = Vec::new();
    let mut blank_run = 0;
    for line in collapsed.split(BLOCK_BREAK).map(str::trim) {
        if line.is_empty() {
            blank_run += 1;
            if blank_run == 1 && !lines.is_empty() {
                lines.push("");
            }
            continue;
        }
        if blank_run == 0 && lines.last().is_some_and(|last: &&str| last.is_empty()) {
            lines.pop();
        }
        blank_run = 0;
        lines.push(line);
    }
    while lines.last().is_some_and(|last| last.is_empty()) {
        lines.pop();
    }
    lines.join("\n")
}
pub fn compact_text(value: &str, max: usize) -> String {
    truncate(&plain_text(value), max)
}
pub fn related_links(html: &str) -> Vec<Value> {
    let document = Html::parse_fragment(&remove_html_blocks(html));
    let Ok(selector) = Selector::parse("a[href], [data-api-endpoint]") else {
        return Vec::new();
    };
    document
        .select(&selector)
        .filter_map(|element| {
            let value = element.value();
            let href = value.attr("href").or_else(|| value.attr("data-api-endpoint"))?;
            let lower_href = href.trim_start().to_ascii_lowercase();
            if lower_href.starts_with("javascript:") || lower_href.starts_with("data:") || lower_href.starts_with("vbscript:") {
                return None;
            }
            let label = element.text().collect::<Vec<_>>().join(" ");
            let mut link = serde_json::json!({
                "label": scrub_string(&collapse_whitespace(&label)),
                "url": scrub_string(href)
            });
            // Canvas's editor stamps file and page links with an API endpoint. It carries no signature,
            // so it survives redaction even when the visible href (with `verifier=`) does not.
            if let Some(endpoint) = value.attr("data-api-endpoint").filter(|endpoint| Some(*endpoint) != Some(href)) {
                link["api_endpoint"] = Value::String(scrub_string(endpoint));
            }
            Some(link)
        })
        .take(24)
        .collect()
}
pub fn normalize_value(value: Value) -> Value {
    match value {
        Value::Array(values) => Value::Array(values.into_iter().map(normalize_value).collect()),
        Value::Object(object) => {
            let mut normalized = Map::new();
            for (key, value) in object {
                if value.is_null() {
                    continue;
                }
                if is_sensitive_key(&key) {
                    continue;
                }
                if matches!(key.as_str(), "body" | "description" | "message" | "html" | "syllabus_body")
                    && let Some(text) = value.as_str()
                {
                    let related = related_links(text);
                    normalized.insert(key, Value::String(scrub_string(&plain_text(text))));
                    if !related.is_empty() {
                        normalized.insert("related_links".to_string(), Value::Array(related));
                    }
                    continue;
                }
                normalized.insert(key, normalize_value(value));
            }
            Value::Object(normalized)
        }
        Value::String(value) => Value::String(scrub_string(&value)),
        other => other,
    }
}
pub fn select_value(value: Value, fields: &[String]) -> Value {
    let Value::Object(object) = value else {
        return value;
    };
    let mut selected = Map::new();
    for field in fields {
        let field = field.trim();
        if field.is_empty() {
            continue;
        }
        let alias = match field.to_ascii_lowercase().as_str() {
            "title" => Some("name"),
            "due" => Some("due_at"),
            "status" => Some("workflow_state"),
            "feedback" => Some("submission_comments"),
            "score" => Some("grade"),
            _ => None,
        };
        let value = nested_get(&object, field);
        let value = value.or_else(|| if matches!(field.to_ascii_lowercase().as_str(), "status" | "score" | "feedback") { object.get("submission").and_then(|submission| alias.and_then(|key| submission.get(key))) } else { None }).or_else(|| alias.and_then(|key| object.get(key)));
        if let Some(value) = value {
            selected.insert(field.to_string(), value.clone());
        }
    }
    Value::Object(selected)
}
fn nested_get<'a>(object: &'a Map<String, Value>, path: &str) -> Option<&'a Value> {
    let mut current: Option<&Value> = None;
    for (index, part) in path.split('.').enumerate() {
        if index == 0 {
            current = object.get(part);
        } else {
            current = current.and_then(|value| value.get(part));
        }
    }
    current
}
pub fn project_value(value: Value, fields: &[String], limit: usize) -> Value {
    match value {
        Value::Array(values) => Value::Array(values.into_iter().take(limit).map(|value| if fields.is_empty() { normalize_value(value) } else { select_value(normalize_value(value), fields) }).collect()),
        value if fields.is_empty() => normalize_value(value),
        value => select_value(normalize_value(value), fields),
    }
}
pub fn normalize_name(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase()
}
pub fn match_score(query: &str, value: &Value) -> usize {
    if query.trim().is_empty() {
        return 1;
    }
    let query = normalize_name(query);
    let title = normalize_name(value.get("title").and_then(Value::as_str).unwrap_or(""));
    let course = normalize_name(value.get("course").and_then(Value::as_str).unwrap_or(""));
    let summary = normalize_name(value.get("summary").and_then(Value::as_str).unwrap_or(""));
    if title == query {
        return 100;
    }
    if title.contains(&query) {
        return 80;
    }
    if course.contains(&query) {
        return 60;
    }
    if summary.contains(&query) {
        return 40;
    }
    let words = query.split_whitespace().collect::<Vec<_>>();
    let hits = words.iter().filter(|word| title.contains(**word) || course.contains(**word) || summary.contains(**word)).count();
    if hits == words.len() {
        return 25;
    }
    // Typo tolerance: every query word is an exact or near match for some word in the item.
    let item_words = [title.as_str(), course.as_str(), summary.as_str()].into_iter().flat_map(|text| text.split(|c: char| !c.is_alphanumeric())).filter(|word| !word.is_empty()).collect::<Vec<_>>();
    let fuzzy_hits = words.iter().filter(|word| item_words.iter().any(|candidate| is_typo_of(candidate, word))).count();
    if fuzzy_hits == words.len() {
        15
    } else if hits > 0 || fuzzy_hits > 0 {
        10
    } else {
        0
    }
}
/// True when `candidate` equals `term` or is within a length-scaled number of edits
/// (0 for three characters or fewer, 1 for four or five, 2 for longer words).
pub(crate) fn is_typo_of(candidate: &str, term: &str) -> bool {
    let term_chars = term.chars().count();
    let allowed = match term_chars {
        0..=3 => 0,
        4..=5 => 1,
        _ => 2,
    };
    if candidate.chars().count().abs_diff(term_chars) > allowed {
        return false;
    }
    candidate == term || (allowed > 0 && typo_distance(&candidate.to_lowercase(), &term.to_lowercase()) <= allowed)
}
/// Optimal-string-alignment distance: Levenshtein plus adjacent transpositions ("interveiw" -> 1).
pub(crate) fn typo_distance(left: &str, right: &str) -> usize {
    let (a, b) = (left.chars().collect::<Vec<_>>(), right.chars().collect::<Vec<_>>());
    let width = b.len() + 1;
    let mut rows = vec![0_usize; (a.len() + 1) * width];
    for (j, cell) in rows.iter_mut().take(width).enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        rows[i * width] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[(i - 1) * width + j] + 1).min(rows[i * width + j - 1] + 1).min(rows[(i - 1) * width + j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[(i - 2) * width + j - 2] + 1);
            }
            rows[i * width + j] = best;
        }
    }
    rows[a.len() * width + b.len()]
}
pub fn search_results(query: &str, state: Option<&str>, ranked: &[(usize, Value)]) -> String {
    let heading = if let Some(state) = state {
        format!("{} {}", title_case(state), ranked.len())
    } else if query.is_empty() {
        format!("Canvas results — {}", ranked.len())
    } else {
        format!("Results for \"{query}\" — {}", ranked.len())
    };
    if ranked.is_empty() {
        return format!("{heading}\n\nNothing matched. Try a course name, a narrower target, or a different view.");
    }
    let mut output = heading;
    for (_, item) in ranked {
        output.push_str(&format!("\n{}", brief_line(item)));
    }
    output
}
pub fn agenda_results(date: chrono::NaiveDate, data: &Value) -> String {
    let assignments = data.get("assignments").and_then(Value::as_array).map_or(&[][..], |values| values.as_slice());
    let calendar = data.get("calendar").and_then(Value::as_array).map_or(&[][..], |values| values.as_slice());
    let mut output = format!("Assignments for {date} — {}", assignments.len());
    if assignments.is_empty() {
        output.push_str("\nNothing is due in the assignment list.");
    } else {
        for item in assignments {
            output.push_str(&format!("\n{}", brief_line(item)));
        }
    }
    if !calendar.is_empty() {
        output.push_str(&format!("\n\nCalendar and reminders — {}", calendar.len()));
        for item in calendar {
            output.push_str(&format!("\n{}", brief_line(item)));
        }
    }
    output
}
pub fn review_results(from: chrono::NaiveDate, to: chrono::NaiveDate, data: &Value) -> String {
    let mut output = format!("Canvas review — {from} through {to}");
    for (key, label) in [("due", "Due in this range"), ("missing", "Missing work (any date)"), ("overdue", "Overdue work (any date)"), ("feedback", "Instructor feedback"), ("graded", "Graded"), ("calendar", "Calendar and reminders")] {
        let values = data.get("sections").and_then(|sections| sections.get(key)).and_then(Value::as_array).map_or(&[][..], |values| values.as_slice());
        if values.is_empty() {
            continue;
        }
        output.push_str(&format!("\n\n{label} — {}", values.len()));
        for item in values {
            output.push_str(&format!("\n{}", brief_line(item)));
        }
    }
    if output == format!("Canvas review — {from} through {to}") {
        output.push_str("\nNothing was found in these sections.");
    }
    output
}
pub fn maintenance_results(data: &Value) -> String {
    let checks = data.get("checks").and_then(Value::as_array).map_or(&[][..], |values| values.as_slice());
    let pass = checks.iter().filter(|check| check.get("status").and_then(Value::as_str) == Some("pass")).count();
    let warn = checks.iter().filter(|check| check.get("status").and_then(Value::as_str) == Some("warn")).count();
    let fail = checks.iter().filter(|check| check.get("status").and_then(Value::as_str) == Some("fail")).count();
    let mut output = format!("Plugin check — {pass} pass, {warn} warning(s), {fail} problem(s)");
    for check in checks {
        let status = check.get("status").and_then(Value::as_str).unwrap_or("unknown");
        let name = check.get("name").and_then(Value::as_str).unwrap_or("check");
        let detail = check.get("detail").and_then(Value::as_str).unwrap_or("");
        output.push_str(&format!("\n{status}: {name} — {detail}"));
    }
    output
}
pub fn read_results(records: &[Value], view: &crate::model::View) -> String {
    if records.is_empty() {
        return "Nothing matched that Canvas target.".to_string();
    }
    let mut output = String::new();
    for (index, record) in records.iter().enumerate() {
        if index > 0 {
            output.push_str("\n\n---\n\n");
        }
        let title = record.get("title").and_then(Value::as_str).unwrap_or("Canvas item");
        output.push_str(title);
        if let Some(reference) = record.get("reference").and_then(Value::as_str) {
            output.push_str(&format!("\nReference: {reference}"));
        }
        if matches!(view, crate::model::View::Full) {
            output.push_str("\n\nFull normalized snapshot is available in the structured result.");
        } else if let Some(data) = record.get("data") {
            output.push_str(&format!("\n\n{}", format_value(data, view)));
        }
    }
    output
}
pub fn saved_results(artifacts: &[Artifact]) -> String {
    if artifacts.is_empty() {
        return "Nothing was saved.".to_string();
    }
    let total: u64 = artifacts.iter().map(|artifact| artifact.bytes).sum();
    let mut output = format!("Saved {} item{} — {}", artifacts.len(), if artifacts.len() == 1 { "" } else { "s" }, human_bytes(total));
    for artifact in artifacts {
        output.push_str(&format!("\n{} — {}", artifact.path, artifact.kind));
    }
    output
}
pub fn plan_preview(plan: &PlanRecord) -> String {
    let mut output = format!("Plan {}\nExpires in 15 minutes\n\nNo Canvas change has been made.", plan.token);
    for (index, action) in plan.actions.iter().enumerate() {
        output.push_str(&format!("\n\n{}. {} {}", index + 1, title_case(&action.input.op), action.target.title));
        if let Some(file) = &action.file {
            output.push_str(&format!("\nFile: {} — {} — SHA-256 {}", file.path, human_bytes(file.bytes), &file.digest[..12]));
        }
        if let Some(text) = &action.input.text {
            output.push_str("\nText: ");
            output.push_str(&preview_text(text, 180));
        }
        if let Some(url) = &action.input.url {
            output.push_str(&format!("\nURL: {}", scrub_string(url)));
        }
        if !action.input.recipients.is_empty() {
            output.push_str(&format!("\nRecipients: {}", action.input.recipients.join(", ")));
        }
        if !action.input.set.is_empty() {
            output.push_str(&format!("\nChange: {}", action.input.set.iter().map(|(key, value)| format!("{key}={value}")).collect::<Vec<_>>().join(", ")));
        }
    }
    output
}
fn preview_text(value: &str, max: usize) -> String {
    let normalized = compact_text(value, usize::MAX);
    if normalized.len() <= max {
        return normalized;
    }
    let mut digest = Sha256::new();
    digest.update(value.as_bytes());
    format!("{} [truncated; chars={}; sha256={:x}]", truncate(&normalized, max), value.chars().count(), digest.finalize())
}
pub fn commit_results(values: &[Value]) -> String {
    let mut output = format!("Committed {} action{}", values.len(), if values.len() == 1 { "" } else { "s" });
    for (index, value) in values.iter().enumerate() {
        output.push_str(&format!("\n{}. {}", index + 1, value.get("target").and_then(Value::as_str).unwrap_or("Canvas item")));
    }
    output
}
pub fn json_as_text(value: &Value) -> String {
    serde_json::to_string_pretty(&normalize_value(value.clone())).unwrap_or_else(|_| "Canvas returned a result that could not be displayed.".to_string())
}
pub fn brief_line(item: &Value) -> String {
    let title = item.get("title").and_then(Value::as_str).unwrap_or("Untitled Canvas item");
    let course = item.get("course").and_then(Value::as_str).unwrap_or("");
    let mut line = if course.is_empty() { title.to_string() } else { format!("{course}: {title}") };
    if let Some(due) = item.get("due").and_then(Value::as_str).filter(|value| !value.is_empty()) {
        line.push_str(&format!(" — due {}", format_date(due)));
    }
    if let Some(points) = item.get("points").and_then(Value::as_f64) {
        line.push_str(&format!(" — {} pts", points));
    }
    if let Some(status) = item.get("status").and_then(Value::as_str).filter(|value| !value.is_empty()) {
        line.push_str(&format!(" — {status}"));
    }
    if let Some(state) = item.get("state").and_then(Value::as_str).filter(|value| !value.is_empty()) {
        line.push_str(&format!(" — {state}"));
    }
    if let Some(reference) = item.get("reference").and_then(Value::as_str) {
        line.push_str(&format!(" — {reference}"));
    }
    line
}
pub fn format_value(value: &Value, view: &crate::model::View) -> String {
    if matches!(view, crate::model::View::Full) {
        return serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
    }
    match value {
        Value::Object(object) => {
            let mut lines = Vec::new();
            for (key, value) in object {
                if matches!(key.as_str(), "id" | "updated_at" | "created_at") && matches!(view, crate::model::View::Brief) {
                    continue;
                }
                if value.is_null() || value.as_array().is_some_and(Vec::is_empty) {
                    continue;
                }
                let label = key.replace('_', " ").chars().filter(|character| !character.is_control()).collect::<String>();
                match value {
                    Value::String(text) if matches!(key.as_str(), "due" | "due_at" | "lock_at" | "unlock_at" | "start_at" | "end_at") => lines.push(format!("{}: {}", title_case(&label), format_date(text))),
                    Value::String(text) if text.len() > 160 => lines.push(format!("{}: {}", title_case(&label), truncate(text, 160))),
                    Value::Object(_) | Value::Array(_) => lines.push(format!("{}: {}", title_case(&label), truncate(&json_as_text(value), 900))),
                    _ => lines.push(format!("{}: {}", title_case(&label), value)),
                }
            }
            lines.join("\n")
        }
        Value::Array(values) => values.iter().map(|value| format_value(value, view)).collect::<Vec<_>>().join("\n"),
        Value::String(text) => text.to_string(),
        other => other.to_string(),
    }
}
/// A portable file name: no path separators, Windows-reserved characters or device names,
/// leading/trailing dots or spaces; bounded to 160 characters while keeping the extension.
pub fn safe_filename(raw: &str) -> String {
    let mut name = raw.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-").split_whitespace().collect::<Vec<_>>().join(" ");
    name.retain(|character| !character.is_control() && !matches!(character as u32, 0x200B | 0x202A..=0x202E | 0x2066..=0x2069 | 0xFEFF | 0xE0000..=0xE007F));
    let name = name.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
    let name = if name.is_empty() {
        "Canvas-item".to_string()
    } else if reserved {
        format!("Canvas-{name}")
    } else {
        name
    };
    const MAX_CHARS: usize = 160;
    if name.chars().count() <= MAX_CHARS {
        return name;
    }
    let extension = name.rsplit_once('.').map(|(_, extension)| extension).filter(|extension| !extension.is_empty() && extension.chars().count() <= 10).map(|extension| format!(".{extension}")).unwrap_or_default();
    let stem = name.chars().take(MAX_CHARS - extension.chars().count()).collect::<String>();
    format!("{}{extension}", stem.trim_end_matches(['.', ' ']))
}
pub async fn choose_path(root: &Path, name: &str, conflict: &ConflictMode) -> Result<PathBuf, AppError> {
    ensure_safe_destination(root).await?;
    let path = root.join(safe_filename(name));
    if !fs::try_exists(&path).await? || matches!(conflict, ConflictMode::Replace | ConflictMode::Skip) {
        return Ok(path);
    }
    let stem = path.file_stem().and_then(|value| value.to_str()).unwrap_or("Canvas-item");
    let extension = path.extension().and_then(|value| value.to_str()).map(|value| format!(".{value}")).unwrap_or_default();
    for index in 2..1000 {
        let candidate = root.join(format!("{stem} ({index}){extension}"));
        if !fs::try_exists(&candidate).await? {
            return Ok(candidate);
        }
    }
    Err(AppError::Io(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "could not choose a new local filename")))
}
pub async fn ensure_safe_destination(path: &Path) -> Result<(), AppError> {
    if path.as_os_str().is_empty() {
        return Err(AppError::InvalidInput("the local save folder cannot be empty".to_string()));
    }
    if path.components().any(|component| matches!(component, std::path::Component::ParentDir)) {
        return Err(AppError::InvalidInput("local paths cannot contain ..".to_string()));
    }
    let mut current = PathBuf::new();
    for component in path.components() {
        current.push(component.as_os_str());
        if let Ok(metadata) = std::fs::symlink_metadata(&current)
            && metadata.file_type().is_symlink()
        {
            return Err(AppError::InvalidInput("local paths cannot pass through symbolic links".to_string()));
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).await?;
    }
    Ok(())
}
pub async fn file_stamp(path: &Path) -> Result<FileStamp, AppError> {
    if fs::symlink_metadata(path).await?.file_type().is_symlink() {
        return Err(AppError::InvalidInput("the local action file cannot be a symbolic link".to_string()));
    }
    let metadata = fs::metadata(path).await?;
    if !metadata.is_file() {
        return Err(AppError::InvalidInput("the local action file must be a regular file".to_string()));
    }
    let mut file = fs::File::open(path).await?;
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).await?;
        if read == 0 {
            break;
        }
        digest.update(&buffer[..read]);
    }
    Ok(FileStamp { path: path.to_string_lossy().to_string(), bytes: metadata.len(), digest: format!("{:x}", digest.finalize()) })
}
pub async fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), AppError> {
    ensure_safe_destination(path).await?;
    let temporary = path.with_file_name(format!(".{}.canvas-write-{}", path.file_name().and_then(|name| name.to_str()).unwrap_or("output"), Uuid::new_v4()));
    fs::write(&temporary, bytes).await?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600)).await?;
    }
    if let Err(error) = crate::atomic::replace(&temporary, path) {
        let _ = fs::remove_file(&temporary).await;
        return Err(AppError::Io(error));
    }
    Ok(())
}
pub fn parse_reference(raw: &str) -> Option<EntityRef> {
    let parts = raw.split('/').collect::<Vec<_>>();
    let course_id = parts.iter().find_map(|part| part.strip_prefix("course:").map(ToOwned::to_owned)).filter(|id| safe_segment(id));
    if let (Some(module), Some(item)) = (parts.iter().find_map(|part| part.strip_prefix("module:")), parts.iter().find_map(|part| part.strip_prefix("item:")))
        && safe_segment(module)
        && safe_segment(item)
    {
        return Some(EntityRef { kind: "module-item".to_string(), id: item.to_string(), course_id: course_id.clone(), title: raw.to_string(), endpoint: course_id.map(|course| format!("/api/v1/courses/{course}/modules/{module}/items/{item}"))? });
    }
    let (kind, id) = parts
        .iter()
        .find_map(|part| {
            let (kind, id) = part.split_once(':')?;
            if kind.eq_ignore_ascii_case("course") { None } else { Some((kind.to_ascii_lowercase(), id.to_string())) }
        })
        .or_else(|| parts.first()?.split_once(':').map(|(kind, id)| (kind.to_ascii_lowercase(), id.to_string())))?;
    if id.is_empty() || !safe_segment(&id) {
        return None;
    }
    let course_id = if kind == "course" { Some(id.clone()) } else { course_id };
    let endpoint = match kind.as_str() {
        "course" => format!("/api/v1/courses/{id}"),
        "assignment" => course_id.as_ref().map(|course| format!("/api/v1/courses/{course}/assignments/{id}"))?,
        "module" => course_id.as_ref().map(|course| format!("/api/v1/courses/{course}/modules/{id}"))?,
        "module-item" => return None,
        "page" => course_id.as_ref().map(|course| format!("/api/v1/courses/{course}/pages/{id}"))?,
        "file" => format!("/api/v1/files/{id}"),
        "discussion" => course_id.as_ref().map(|course| format!("/api/v1/courses/{course}/discussion_topics/{id}"))?,
        "submission" => course_id.as_ref().map(|course| format!("/api/v1/courses/{course}/assignments/{id}/submissions/self"))?,
        _ => return None,
    };
    Some(EntityRef { kind, id, course_id, title: raw.to_string(), endpoint })
}
/// A course-less `kind:id` reference (as emitted by snapshot search and change feeds).
/// Returns `(kind, id)` so the caller can look the ID up across the student's courses.
pub fn short_reference(raw: &str) -> Option<(&'static str, &str)> {
    let (kind, id) = raw.trim().split_once(':')?;
    let kind = ["assignment", "page", "discussion", "module", "file"].into_iter().find(|known| kind.eq_ignore_ascii_case(known))?;
    (safe_segment(id) && !id.contains('/')).then_some((kind, id))
}
pub fn parse_canvas_url(raw: &str, base_url: &str) -> Result<Option<EntityRef>, AppError> {
    let url = match url::Url::parse(raw) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => url,
        _ => return Ok(None),
    };
    let base = url::Url::parse(base_url)?;
    if url.scheme() != base.scheme() || url.host_str() != base.host_str() || url.port_or_known_default() != base.port_or_known_default() {
        return Err(AppError::Config("that link belongs to a different school".to_string()));
    }
    let segments = url.path_segments().map(|segments| segments.collect::<Vec<_>>()).unwrap_or_default();
    let courses = segments.iter().position(|segment| *segment == "courses");
    let Some(course_index) = courses else {
        return Ok(None);
    };
    let course_id = segments.get(course_index + 1).copied().unwrap_or_default();
    if course_id.is_empty() || !safe_segment(course_id) {
        return Ok(None);
    }
    let kind_map = [("assignments", "assignment"), ("modules", "module"), ("pages", "page"), ("files", "file"), ("discussion_topics", "discussion")];
    if let Some(index) = segments.iter().position(|segment| *segment == "modules")
        && let (Some(module_id), Some(items), Some(item_id)) = (segments.get(index + 1), segments.get(index + 2), segments.get(index + 3))
        && *items == "items"
        && safe_segment(module_id)
        && safe_segment(item_id)
    {
        return Ok(Some(EntityRef { kind: "module-item".to_string(), id: (*item_id).to_string(), course_id: Some(course_id.to_string()), title: format!("module:{module_id}/item:{item_id}"), endpoint: format!("/api/v1/courses/{course_id}/modules/{module_id}/items/{item_id}") }));
    }
    if segments.iter().position(|segment| *segment == "modules").is_some_and(|index| segments.get(index + 1) == Some(&"items")) {
        return Ok(None);
    }
    for (plural, kind) in kind_map {
        if let Some(index) = segments.iter().position(|segment| *segment == plural) {
            let id = segments.get(index + 1).copied().unwrap_or_default();
            if id.is_empty() || !safe_segment(id) {
                continue;
            }
            let endpoint = format!("/api/v1/courses/{course_id}/{plural}/{id}");
            return Ok(Some(EntityRef { kind: kind.to_string(), id: id.to_string(), course_id: Some(course_id.to_string()), title: format!("{kind}:{id}"), endpoint }));
        }
    }
    Ok(Some(EntityRef { kind: "course".to_string(), id: course_id.to_string(), course_id: Some(course_id.to_string()), title: format!("course:{course_id}"), endpoint: format!("/api/v1/courses/{course_id}") }))
}
pub fn ambiguity_message(target: &str, matches: &[EntityRef]) -> String {
    let mut output = format!("\"{target}\" matches {} Canvas items:", matches.len());
    for item in matches.iter().take(8) {
        output.push_str(&format!("\n{} — {}", item.title, item.key()));
    }
    output.push_str("\nSpecify the course, date, or reference.");
    output
}
pub fn next_link(header: &str) -> Option<String> {
    header.split(',').find_map(|part| {
        let is_next = part.split(';').any(|piece| {
            let value = piece.trim().split_once('=').filter(|(key, _)| key.eq_ignore_ascii_case("rel")).map(|(_, value)| value.trim_matches(['"', '\''])).unwrap_or_default();
            value.split_whitespace().any(|relation| relation.eq_ignore_ascii_case("next"))
        });
        if !is_next {
            return None;
        }
        part.trim().strip_prefix('<').and_then(|part| part.split('>').next()).map(ToOwned::to_owned)
    })
}
fn collapse_whitespace(value: &str) -> String {
    value.split_whitespace().map(|piece| piece.chars().filter(|character| !character.is_control()).collect::<String>()).filter(|piece| !piece.is_empty()).collect::<Vec<_>>().join(" ")
}
fn safe_segment(value: &str) -> bool {
    !value.is_empty() && !value.chars().all(|character| character == '.') && value.chars().all(|character| character.is_ascii_alphanumeric() || "-_.~".contains(character))
}
fn is_sensitive_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    let compact = key.replace(['_', '-'], "");
    key == "ics"
        || key == "token"
        || key.ends_with("_token")
        || key.contains("secure_params")
        || key.contains("access_token")
        || key.contains("refresh_token")
        || key.contains("client_secret")
        || key.contains("api_key")
        || key == "secret"
        || key == "password"
        || key.contains("session_token")
        || key.contains("csrf_token")
        || key.contains("authorization")
        || key.contains("cookie")
        || key.contains("preview_url")
        || key == "blob"
        // Institutional login and SIS identifiers are not needed by an agent (SPEC: minimize identifiers).
        || matches!(key.as_str(), "login_id" | "sis_user_id" | "sis_login_id" | "integration_id" | "lti_user_id")
        || matches!(compact.as_str(), "accesstoken" | "refreshtoken" | "clientsecret" | "apikey")
}
/// Remove secrets and invisible-text tricks from one string. A lone URL or path is judged
/// as a whole; prose is scanned token by token so one signed link does not erase the rest.
pub(crate) fn scrub_string(value: &str) -> String {
    let value = clean_characters(value);
    let lower = value.to_ascii_lowercase();
    if lower.contains("/feeds/calendars/") && !value.contains(char::is_whitespace) {
        return "[private calendar feed removed]".to_string();
    }
    if value.split_once(':').is_some_and(|(scheme, rest)| scheme.eq_ignore_ascii_case("bearer") && !rest.trim().is_empty()) || lower.contains("authorization: bearer ") {
        return "[bearer credential removed]".to_string();
    }
    if !value.contains(char::is_whitespace) && (value.starts_with('/') || lower.contains("://")) {
        if let Some((start, end)) = embedded_url_span(&value)
            && let Some(marker) = scrub_url_token(&value[start..end])
        {
            return format!("{}{}{}", &value[..start], marker, &value[end..]);
        }
        return scrub_url_token(&value).or_else(|| has_credential_param(&lower).then(|| "[credential-bearing text removed]".to_string())).unwrap_or(value);
    }
    let mut output = String::with_capacity(value.len());
    let mut previous_word = String::new();
    for piece in value.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end_matches(char::is_whitespace);
        let spacing = &piece[word.len()..];
        // A URL can sit inside markup such as `[label](https://...)`; redact the URL, keep its surroundings.
        if let Some((start, end)) = embedded_url_span(word)
            && let Some(marker) = scrub_url_token(&word[start..end])
        {
            output.push_str(&word[..start]);
            output.push_str(&marker);
            output.push_str(&word[end..]);
            output.push_str(spacing);
            previous_word = word.to_string();
            continue;
        }
        let core = word.trim_matches(|c: char| matches!(c, '(' | ')' | '<' | '>' | '"' | '\'' | '[' | ']' | ',' | ';' | '!' | '.' | '?')).trim_end_matches(':');
        let core_lower = core.to_ascii_lowercase();
        let replacement = if core_lower.contains("/feeds/calendars/") {
            Some("[private calendar feed removed]".to_string())
        } else if core_lower.contains("://") || (core.starts_with('/') && core.contains('?')) {
            // A link that does not parse still gets the credential-parameter check.
            scrub_url_token(core).or_else(|| has_credential_param(&core_lower).then(|| "[credential-bearing text removed]".to_string()))
        } else if looks_like_canvas_token(core) {
            Some("[Canvas token removed]".to_string())
        } else if previous_word.eq_ignore_ascii_case("bearer") && core.len() >= 16 {
            Some("[bearer credential removed]".to_string())
        } else if has_credential_param(&core_lower) {
            Some("[credential-bearing text removed]".to_string())
        } else {
            None
        };
        match replacement {
            Some(marker) => output.push_str(&word.replacen(core, &marker, 1)),
            None => output.push_str(word),
        }
        output.push_str(spacing);
        previous_word = core.to_string();
    }
    output
}
/// Drop control characters (keeping newlines and tabs) and invisible format characters that can
/// hide instructions from a human reviewer: bidi overrides/isolates, zero-width space, word joiners,
/// a mid-text BOM, and Unicode tag characters. ZWJ/ZWNJ and LRM/RLM are kept for real scripts.
/// Remove invisible format characters that can hide or reorder text (see [`clean_characters`]).
pub(crate) fn strip_hidden_characters(value: &str) -> String {
    value.chars().filter(|&c| !is_hidden_character(c)).collect()
}
fn is_hidden_character(c: char) -> bool {
    matches!(c as u32, 0x200B | 0x2060..=0x2064 | 0x202A..=0x202E | 0x2066..=0x2069 | 0xFEFF | 0xE0000..=0xE007F)
}
fn clean_characters(value: &str) -> String {
    let hidden = is_hidden_character;
    if !value.chars().any(|c| (c.is_control() && c != '\n' && c != '\t') || hidden(c) || c == '\r') {
        return value.to_string();
    }
    value.replace("\r\n", "\n").chars().map(|c| if c == '\r' { '\n' } else { c }).filter(|&c| !hidden(c) && (!c.is_control() || c == '\n' || c == '\t')).collect()
}
const CREDENTIAL_PARAMS: &[&str] = &["token", "access_token", "session_token", "refresh_token", "id_token", "client_secret", "signature", "sig", "verifier", "oauth_signature", "api_key", "apikey", "x-amz-signature", "x-amz-credential", "x-amz-security-token", "x-goog-signature", "x-goog-credential"];
/// `key=` for a credential key, at a parameter boundary (so `design=` does not match `sig=`).
fn has_credential_param(lower: &str) -> bool {
    CREDENTIAL_PARAMS.iter().any(|key| {
        let needle = format!("{key}=");
        lower.match_indices(&needle).any(|(index, _)| index == 0 || lower[..index].ends_with(['?', '&', ';', ',', ' ', '(', '#']))
    })
}
/// Canvas personal access tokens look like `<digits>~<long alphanumeric>`.
pub(crate) fn looks_like_canvas_token(value: &str) -> bool {
    value.split_once('~').is_some_and(|(prefix, secret)| !prefix.is_empty() && prefix.len() <= 10 && prefix.bytes().all(|b| b.is_ascii_digit()) && secret.len() >= 30 && secret.bytes().all(|b| b.is_ascii_alphanumeric()))
}
/// Byte span of the first http(s) URL inside a word, ending at the first closing delimiter.
fn embedded_url_span(word: &str) -> Option<(usize, usize)> {
    let lower = word.to_ascii_lowercase();
    let start = ["https://", "http://"].iter().filter_map(|scheme| lower.find(scheme)).min()?;
    let end = word[start..].find([')', ']', '>', '"', '\'', ',', ';']).map_or(word.len(), |offset| start + offset);
    Some((start, end))
}
/// `Some(marker)` when a URL or path carries credentials; ordinary fragments like `#heading=h.1` are kept.
fn scrub_url_token(token: &str) -> Option<String> {
    let parsed = match url::Url::parse(token) {
        Ok(parsed) => parsed,
        Err(_) if token.starts_with('/') => url::Url::parse(&format!("https://canvas.invalid{token}")).ok()?,
        Err(_) => return None,
    };
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.fragment().is_some_and(|fragment| has_credential_param(&fragment.to_ascii_lowercase())) {
        return Some("[credential-bearing URL removed]".to_string());
    }
    let sensitive_query = parsed.query_pairs().any(|(key, _)| {
        let key = key.to_ascii_lowercase();
        key == "expires" || key.starts_with("x-amz-") || key.starts_with("x-goog-") || CREDENTIAL_PARAMS.contains(&key.as_str())
    });
    sensitive_query.then(|| "[signed URL removed]".to_string())
}
fn remove_html_blocks(value: &str) -> String {
    let mut output = value.to_string();
    for tag in ["script", "style"] {
        loop {
            let lower = output.to_ascii_lowercase();
            let Some(start) = lower.find(&format!("<{tag}")) else {
                break;
            };
            let Some(end_offset) = lower[start..].find(&format!("</{tag}>")) else {
                output.truncate(start);
                break;
            };
            let end = start + end_offset + tag.len() + 3;
            output.replace_range(start..end, " ");
        }
    }
    output
}
fn title_case(value: &str) -> String {
    value
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn truncate(value: &str, max: usize) -> String {
    if value.chars().count() <= max { value.to_string() } else { format!("{}…", value.chars().take(max.saturating_sub(1)).collect::<String>()) }
}
fn human_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}
fn format_date(value: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(value).map(|date| date.with_timezone(&chrono::Local).format("%b %-d, %Y at %-I:%M %p %:z").to_string()).unwrap_or_else(|_| value.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn emitted_references_round_trip_and_titles_with_colons_are_not_links() {
        let assignment = EntityRef { kind: "assignment".into(), id: "34".into(), course_id: Some("12".into()), title: "Lab".into(), endpoint: "/api/v1/courses/12/assignments/34".into() };
        assert_eq!(assignment.key(), "course:12/assignment:34");
        let parsed = parse_reference(&assignment.key()).expect("full reference parses");
        assert_eq!((parsed.kind.as_str(), parsed.id.as_str(), parsed.endpoint.as_str()), ("assignment", "34", "/api/v1/courses/12/assignments/34"));
        assert_eq!(short_reference("assignment:34"), Some(("assignment", "34")));
        assert_eq!(short_reference("Quiz: Chapter 3"), None);
        for title in ["Quiz: Chapter 3", "HW:Ch3", "assignment:34"] {
            assert!(parse_canvas_url(title, "https://school.instructure.com").expect("not an error").is_none(), "{title} is not a link");
        }
        assert!(parse_canvas_url("https://other.example.com/courses/1", "https://school.instructure.com").is_err());
    }
    use crate::model::View;
    use serde_json::json;
    #[test]
    fn nested_select_resolves_assignment_aliases() {
        let value = json!({"name":"Essay", "submission":{"workflow_state":"submitted", "grade":"95", "submission_comments":[{"comment":"Good"}]}});
        let selected = select_value(value, &["title".into(), "status".into(), "score".into(), "submission.submission_comments".into()]);
        assert_eq!(selected["title"], "Essay");
        assert_eq!(selected["status"], "submitted");
        assert_eq!(selected["score"], "95");
        assert!(selected["submission.submission_comments"].is_array());
    }
    #[test]
    fn full_view_preserves_semantic_json() {
        let value = json!({"body":"x".repeat(2000), "nested":{"items":[1,2,3]}});
        let output = format_value(&value, &View::Full);
        assert!(output.len() > 2000);
        assert!(output.contains("nested"));
    }
    #[test]
    fn full_read_summary_does_not_duplicate_snapshot() {
        let records = vec![json!({
            "title": "Large page",
            "reference": "page:1",
            "data": {"body": "x".repeat(20_000)}
        })];
        let output = read_results(&records, &View::Full);
        assert!(output.len() < 500);
        assert!(output.contains("structured result"));
    }
    #[test]
    fn relative_signed_and_private_urls_are_removed() {
        let value = normalize_value(json!({"url":"/api/v1/files/1?signature=secret&expires=2", "preview_url":"https://school.test/private"}));
        assert_eq!(value["url"], "[signed URL removed]");
        assert!(value.get("preview_url").is_none());
    }
    #[test]
    fn credential_variants_are_removed() {
        assert_eq!(scrub_string("https://user:secret@school.test/file"), "[credential-bearing URL removed]");
        assert_eq!(scrub_string("https://school.test/file#access_token=secret"), "[credential-bearing URL removed]");
        assert_eq!(scrub_string("https://storage.test/file?X-Goog-Signature=secret"), "[signed URL removed]");
        assert_eq!(scrub_string("Authorization: Bearer secret"), "[bearer credential removed]");
    }
    #[test]
    fn prose_keeps_structure_and_loses_only_the_secret() {
        let comment = "Fix intro.\n2. Add thesis.\nSee https://files.test/doc.pdf?verifier=abc123 for the rubric.";
        assert_eq!(scrub_string(comment), "Fix intro.\n2. Add thesis.\nSee [signed URL removed] for the rubric.");
        // Built at runtime so the repository itself never contains a token-shaped literal.
        let fake_token = format!("1234~{}", "Ab9".repeat(14));
        assert_eq!(scrub_string(&format!("token {fake_token} leaked")), "token [Canvas token removed] leaked");
        assert_eq!(scrub_string("use Bearer abcdefghijklmnop1234 here"), "use Bearer [bearer credential removed] here");
        assert_eq!(scrub_string("design=modern layout"), "design=modern layout", "sig= only matches at a parameter boundary");
        assert_eq!(scrub_string("https://docs.google.com/document/d/x/edit#heading=h.1"), "https://docs.google.com/document/d/x/edit#heading=h.1");
        assert_eq!(scrub_string("Ignore\u{202E}txt.exe\u{E0041}\u{200B} hidden"), "Ignoretxt.exe hidden", "bidi overrides, tag and zero-width characters are stripped");
        assert_eq!(scrub_string("caf\u{00E9} \u{200D}"), "caf\u{00E9} \u{200D}", "real text and joiners are kept");
    }
    #[test]
    fn html_to_text_keeps_paragraphs_lists_and_inline_runs() {
        let html = "<p>Read <b>chapter</b> 3.</p><ul><li>Answer x<sup>2</sup></li><li>Cite one source</li></ul><p>Due   Friday<br>at noon</p>";
        assert_eq!(plain_text(html), "Read chapter 3.\n\n- Answer x2\n- Cite one source\n\nDue Friday\nat noon");
        let rich = normalize_value(serde_json::json!({"description": "<p>See <a href=\"https://x.test/f?verifier=s\">https://x.test/f?verifier=s</a></p>"}));
        assert!(!rich.to_string().contains("verifier=s"), "rich-text fields are scrubbed after HTML conversion: {rich}");
    }
    #[test]
    fn unparseable_links_and_institutional_ids_are_still_scrubbed() {
        assert_eq!(scrub_string("https://[bad-host/a?verifier=s123"), "[credential-bearing text removed]");
        let user = normalize_value(serde_json::json!({"name":"Student","login_id":"s123456","sis_user_id":"900123","integration_id":"x","sis_course_id":"BIO-101"}));
        assert_eq!(user, serde_json::json!({"name":"Student","sis_course_id":"BIO-101"}), "login and SIS user ids are dropped; course SIS id stays");
    }
    #[test]
    fn signed_urls_are_removed_even_inside_markup() {
        assert_eq!(scrub_string("[link](https://files.test/a?verifier=s123)"), "[link]([signed URL removed])");
        assert_eq!(scrub_string("<a href=\"https://files.test/a?verifier=s123\">doc</a>"), "<a href=\"[signed URL removed]\">doc</a>");
        assert_eq!(scrub_string("See (https://docs.google.com/document/d/x#heading=h.1) for details"), "See (https://docs.google.com/document/d/x#heading=h.1) for details", "ordinary links are unchanged");
    }
    #[test]
    fn file_names_and_reference_segments_are_portable_and_safe() {
        assert_eq!(safe_filename("Lab: part 1/2 <final>?.docx"), "Lab- part 1-2 -final--.docx");
        assert_eq!(safe_filename("CON.txt"), "Canvas-CON.txt");
        assert_eq!(safe_filename("..hidden. "), "hidden");
        let long = format!("{}.pdf", "a".repeat(400));
        assert!(safe_filename(&long).ends_with(".pdf") && safe_filename(&long).chars().count() == 160);
        assert!(parse_reference("course:../assignment:..").is_none());
    }
    #[test]
    fn typo_tolerant_matching_handles_transpositions_without_matching_everything() {
        assert_eq!(typo_distance("interveiw", "interview"), 1);
        assert!(is_typo_of("interview", "interveiw") && is_typo_of("project", "projct"));
        assert!(!is_typo_of("hw", "hx") && !is_typo_of("lab", "lap"), "short words must match exactly");
        let item = serde_json::json!({"title":"Career Interview Project","course":"English 10"});
        assert!(match_score("interveiw projct", &item) > 0);
        assert_eq!(match_score("chemistry quiz", &item), 0);
    }
    #[test]
    fn plain_relative_credential_query_is_removed() {
        assert_eq!(scrub_string("download?session_token=secret"), "[credential-bearing text removed]");
    }
    #[test]
    fn module_item_reference_contains_module_identity() {
        let reference = parse_reference("course:10/module:20/item:30").expect("reference");
        assert_eq!(reference.kind, "module-item");
        assert_eq!(reference.endpoint, "/api/v1/courses/10/modules/20/items/30");
    }
    #[test]
    fn canonical_envelope_redacts_commit_shaped_payloads() {
        let result = crate::model::OperationResult { text: "done".into(), data: json!({"submission":{"upload_url":"/uploads/file?signature=secret&expires=9"},"preview_url":"https://school.test/private"}), artifacts: Vec::new(), warnings: Vec::new(), next_action: None };
        let envelope = result.envelope();
        let serialized = serde_json::to_string(&envelope).unwrap();
        assert!(!serialized.contains("signature=secret"));
        assert!(!serialized.contains("preview_url"));
    }
}
