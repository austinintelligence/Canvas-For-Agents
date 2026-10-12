use crate::academic::{AcademicRuntime, SnapshotDiff};
use crate::academic_store::AcademicStore;
use crate::assignment::{self, EvidenceState, RouteMode};
use crate::canvas::{self, CanvasSession};
use crate::config;
use crate::context::{self, CourseFact};
use crate::model::*;
use crate::plan_store::PlanStore;
use crate::render;
use chrono::{DateTime, Datelike, Duration as ChronoDuration, NaiveDate, Utc};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::env;
use std::fs as stdfs;
use std::io::Write as IoWrite;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use thiserror::Error;
use tokio::fs;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;
use uuid::Uuid;
#[derive(Debug, Error)]
pub enum AppError {
    #[error("Canvas setup problem: {0}")]
    Config(String),
    #[error("Canvas setup needs attention: {0}")]
    Setup(String),
    #[error("Canvas is not connected yet. Run `canvas auth setup` on this computer, or connect through your app's Canvas for Agents connector.")]
    Unauthenticated,
    #[error("Canvas rejected the saved access token; it may have expired or been revoked. Reconnect Canvas with a new token.")]
    TokenRejected,
    #[error("Canvas would not allow that: {0}")]
    PermissionDenied(String),
    #[error("Canvas could not find that: {0}")]
    NotFound(String),
    #[error("Canvas needs a clearer target: {0}")]
    Ambiguous(String),
    #[error("That Canvas request is not valid: {0}")]
    InvalidInput(String),
    #[error("Canvas has locked that item: {0}")]
    Locked(String),
    #[error("Canvas is no longer accepting that change: {0}")]
    Closed(String),
    #[error("That Canvas action is not supported yet: {0}")]
    Unsupported(String),
    #[error("Canvas is asking us to wait before trying again.")]
    RateLimited,
    #[error("Canvas could not be reached: {message}")]
    Network { message: String },
    #[error("Canvas returned an error: {message}")]
    Http { status: u16, message: String },
    #[error("The local file could not be used: {0}")]
    Io(#[from] std::io::Error),
    #[error("Saved Canvas information could not be read: {0}")]
    Json(#[from] serde_json::Error),
    #[error("That Canvas web address is not valid: {0}")]
    Url(#[from] url::ParseError),
    #[error("This approval has expired. Prepare a new plan.")]
    PlanExpired,
    #[error("That plan is already being committed. Wait for the first commit to finish.")]
    PlanBusy,
    #[error("The approved plan no longer matches Canvas or the local file. Prepare a new plan.")]
    PlanChanged,
    #[error("{}", plan_consumed_message(*uncertain))]
    PlanConsumed { uncertain: bool },
    #[error("{message}")]
    CommitIncomplete { message: String, uncertain: bool, report: Value },
    #[error("Canvas may have received the change, but its final state could not be confirmed: {0}")]
    StateUncertain(String),
}
impl AppError {
    /// Structured detail an agent needs to report a failure honestly (e.g. which writes landed).
    pub fn report(&self) -> Option<&Value> {
        match self {
            Self::CommitIncomplete { report, .. } => Some(report),
            _ => None,
        }
    }
}
fn plan_consumed_message(uncertain: bool) -> &'static str {
    if uncertain { "This plan was already committed and Canvas may have applied it. Read the target's current state; do not commit or re-prepare it blindly." } else { "This plan was already committed. Read the target's current state instead of committing it again." }
}
impl From<reqwest::Error> for AppError {
    fn from(error: reqwest::Error) -> Self {
        let message = render::scrub_string(&error.to_string());
        Self::Network { message: render::compact_text(&message, 512) }
    }
}
#[derive(Clone)]
pub struct App {
    inner: Arc<AppInner>,
}
struct AppInner {
    profile: Option<ActiveProfile>,
    session: Option<CanvasSession>,
    startup_error: Option<String>,
    plans: PlanStore,
    academic: AcademicStore,
}
impl App {
    pub fn from_profile(profile: ActiveProfile, plans_dir: PathBuf) -> Result<Self, AppError> {
        let session = CanvasSession::new(&profile.base_url, &profile.token)?;
        let academic = AcademicStore::local(&profile);
        Ok(Self { inner: Arc::new(AppInner { profile: Some(profile), session: Some(session), startup_error: None, plans: PlanStore::files(plans_dir), academic }) })
    }
    pub async fn from_hosted_profile(profile: ActiveProfile) -> Result<Self, AppError> {
        let session = CanvasSession::new_public_hosted(&profile.base_url, &profile.token).await?;
        let academic = AcademicStore::hosted(&profile).map_err(AppError::Config)?;
        Ok(Self { inner: Arc::new(AppInner { profile: Some(profile), session: Some(session), startup_error: None, plans: PlanStore::hosted()?, academic }) })
    }
    pub fn unconfigured(plans_dir: PathBuf) -> Self {
        Self { inner: Arc::new(AppInner { profile: None, session: None, startup_error: None, plans: PlanStore::files(plans_dir), academic: AcademicStore::memory() }) }
    }
    pub fn load() -> Self {
        let plans_dir = config::plans_dir().unwrap_or_else(|| PathBuf::from(".canvas-plans"));
        let plans = match PlanStore::from_env_or_files(plans_dir.clone()) {
            Ok(plans) => plans,
            Err(error) => {
                return Self { inner: Arc::new(AppInner { profile: None, session: None, startup_error: Some(error_message(&error)), plans: PlanStore::files(plans_dir), academic: AcademicStore::memory() }) };
            }
        };
        match config::load_active() {
            Ok(Some(profile)) => match CanvasSession::new(&profile.base_url, &profile.token) {
                Ok(session) => {
                    let academic = AcademicStore::local(&profile);
                    Self { inner: Arc::new(AppInner { profile: Some(profile), session: Some(session), startup_error: None, plans, academic }) }
                }
                Err(error) => {
                    let academic = AcademicStore::local(&profile);
                    Self { inner: Arc::new(AppInner { profile: Some(profile), session: None, startup_error: Some(error_message(&error)), plans, academic }) }
                }
            },
            Ok(None) => Self { inner: Arc::new(AppInner { profile: None, session: None, startup_error: None, plans, academic: AcademicStore::memory() }) },
            Err(error) => Self { inner: Arc::new(AppInner { profile: None, session: None, startup_error: Some(error_message(&error)), plans, academic: AcademicStore::memory() }) },
        }
    }
    fn session(&self) -> Result<&CanvasSession, AppError> {
        if let Some(session) = self.inner.session.as_ref() {
            return Ok(session);
        }
        if let Some(error) = &self.inner.startup_error {
            return Err(AppError::Setup(error.clone()));
        }
        Err(AppError::Unauthenticated)
    }
    /// True when a Canvas session could be built from the saved or environment credentials.
    pub fn is_ready(&self) -> bool {
        self.inner.session.is_some()
    }
    /// Whether two apps were built from the same Canvas origin and token (compared, never exposed).
    pub fn same_credentials(&self, other: &App) -> bool {
        match (self.inner.profile.as_ref(), other.inner.profile.as_ref()) {
            (Some(left), Some(right)) => left.base_url == right.base_url && left.token == right.token,
            (None, None) => true,
            _ => false,
        }
    }
    fn profile(&self) -> Result<&ActiveProfile, AppError> {
        self.inner.profile.as_ref().ok_or(AppError::Unauthenticated)
    }
    pub(crate) fn profile_date_days_ago(&self, days: i64) -> String {
        let timezone = self.inner.profile.as_ref().and_then(|profile| profile.timezone.as_deref());
        (canvas::profile_today(timezone) - ChronoDuration::days(days)).to_string()
    }
    pub async fn profile_context(&self, include_past: bool) -> Result<OperationResult, AppError> {
        let profile = self.profile()?;
        let courses = self.session()?.active_courses(100).await?;
        let (saved, warnings) = if !durable_context_enabled(profile) {
            (None, Vec::new())
        } else {
            self.bootstrap_student_context(&courses).await?;
            match context::load_profile(&profile.name, &profile.base_url) {
                Ok(saved) => (saved, Vec::new()),
                Err(error) => (None, vec![format!("Student context is unavailable; live Canvas remains usable: {error}")]),
            }
        };
        let local = durable_context_enabled(profile);
        let shown = courses.iter().filter(|course| include_past || !course_has_ended(course)).collect::<Vec<_>>();
        let data = json!({
            "profile": profile.name,
            "base_url": profile.base_url,
            "user": profile.user,
            "timezone": profile.timezone,
            "active_course_count": shown.len(),
            "past_courses_hidden": courses.len() - shown.len(),
            "courses": shown.iter().map(|course| course_summary(course)).collect::<Vec<_>>(),
            // What this connection can do, so agents need not guess from errors.
            "capabilities": {
                "mode": if local { "local" } else { "hosted" },
                "file_uploads": local,
                "remembered_course_aliases": local,
                "writes": "school_prepare then school_commit after explicit approval"
            },
            "student_context": saved,
        });
        let text = format!("Canvas profile {} is ready: {} active course(s), {} remembered.", profile.name, shown.len(), saved.as_ref().map_or(0, |value| value.courses.len()));
        Ok(OperationResult { text, data, artifacts: Vec::new(), warnings, next_action: None })
    }
    pub async fn remember_context(&self, course: String, alias: Option<String>, period: Option<String>, source: Option<String>, confidence: Option<f32>) -> Result<OperationResult, AppError> {
        if alias.as_deref().is_none_or(|value| value.trim().is_empty()) && period.as_deref().is_none_or(|value| value.trim().is_empty()) {
            return Err(AppError::InvalidInput("remember needs an alias or period".to_string()));
        }
        if confidence.is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value)) {
            return Err(AppError::InvalidInput("confidence must be between 0 and 1".to_string()));
        }
        let profile = self.profile()?;
        if !durable_context_enabled(profile) {
            return Err(AppError::Unsupported("durable course aliases are local-only".into()));
        }
        let courses = self.session()?.active_courses(100).await?;
        self.bootstrap_student_context(&courses).await?;
        let course_id = self.resolve_course_scope(std::slice::from_ref(&course), &courses).await?.ok_or_else(|| AppError::NotFound(format!("course \"{course}\"")))?;
        let profile_name = profile.name.clone();
        let base_url = profile.base_url.clone();
        let saved_course_id = course_id.clone();
        let saved_alias = alias;
        let saved_period = period;
        let saved_source = source.unwrap_or_else(|| "user".to_string());
        let saved_confidence = confidence.unwrap_or(1.0);
        let saved = tokio::task::spawn_blocking(move || context::remember_hint(&profile_name, &base_url, &saved_course_id, saved_alias.as_deref(), saved_period.as_deref(), Some(&saved_source), Some(saved_confidence))).await.map_err(|error| AppError::Config(format!("student context task failed: {error}")))??;
        let course = saved.profiles.iter().find(|item| item.profile == profile.name && item.base_url == profile.base_url).and_then(|item| item.courses.iter().find(|item| item.id.as_deref() == Some(&course_id))).cloned();
        Ok(OperationResult { text: "Remembered the confirmed course mapping.".to_string(), data: json!({"course": course}), artifacts: Vec::new(), warnings: Vec::new(), next_action: None })
    }
    pub async fn open_in_browser(&self, target: String, course: Option<String>) -> Result<OperationResult, AppError> {
        if target.trim().is_empty() {
            return Err(AppError::InvalidInput("open needs target".to_string()));
        }
        let session = self.session()?;
        let return_to = if target.starts_with('/') || Url::parse(&target).is_ok() {
            target
        } else {
            let courses = session.active_courses(100).await?;
            let within = course.into_iter().collect::<Vec<_>>();
            let resolved = self.resolve_target(session, &target, &within, &courses).await?;
            let value = session.read_entity(&resolved, &View::Full, &["html_url".to_string()], 0).await?;
            value.get("html_url").and_then(Value::as_str).map(ToOwned::to_owned).unwrap_or_else(|| match resolved.kind.as_str() {
                "course" => format!("/courses/{}", resolved.id),
                "assignment" => format!("/courses/{}/assignments/{}", resolved.course_id.as_deref().unwrap_or(""), resolved.id),
                "module" => format!("/courses/{}/modules/{}", resolved.course_id.as_deref().unwrap_or(""), resolved.id),
                _ => resolved.endpoint,
            })
        };
        let session_url = session.session_url(Some(&return_to)).await?;
        crate::browser::open_secret_url(&session_url)?;
        drop(session_url);
        Ok(OperationResult { text: "Opened the exact Canvas page in the available system browser.".to_string(), data: json!({"opened": true}), artifacts: Vec::new(), warnings: Vec::new(), next_action: None })
    }
    async fn bootstrap_student_context(&self, courses: &[Value]) -> Result<(), AppError> {
        let profile = self.profile()?;
        if !durable_context_enabled(profile) || context::student_context_path().is_none() {
            return Ok(());
        }
        let profile_name = profile.name.clone();
        let base_url = profile.base_url.clone();
        let facts = courses
            .iter()
            .filter_map(|course| {
                let id = course.get("id").and_then(Value::as_str)?;
                let teacher = course.get("teachers").and_then(Value::as_array).and_then(|values| values.first()).and_then(|value| value.get("display_name").or_else(|| value.get("name"))).and_then(Value::as_str).map(ToOwned::to_owned);
                Some(CourseFact {
                    id: Some(id.to_string()),
                    name: course.get("name").and_then(Value::as_str).map(ToOwned::to_owned),
                    code: course.get("course_code").and_then(Value::as_str).map(ToOwned::to_owned),
                    teacher,
                    term: course.get("enrollment_term_id").and_then(Value::as_str).map(ToOwned::to_owned),
                    valid_from: course.get("start_at").and_then(Value::as_str).map(ToOwned::to_owned),
                    valid_to: course.get("end_at").and_then(Value::as_str).map(ToOwned::to_owned),
                    source: Some("canvas".to_string()),
                    confidence: Some(1.0),
                    ..CourseFact::default()
                })
            })
            .collect();
        let result = tokio::task::spawn_blocking(move || context::remember_courses(&profile_name, &base_url, facts).map(|_| ())).await.map_err(|error| AppError::Config(format!("student context task failed: {error}")))?;
        let _ = result;
        Ok(())
    }
    async fn cached_academic_search(&self, input: &SearchInput) -> Option<OperationResult> {
        let query = input.q.as_deref()?.trim();
        if query.is_empty() || !input.within.is_empty() || !input.kinds.is_empty() || !input.states.is_empty() || input.from.is_some() || input.to.is_some() {
            return None;
        }
        let runtime = self.inner.academic.load().await.ok().flatten()?;
        if !self.inner.academic.is_valid() || !runtime.is_fresh(Duration::from_secs(30)) {
            return None;
        }
        let limit = input.limit.unwrap_or(20).clamp(1, 100) as usize;
        let hits = runtime.search(query, limit);
        if hits.is_empty() {
            return None;
        }
        let data = Value::Array(
            hits.iter()
                .map(|hit| {
                    json!({
                        "reference":hit.reference,
                        "id":hit.id,
                        "kind":hit.kind,
                        "title":hit.title,
                        "match_score":hit.score,
                        "source":"canvas",
                        "freshness":"bounded_snapshot"
                    })
                })
                .collect(),
        );
        Some(OperationResult { text: format!("Found {} matching Canvas item(s) in the current academic snapshot.", hits.len()), data, artifacts: Vec::new(), warnings: Vec::new(), next_action: None })
    }
    async fn update_academic_runtime(&self, courses: &[Value], items: &[Value], warnings: &[String], observed_at: DateTime<Utc>, refresh_sequence: Option<u64>) -> Result<(Option<SnapshotDiff>, String, bool), AppError> {
        let newer = AcademicRuntime::from_canvas_observed_at(courses, items, warnings, observed_at, refresh_sequence).map_err(|error| AppError::Config(format!("Academic snapshot could not be normalized: {error}")))?;
        if !baseline_can_advance(&newer, warnings) {
            let comparison = self.inner.academic.compare_without_advancing(newer).await.map_err(|error| AppError::Config(format!("Academic snapshot store failed: {error}")))?;
            return Ok((comparison.diff, comparison.fingerprint, comparison.baseline_advanced));
        }
        let swap = self.inner.academic.swap(newer).await.map_err(|error| AppError::Config(format!("Academic snapshot store failed: {error}")))?;
        Ok((swap.diff, swap.fingerprint, swap.baseline_advanced))
    }
    pub async fn academic_changes(&self, query: Option<String>, within: Vec<String>, from: Option<String>, to: Option<String>, requested_limit: Option<u32>) -> Result<OperationResult, AppError> {
        validate_date_range(&from, &to)?;
        let session = self.session()?;
        let observed_at = Utc::now();
        let (refresh_sequence, refresh_warning) = match self.inner.academic.begin_refresh().await {
            Ok(sequence) => (sequence, None),
            Err(error) => (None, Some(format!("academic baseline: could not allocate a refresh sequence ({error})"))),
        };
        let courses = session.active_courses(100).await?;
        let scope = self.resolve_course_scope(&within, &courses).await?;
        let limit = requested_limit.unwrap_or(30).clamp(1, 100) as usize;
        let window_start = from.as_deref().and_then(|value| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()).unwrap_or_else(|| NaiveDate::parse_from_str(&self.profile_date_days_ago(7), "%Y-%m-%d").unwrap_or_default());
        let (sources, activity_result, todo_result) = tokio::join!(session.search_sources(&courses, scope.as_deref(), &[], canvas::RETRIEVAL_BUDGET), session.activity_since(window_start, ACTIVITY_LIMIT), session.todo_collection(ACTIVITY_LIMIT));
        let sources = sources?;
        let mut warnings = sources.warnings;
        warnings.extend(refresh_warning);
        if courses.len() >= 100 {
            warnings.push("courses: retrieval reached the 100-course safety cap and may be incomplete".to_string());
        }
        if scope.is_some() {
            warnings.push("scope: a course-scoped refresh does not replace the tenant-wide semantic baseline".to_string());
        }
        let (diff, fingerprint, baseline_advanced) = self.update_academic_runtime(&courses, &sources.items, &warnings, observed_at, refresh_sequence).await?;
        let live = describe_live_items(&courses, &sources.items);
        let mut changes = diff.as_ref().map(|diff| diff.changes.iter().map(|change| describe_change(&change.entity, &change.id, &format!("{:?}", change.kind).to_ascii_lowercase(), &live)).collect::<Vec<_>>()).unwrap_or_default();
        let query = query.unwrap_or_default();
        if !query.trim().is_empty() {
            changes.retain(|change| render::match_score(&query, change) > 0);
        }
        if let Some(warning) = truncation_warning("semantic changes", changes.len(), limit) {
            warnings.push(warning);
        }
        changes.truncate(limit);
        let mut activity = Vec::new();
        match activity_result {
            Ok(found) => {
                if found.capped {
                    warnings.push(format!("activity: truncated at {ACTIVITY_LIMIT} items before the window start; narrow from= or the answer is incomplete"));
                }
                activity.extend(found.items);
            }
            Err(error) if is_optional_read_error(&error) => {
                warnings.push(format!("activity: could not be read ({error})"));
            }
            Err(error) => return Err(error),
        }
        match todo_result {
            Ok(found) => activity.extend(found.items),
            Err(error) if is_optional_read_error(&error) => {
                warnings.push(format!("todo: could not be read ({error})"));
            }
            Err(error) => return Err(error),
        }
        let timezone = self.inner.profile.as_ref().and_then(|profile| profile.timezone.as_deref());
        activity.retain(|item| date_matches(item, &from, &to, timezone) && (query.trim().is_empty() || render::match_score(&query, item) > 0));
        activity.sort_by_key(|item| std::cmp::Reverse(item_time(item)));
        if let Some(warning) = truncation_warning("activity items", activity.len(), limit) {
            warnings.push(warning);
        }
        activity.truncate(limit);
        if diff.is_none() {
            warnings.push("Academic change baseline was created now; semantic changes begin with the next refresh. Live Canvas activity is included for this first check.".to_string());
        } else if !baseline_advanced {
            warnings.push("The complete baseline was preserved because the catalog refresh was partial or superseded by a newer refresh; stale changes and unsupported removals were not reported.".to_string());
        }
        let text = format!("Found {} semantic change(s) and {} live activity item(s).", changes.len(), activity.len());
        Ok(OperationResult {
            text,
            data: json!({
                "snapshot_fingerprint":fingerprint,
                "semantic_baseline_available":diff.is_some(),
                "semantic_baseline_advanced":baseline_advanced,
                "changes":changes,
                "activity":activity
            }),
            artifacts: Vec::new(),
            warnings,
            next_action: None,
        })
    }
    pub async fn search(&self, input: SearchInput) -> Result<OperationResult, AppError> {
        if let Some(result) = self.cached_academic_search(&input).await {
            return Ok(result);
        }
        let session = self.session()?;
        let limit = input.limit.unwrap_or(20).clamp(1, 100) as usize;
        let states = input.states.iter().map(|value| value.to_ascii_lowercase()).collect::<Vec<_>>();
        validate_search_filters(&input.kinds, &states)?;
        validate_date_range(&input.from, &input.to)?;
        let kinds = input.kinds.iter().map(|kind| kind.to_ascii_lowercase()).collect::<Vec<_>>();
        let courses = session.active_courses(100).await?;
        let scope = self.resolve_course_scope(&input.within, &courses).await?;
        let timezone = self.inner.profile.as_ref().and_then(|p| p.timezone.as_deref());
        // "new" means activity or to-do evidence (SKILL.md), so a recency-only search needs no catalog walk.
        let recency_only = kinds.is_empty() && !states.is_empty() && states.iter().all(|state| matches!(state.as_str(), "new" | "activity" | "recent"));
        let sources = if recency_only { canvas::SourceSearch { items: Vec::new(), warnings: Vec::new() } } else { session.search_sources(&courses, scope.as_deref(), &kinds, limit).await? };
        let mut candidates = sources.items;
        let mut retrieval_warnings = sources.warnings;
        if courses.len() >= 100 {
            retrieval_warnings.push("courses: retrieval reached the 100-course safety cap and may be incomplete".to_string());
        }
        // Only `changes` advances the semantic baseline; a search that did so would mark changes as seen unshown.
        let recency = states.iter().any(|state| matches!(state.as_str(), "new" | "activity" | "recent"));
        if recency {
            let since = input.from.as_deref().and_then(|value| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()).unwrap_or_else(|| NaiveDate::parse_from_str(&self.profile_date_days_ago(7), "%Y-%m-%d").unwrap_or_default());
            let (activity, todo) = tokio::join!(session.activity_since(since, ACTIVITY_LIMIT), session.todo_collection(ACTIVITY_LIMIT));
            match activity {
                Ok(found) => candidates.extend(found.items.into_iter().map(|value| {
                    json!({
                        "kind":"activity", "reference":value.get("url").or_else(|| value.get("id")).cloned().unwrap_or(Value::Null),
                        "title":value.get("title").or_else(|| value.get("message")).cloned().unwrap_or(Value::String("Canvas activity".to_string())),
                        "course_id":value.get("course_id").or_else(|| value.get("context_id")), "created_at":value.get("created_at").or_else(|| value.get("updated_at")), "state":"new", "data":value
                    })
                })),
                Err(error) if is_optional_read_error(&error) => retrieval_warnings.push(format!("activity: could not be read ({error})")),
                Err(error) => return Err(error),
            }
            match todo {
                Ok(found) => candidates.extend(found.items.into_iter().map(|value| {
                    json!({
                        "kind":"activity", "source_kind":"todo", "reference":value.get("url").or_else(|| value.get("id")).cloned().unwrap_or(Value::Null),
                        "title":value.get("assignment_name").or_else(|| value.get("title")).or_else(|| value.get("name")).cloned().unwrap_or(Value::String("Canvas to-do".to_string())),
                        "course_id":value.get("course_id").or_else(|| value.get("context_id")), "due":value.get("due_at").or_else(|| value.get("due")), "state":"new", "data":value
                    })
                })),
                Err(error) if is_optional_read_error(&error) => retrieval_warnings.push(format!("todo: could not be read ({error})")),
                Err(error) => return Err(error),
            }
        }
        let query = input.q.as_deref().unwrap_or("").trim();
        let mut ranked = candidates
            .into_iter()
            .filter_map(|item| {
                let item = render::normalize_value(item);
                if scope.as_deref().is_some_and(|scope_id| item.get("course_id").and_then(Value::as_str) != Some(scope_id) && item.get("course").and_then(Value::as_str) != Some(scope_id)) {
                    return None;
                }
                let score = render::match_score(query, &item);
                if !query.is_empty() && score == 0 {
                    return None;
                }
                if !kinds.is_empty() && !kind_matches(&item, &kinds) {
                    return None;
                }
                if states.is_empty() {
                    if !date_matches(&item, &input.from, &input.to, timezone) {
                        return None;
                    }
                } else if !states.iter().any(|state| matches_state(&item, Some(state), &input.from, &input.to, timezone)) {
                    return None;
                }
                Some((score, item))
            })
            .collect::<Vec<_>>();
        ranked.sort_by(|left, right| {
            let left_title = left.1.get("title").and_then(Value::as_str).unwrap_or("");
            let right_title = right.1.get("title").and_then(Value::as_str).unwrap_or("");
            // Best match first; then newest first for activity, soonest due first otherwise.
            let by_time = if recency { item_time(&right.1).cmp(&item_time(&left.1)) } else { due_order(&left.1, &right.1) };
            right.0.cmp(&left.0).then(by_time).then_with(|| left_title.cmp(right_title)).then_with(|| left.1.get("reference").and_then(Value::as_str).unwrap_or("").cmp(right.1.get("reference").and_then(Value::as_str).unwrap_or("")))
        });
        if let Some(warning) = truncation_warning("matches", ranked.len(), limit) {
            retrieval_warnings.push(warning);
        }
        ranked.truncate(limit);
        let data = Value::Array(ranked.iter().map(|(_, item)| item.clone()).collect());
        let heading_state = (states.len() == 1).then(|| states[0].as_str());
        let mut text = render::search_results(query, heading_state, &ranked);
        if !retrieval_warnings.is_empty() {
            text.push_str("\n\nSome Canvas areas could not be read:\n");
            text.push_str(&retrieval_warnings.join("\n"));
        }
        Ok(OperationResult { text, data, artifacts: Vec::new(), warnings: retrieval_warnings, next_action: None })
    }
    pub async fn read(&self, input: ReadInput) -> Result<OperationResult, AppError> {
        if input.targets.is_empty() {
            return Err(AppError::InvalidInput("read needs at least one target".to_string()));
        }
        if input.targets.len() > 100 {
            return Err(AppError::InvalidInput("read accepts at most 100 targets at a time".to_string()));
        }
        let session = self.session()?;
        let limit = input.limit.unwrap_or(20).clamp(1, 100) as usize;
        let view = input.view.unwrap_or_default();
        let mut courses = None;
        let mut records = Vec::new();
        let mut warnings = Vec::new();
        let mut entity_cache: BTreeMap<String, Value> = BTreeMap::new();
        for target in input.targets.iter().take(limit) {
            if virtual_state(target).is_some_and(|state| (!matches!(state, "calendar" | "today" | "todo" | "me") || !input.within.is_empty()) && courses.is_none()) {
                courses = Some(session.active_courses(100).await?);
            }
            if let Some((virtual_data, virtual_warnings)) = self.read_virtual(session, target, &input.within, &input.select, limit.saturating_sub(records.len()), courses.as_deref()).await? {
                warnings.extend(virtual_warnings);
                records.extend(virtual_data);
                if records.len() >= limit {
                    records.truncate(limit);
                    break;
                }
                continue;
            }
            if courses.is_none() {
                courses = Some(session.active_courses(100).await?);
            }
            let course_list = courses.as_deref().unwrap_or_default();
            let resolved = self.resolve_target(session, target, &input.within, course_list).await?;
            let key = resolved.key();
            let value = if let Some(value) = entity_cache.get(&key) {
                value.clone()
            } else {
                let value = session.read_entity(&resolved, &view, &input.select, input.depth.unwrap_or(1)).await?;
                entity_cache.insert(key.clone(), value.clone());
                value
            };
            if resolved.kind == "assignment" && read_requests_submission_evidence(&view, &input.select) && !has_submission_evidence(&value) {
                warnings.push(format!("{}: submission data unavailable; workflow is unknown", resolved.title));
            }
            records.push(json!({
                "reference": key,
                "kind": resolved.kind,
                "id": resolved.id,
                "title": resolved.title,
                "data": value,
            }));
            if records.len() >= limit {
                break;
            }
        }
        warnings.sort();
        warnings.dedup();
        let text = render::read_results(&records, &view);
        Ok(OperationResult { text, data: Value::Array(records), artifacts: Vec::new(), warnings, next_action: None })
    }
    pub async fn save(&self, input: SaveInput) -> Result<OperationResult, AppError> {
        if input.targets.is_empty() {
            return Err(AppError::InvalidInput("save needs at least one target".to_string()));
        }
        if input.targets.len() > 100 {
            return Err(AppError::InvalidInput("save accepts at most 100 targets at a time".to_string()));
        }
        let session = self.session()?;
        let courses = session.active_courses(100).await?;
        let root = PathBuf::from(input.to.unwrap_or_else(|| "./Canvas".to_string()));
        render::ensure_safe_destination(&root).await?;
        fs::create_dir_all(&root).await?;
        let conflict = input.conflict.unwrap_or_default();
        let mode = input.mode.unwrap_or_default();
        let mut artifacts = Vec::new();
        for target in &input.targets {
            let resolved = self.resolve_target(session, target, &[], &courses).await?;
            let effective = match mode {
                SaveMode::Auto if resolved.kind == "file" => SaveMode::Files,
                SaveMode::Auto => SaveMode::Snapshot,
                ref selected => selected.clone(),
            };
            match effective {
                SaveMode::Files => {
                    let file = session.file_detail(&resolved).await?;
                    let url = file.get("url").or_else(|| file.get("download_url")).and_then(Value::as_str).ok_or_else(|| AppError::NotFound(format!("download link for {}", resolved.title)))?;
                    let name = render::safe_filename(file.get("filename").and_then(Value::as_str).unwrap_or(&resolved.title));
                    let destination = render::choose_path(&root, &name, &conflict).await?;
                    if matches!(conflict, ConflictMode::Skip) && fs::try_exists(&destination).await? {
                        continue;
                    }
                    let bytes = session.download(url, &destination).await?;
                    artifacts.push(Artifact { path: destination.display().to_string(), bytes, kind: "file".to_string() });
                }
                SaveMode::Snapshot => {
                    let view = input.view.clone().unwrap_or(View::Context);
                    let value = session.read_entity(&resolved, &view, &[], input.depth.unwrap_or(1)).await?;
                    let record = json!({
                        "reference": resolved.key(),
                        "kind": resolved.kind.clone(),
                        "id": resolved.id.clone(),
                        "title": resolved.title.clone(),
                        "data": value,
                    });
                    let text = render::read_results(&[record], &view);
                    let name = render::safe_filename(&resolved.title);
                    let destination = render::choose_path(&root, &format!("{name}.md"), &conflict).await?;
                    if matches!(conflict, ConflictMode::Skip) && fs::try_exists(&destination).await? {
                        continue;
                    }
                    render::atomic_write(&destination, text.as_bytes()).await?;
                    artifacts.push(Artifact { path: destination.display().to_string(), bytes: text.len() as u64, kind: "snapshot".to_string() });
                }
                SaveMode::Auto => unreachable!(),
            }
        }
        let text = render::saved_results(&artifacts);
        Ok(OperationResult { text, data: serde_json::to_value(&artifacts)?, artifacts, warnings: Vec::new(), next_action: None })
    }
    pub async fn plan(&self, input: PlanInput) -> Result<OperationResult, AppError> {
        if input.actions.is_empty() {
            return Err(AppError::InvalidInput("plan needs at least one action".to_string()));
        }
        if input.actions.len() > 16 {
            return Err(AppError::InvalidInput("a plan can contain at most 16 actions".to_string()));
        }
        let session = self.session()?;
        let profile = self.profile()?;
        let current_user = session.current_user().await?;
        let user_id = current_user.get("id").and_then(|value| value.as_str().map(ToOwned::to_owned).or_else(|| value.as_i64().map(|id| id.to_string()))).ok_or_else(|| AppError::Config("Canvas did not return the current user ID for plan binding.".to_string()))?;
        let courses = session.active_courses(100).await?;
        let mut planned = Vec::new();
        for action in input.actions {
            let target = self.resolve_target(session, &action.target, &[], &courses).await?;
            let before = session.preflight(&target, &action).await?;
            let file = if let Some(path) = &action.file { Some(render::file_stamp(Path::new(path)).await?) } else { None };
            planned.push(PlannedAction { input: action, target, before, file });
        }
        let created_at = now();
        let expires_at = created_at + 15 * 60;
        let nonce = Uuid::new_v4().to_string();
        let fingerprint = fingerprint("canvas.plan.v2", &user_id, profile, &planned, created_at, expires_at, &nonce)?;
        let token = format!("p_{}", &fingerprint[..20]);
        let record = PlanRecord { schema_version: "canvas.plan.v2".to_string(), token: token.clone(), profile: profile.name.clone(), base_url: profile.base_url.clone(), user_id, created_at, expires_at, nonce, actions: planned, fingerprint, committed: false, uncertain: false };
        self.inner.plans.save(&record).await?;
        let text = render::plan_preview(&record);
        let next_action = NextAction::ask_user("Show this exact preview to the user and get fresh, explicit approval. Only after they approve, call school_commit with these arguments. If they change anything, prepare again.", Some(("school_commit", json!({"plan": token}))));
        Ok(OperationResult { text, data: serde_json::to_value(record)?, artifacts: Vec::new(), warnings: Vec::new(), next_action: Some(next_action) })
    }
    pub async fn commit(&self, input: CommitInput) -> Result<OperationResult, AppError> {
        let claim = self.inner.plans.claim(&input.plan).await?;
        let result = self.commit_claimed(input).await;
        self.inner.plans.release(claim).await;
        result
    }
    async fn commit_claimed(&self, input: CommitInput) -> Result<OperationResult, AppError> {
        let session = self.session()?;
        let profile = self.profile()?;
        let mut record = self.inner.plans.load(&input.plan).await?;
        if record.committed || record.uncertain {
            return Err(AppError::PlanConsumed { uncertain: record.uncertain });
        }
        if record.expires_at <= now() {
            return Err(AppError::PlanExpired);
        }
        if record.schema_version != "canvas.plan.v2" || record.profile != profile.name || record.base_url != profile.base_url {
            return Err(AppError::PlanChanged);
        }
        let current_user = session.current_user().await?;
        let current_user_id = current_user.get("id").and_then(|value| value.as_str().map(ToOwned::to_owned).or_else(|| value.as_i64().map(|id| id.to_string()))).ok_or_else(|| AppError::Config("Canvas did not return the current user ID for plan binding.".to_string()))?;
        if current_user_id != record.user_id {
            return Err(AppError::PlanChanged);
        }
        let expected = fingerprint("canvas.plan.v2", &record.user_id, profile, &record.actions, record.created_at, record.expires_at, &record.nonce)?;
        if expected != record.fingerprint || format!("p_{}", &expected[..20]) != record.token {
            return Err(AppError::PlanChanged);
        }
        for action in &record.actions {
            if let Some(file) = &action.file {
                let current = render::file_stamp(Path::new(&file.path)).await?;
                if current.digest != file.digest || current.bytes != file.bytes {
                    return Err(AppError::PlanChanged);
                }
            }
            let current = session.preflight(&action.target, &action.input).await?;
            if !same_precondition(&action.before, &current) {
                return Err(AppError::PlanChanged);
            }
        }
        record.uncertain = true;
        self.inner.plans.save(&record).await?;
        let mut completed = Vec::new();
        let mut changed_targets = std::collections::BTreeSet::new();
        for (index, action) in record.actions.iter().enumerate() {
            match self.commit_step(session, action, changed_targets.contains(&action.target.key())).await {
                Ok(entry) => {
                    changed_targets.insert(action.target.key());
                    completed.push(entry);
                }
                Err(failure) => return Err(self.finish_incomplete(&mut record, completed, index, failure).await),
            }
        }
        record.committed = true;
        record.uncertain = false;
        let mut warnings = Vec::new();
        if let Err(error) = self.inner.plans.save(&record).await {
            // Never turn verified writes into a failure; that would invite a duplicate re-prepare.
            warnings.push(format!("Every change was applied and verified, but the plan could not be marked committed ({error}). Never commit this plan again."));
        }
        let text = render::commit_results(&completed);
        Ok(OperationResult { text, data: Value::Array(completed), artifacts: Vec::new(), warnings, next_action: None })
    }
    /// Recheck, write, and verify one action. The failure says whether Canvas may have been changed.
    async fn commit_step(&self, session: &CanvasSession, action: &PlannedAction, target_changed_by_this_commit: bool) -> Result<Value, StepFailure> {
        let current = session.preflight(&action.target, &action.input).await.map_err(|error| StepFailure { error, write: WriteState::NotAttempted })?;
        // An earlier action in this same commit legitimately changed this target's state digest.
        if !target_changed_by_this_commit && !same_precondition(&action.before, &current) {
            return Err(StepFailure { error: AppError::PlanChanged, write: WriteState::NotAttempted });
        }
        let value = match session.commit_action(action).await {
            Ok(value) => value,
            Err(error) => {
                let write = if write_definitely_rejected(&error) { WriteState::Rejected } else { WriteState::Uncertain };
                if write == WriteState::Uncertain {
                    session.clear_caches().await;
                    self.inner.academic.invalidate();
                }
                return Err(StepFailure { error, write });
            }
        };
        session.clear_caches().await;
        self.inner.academic.invalidate();
        let readback = session.read_after_write(action, &value).await.map_err(|error| StepFailure { error: AppError::StateUncertain(format!("Canvas accepted the write but the readback failed: {error}")), write: WriteState::Uncertain })?;
        let verification = verify_postcondition(&action.input, &value, &readback);
        if !verification.verified {
            return Err(StepFailure { error: AppError::StateUncertain(verification.scope), write: WriteState::Uncertain });
        }
        Ok(json!({"target": action.target.key(), "op": action.input.op, "status": "done", "result": render::normalize_value(value), "readback": render::normalize_value(readback), "verified": true, "verification_scope": verification.scope}))
    }
    /// Persist the honest plan state after a failed step and describe exactly what landed.
    async fn finish_incomplete(&self, record: &mut PlanRecord, completed: Vec<Value>, index: usize, failure: StepFailure) -> AppError {
        if completed.is_empty() && failure.write == WriteState::NotAttempted {
            // Nothing was sent to Canvas: lift the tombstone so the plan's state is not falsely uncertain.
            record.uncertain = false;
            let _ = self.inner.plans.save(record).await;
            return failure.error;
        }
        let plan_state_saved = match failure.write {
            WriteState::Uncertain => true, // the durable uncertainty marker is already saved
            WriteState::NotAttempted | WriteState::Rejected => {
                record.uncertain = false;
                record.committed = true;
                self.inner.plans.save(record).await.is_ok()
            }
        };
        let failed = &record.actions[index];
        let (op, target) = (failed.input.op.as_str(), failed.target.key());
        let not_attempted = record.actions[index + 1..].iter().map(|action| json!({"target": action.target.key(), "op": action.input.op})).collect::<Vec<_>>();
        let uncertain = failure.write == WriteState::Uncertain;
        let done = completed.len();
        let mut message = match (uncertain, done) {
            (true, 0) => format!("Canvas may have applied {op} on {target}, but it could not be confirmed: {}", failure.error),
            (true, _) => format!("{done} change(s) were applied and verified; {op} on {target} may also have been applied but could not be confirmed: {}", failure.error),
            (false, 0) => format!("Canvas rejected {op} on {target}; nothing was changed: {}", failure.error),
            (false, _) => format!("{done} change(s) were applied and verified; {op} on {target} was not applied: {}", failure.error),
        };
        if !not_attempted.is_empty() {
            message.push_str(&format!(" {} later action(s) were not attempted.", not_attempted.len()));
        }
        let write = match failure.write {
            WriteState::NotAttempted => "not_attempted",
            WriteState::Rejected => "rejected",
            WriteState::Uncertain => "uncertain",
        };
        let report = json!({"completed": completed, "failed": {"target": target, "op": op, "write": write, "reason": failure.error.to_string()}, "not_attempted": not_attempted, "plan_state_saved": plan_state_saved});
        AppError::CommitIncomplete { message, uncertain, report }
    }
    pub async fn api(&self, input: ApiInput) -> Result<OperationResult, AppError> {
        if !input.path.starts_with("/api/") {
            return Err(AppError::InvalidInput("api only reads a same-school /api/ path".to_string()));
        }
        if input.path.contains(['?', '#']) {
            return Err(AppError::InvalidInput("put API query values in params instead of the path".to_string()));
        }
        if input.params.keys().any(|key| {
            let key = key.to_ascii_lowercase();
            key == "token" || key.contains("access_token") || key.contains("refresh_token") || key.contains("secret") || key.contains("signature") || key.contains("verifier") || key == "authorization" || key == "cookie"
        }) {
            return Err(AppError::InvalidInput("API query values cannot contain credentials or signed-link fields".to_string()));
        }
        let destination = if let Some(path) = input.save_to {
            let destination = PathBuf::from(path);
            render::ensure_safe_destination(&destination).await?;
            Some(destination)
        } else {
            None
        };
        let session = self.session()?;
        let limit = input.limit.unwrap_or(50).clamp(1, 200) as usize;
        let data = session.read_api(&input.path, &input.params, limit).await?;
        if let Some(destination) = destination {
            let safe_data = render::normalize_value(data);
            render::atomic_write(&destination, &serde_json::to_vec_pretty(&safe_data)?).await?;
            let bytes = fs::metadata(&destination).await?.len();
            let artifact = Artifact { path: destination.display().to_string(), bytes, kind: "api-read".to_string() };
            return Ok(OperationResult { text: format!("Saved the Canvas read — {bytes} bytes — {}", destination.display()), data: json!(artifact), artifacts: vec![artifact], warnings: Vec::new(), next_action: None });
        }
        let projected = render::project_value(data, &input.select, limit);
        Ok(OperationResult { text: render::json_as_text(&projected), data: projected, artifacts: Vec::new(), warnings: Vec::new(), next_action: None })
    }
    pub async fn agenda(&self, input: AgendaInput) -> Result<OperationResult, AppError> {
        let timezone = self.inner.profile.as_ref().and_then(|p| p.timezone.as_deref());
        let date = workflow_date(input.date.as_deref(), canvas::profile_today(timezone))?;
        let limit = input.limit.unwrap_or(20).clamp(1, 50) as usize;
        let session = self.session()?;
        let courses = session.active_courses(100).await?;
        let scope = self.resolve_course_scope(&input.within, &courses).await?;
        let planner = async { if input.include_calendar { Some(session.planner_collection_window(scope.as_deref(), Some(date), Some(date), 200).await) } else { None } };
        let (source, planner) = tokio::join!(session.assignment_sources_for_courses(&courses, scope.as_deref(), 100), planner);
        let source = source?;
        let mut warnings = source.warnings;
        let mut assignments = source.items.into_iter().filter(|item| item.get("due").and_then(Value::as_str).and_then(|value| canvas::local_date_in_timezone(value, timezone)) == Some(date)).collect::<Vec<_>>();
        // The planner repeats assignments; dedupe against the full day list so completed work hidden
        // below cannot come back as a calendar entry.
        let represented = assignments.clone();
        let mut completed_hidden = 0_usize;
        if !input.include_completed {
            assignments.retain(|item| {
                let completed = matches!(item.get("status").and_then(Value::as_str), Some("submitted" | "graded" | "pending_review" | "complete")) || item.get("excused").and_then(Value::as_bool) == Some(true);
                if completed {
                    completed_hidden += 1;
                }
                !completed
            });
        }
        if let Some(query) = input.query.as_deref().filter(|query| !query.trim().is_empty()) {
            assignments.retain(|item| render::match_score(query, item) > 0);
        }
        let total_assignments = assignments.len();
        if let Some(warning) = truncation_warning("assignments due that day", total_assignments, limit) {
            warnings.push(warning);
        }
        assignments.truncate(limit);
        let mut calendar = Vec::new();
        if let Some(planner) = planner {
            match planner {
                Ok(found) => {
                    if found.capped {
                        warnings.push(format!("planner: truncated at {} items; narrow the date or course scope", ACTIVITY_LIMIT));
                    }
                    calendar = found.items.into_iter().filter(|item| item.get("due").and_then(Value::as_str).and_then(|value| canvas::local_date_in_timezone(value, timezone)) == Some(date)).filter(|item| !same_work_item(item, &represented)).take(limit).collect();
                }
                Err(error) if is_optional_read_error(&error) => {
                    warnings.push(format!("calendar: could not be read ({error})"));
                }
                Err(error) => return Err(error),
            }
        }
        warnings.sort();
        if let Some(query) = input.query.as_deref().filter(|query| !query.trim().is_empty()) {
            calendar.retain(|item| render::match_score(query, item) > 0);
        }
        let data = json!({
            "date": date.to_string(),
            "timezone": timezone.unwrap_or("machine-local"),
            "assignments": assignments,
            "calendar": calendar,
            "counts": {
                "assignments": assignments.len(),
                "assignments_total": total_assignments,
                "calendar": calendar.len(),
                "completed_hidden": completed_hidden
            }
        });
        let text = append_warnings(render::agenda_results(date, &data), &warnings);
        Ok(OperationResult { text, data, artifacts: Vec::new(), warnings, next_action: None })
    }
    pub async fn review(&self, input: ReviewInput) -> Result<OperationResult, AppError> {
        let timezone = self.inner.profile.as_ref().and_then(|p| p.timezone.as_deref());
        let (from, to) = review_dates_in_timezone(input.from.as_deref(), input.to.as_deref(), timezone)?;
        let limit = input.limit.unwrap_or(20).clamp(1, 50) as usize;
        let session = self.session()?;
        let courses = session.active_courses(100).await?;
        let scope = self.resolve_course_scope(&input.within, &courses).await?;
        // The planner is always read: its per-item flags are the only cheap source of instructor feedback.
        let planner = async { Some(session.planner_collection_window(scope.as_deref(), Some(from), Some(to), 200).await) };
        let (source, planner) = tokio::join!(session.assignment_sources_for_courses(&courses, scope.as_deref(), 100), planner);
        let source = source?;
        let mut warnings = source.warnings;
        let assignments = source.items;
        let in_range = |item: &Value| item.get("due").and_then(Value::as_str).and_then(|value| canvas::local_date_in_timezone(value, timezone)).is_some_and(|date| date >= from && date <= to);
        let mut due = assignments.iter().filter(|item| in_range(item)).cloned().collect::<Vec<_>>();
        if input.unfinished_only {
            due.retain(|item| !is_finished_work(item));
        }
        let mut missing = assignments.iter().filter(|item| item.get("missing").and_then(Value::as_bool) == Some(true)).cloned().collect::<Vec<_>>();
        let today = canvas::profile_today(timezone);
        let mut overdue = assignments.iter().filter(|item| item.get("missing").and_then(Value::as_bool) == Some(true) && item.get("due").and_then(Value::as_str).and_then(|value| canvas::local_date_in_timezone(value, timezone)).is_some_and(|date| date < today)).cloned().collect::<Vec<_>>();
        // Feedback means instructor comments. Only the planner's per-item flag shows them, and it covers items
        // due in the requested range (scopes.feedback says so). A score alone is listed under graded instead.
        let planner_feedback_ids: Option<std::collections::BTreeSet<String>> = match &planner {
            Some(Ok(found)) => Some(found.items.iter().filter(|item| is_planner_assignment(item) && item.get("has_feedback").and_then(Value::as_bool) == Some(true)).filter_map(|item| item.get("plannable_id").and_then(id_text)).collect()),
            _ => None,
        };
        if planner_feedback_ids.is_none() {
            warnings.push("feedback: the planner could not be read, so instructor comments were not checked".to_string());
        }
        let mut feedback = match &planner_feedback_ids {
            Some(ids) => assignments
                .iter()
                .filter(|item| in_range(item) && item.get("id").and_then(id_text).is_some_and(|id| ids.contains(&id)))
                .cloned()
                .map(|mut item| {
                    item["has_feedback"] = Value::Bool(true);
                    item
                })
                .collect::<Vec<_>>(),
            None => Vec::new(),
        };
        let mut graded = assignments.iter().filter(|item| in_range(item) && item.get("score").is_some_and(|value| !value.is_null())).cloned().collect::<Vec<_>>();
        let totals = json!({"due": due.len(), "missing": missing.len(), "overdue": overdue.len(), "feedback": feedback.len(), "graded": graded.len()});
        for (label, values) in [("due", &mut due), ("missing", &mut missing), ("overdue", &mut overdue), ("feedback", &mut feedback), ("graded", &mut graded)] {
            sort_work_items(values);
            if let Some(warning) = truncation_warning(&format!("{label} items"), values.len(), limit) {
                warnings.push(warning);
            }
            values.truncate(limit);
        }
        let mut calendar = Vec::new();
        if let (true, Some(planner)) = (input.include_calendar, planner) {
            match planner {
                Ok(found) => {
                    if found.capped {
                        warnings.push(format!("planner: truncated at {} items; narrow the date or course scope", ACTIVITY_LIMIT));
                    }
                    calendar = found.items.into_iter().filter(|item| item.get("due").and_then(Value::as_str).and_then(|value| canvas::local_date_in_timezone(value, timezone)).is_some_and(|date| date >= from && date <= to)).filter(|item| !same_work_item(item, &assignments)).take(limit).collect();
                }
                Err(error) if is_optional_read_error(&error) => {
                    warnings.push(format!("calendar: could not be read ({error})"));
                }
                Err(error) => return Err(error),
            }
        }
        warnings.sort();
        let data = json!({
            "from": from.to_string(),
            "to": to.to_string(),
            "timezone": timezone.unwrap_or("machine-local"),
            "sections": {
                "due": due,
                "missing": missing,
                "overdue": overdue,
                "feedback": feedback,
                "graded": graded,
                "calendar": calendar
            },
            "scopes": {
                "missing": "all_unfinished",
                "overdue": "all_unfinished",
                "feedback": "requested_due_range"
            },
            "counts": {
                "due": due.len(),
                "missing": missing.len(),
                "overdue": overdue.len(),
                "feedback": feedback.len(),
                "graded": graded.len(),
                "calendar": calendar.len()
            },
            "totals": totals
        });
        let text = append_warnings(render::review_results(from, to, &data), &warnings);
        Ok(OperationResult { text, data, artifacts: Vec::new(), warnings, next_action: None })
    }
    pub async fn assignment_context(&self, input: AssignmentContextInput) -> Result<OperationResult, AppError> {
        if input.target.trim().is_empty() {
            return Err(AppError::InvalidInput("assignment_context needs an assignment target".to_string()));
        }
        let session = self.session()?;
        let courses = session.active_courses(100).await?;
        let resolved = self.resolve_target(session, &input.target, &input.within, &courses).await?;
        if resolved.kind != "assignment" {
            return Err(AppError::InvalidInput(format!("assignment_context needs an assignment, not {}", resolved.kind)));
        }
        let depth = input.depth.unwrap_or(1).min(1);
        let value = session.read_entity(&resolved, &View::Context, &[], depth).await?;
        let mut warnings = Vec::new();
        let placement = if depth > 0 {
            match session.assignment_placement(&resolved).await {
                Ok(placement) => Some(placement),
                Err(error) if is_optional_read_error(&error) => {
                    warnings.push(format!("module placement: could not be read ({error})"));
                    None
                }
                Err(error) => return Err(error),
            }
        } else {
            None
        };
        let task = assignment::compile(&value, &resolved, placement);
        if task.state.submission_evidence == EvidenceState::Unavailable {
            warnings.push("submission state: Canvas did not include submission data; workflow is unknown".into());
        }
        if task.coverage.instructions == EvidenceState::Unavailable {
            warnings.push("instructions: Canvas did not provide assignment instructions".into());
        }
        if value.get("description_truncated").and_then(Value::as_bool) == Some(true) {
            warnings.push(format!("instructions: truncated at 16,000 characters; read the full text with school(intent=\"raw\", path=\"{}\", select=[\"description\"])", resolved.endpoint));
        }
        if task.route.mode == RouteMode::Unknown {
            warnings.push("deliverable: Canvas did not identify an assignment format".into());
        }
        let record = json!({
            "reference": resolved.key(),
            "kind": resolved.kind,
            "id": resolved.id,
            "title": task.identity.title,
            "data": value,
        });
        let mut text = render::read_results(std::slice::from_ref(&record), &View::Context);
        text.push_str("\n\nNext: ");
        text.push_str(task.route.next_action);
        let next_action = NextAction::host_action(task.route.next_action);
        let data = json!({"task": task, "source": record});
        let text = append_warnings(text, &warnings);
        Ok(OperationResult { text, data, artifacts: Vec::new(), warnings, next_action: Some(next_action) })
    }
    pub async fn resources(&self, input: ResourcesInput) -> Result<OperationResult, AppError> {
        let limit = input.limit.unwrap_or(20).clamp(1, 50);
        let found = self.search(SearchInput { q: input.query, within: input.within, kinds: ["file", "page", "module", "module-item"].into_iter().map(ToOwned::to_owned).collect(), states: Vec::new(), from: None, to: None, limit: Some(limit) }).await?;
        let mut text = found.text;
        let mut warnings = found.warnings;
        let mut artifacts = Vec::new();
        let mut saved = Value::Array(Vec::new());
        if let Some(to) = input.save_to {
            let targets = found.data.as_array().into_iter().flatten().filter_map(|item| item.get("reference").and_then(Value::as_str)).map(ToOwned::to_owned).collect::<Vec<_>>();
            if targets.is_empty() {
                warnings.push("No matching resources were available to save.".to_string());
            } else {
                let saved_result = self.save(SaveInput { targets, to: Some(to), mode: Some(SaveMode::Auto), view: Some(View::Context), depth: Some(1), conflict: input.conflict }).await?;
                text.push_str("\n\n");
                text.push_str(&saved_result.text);
                artifacts = saved_result.artifacts;
                saved = saved_result.data;
                warnings.extend(saved_result.warnings);
            }
        }
        warnings.sort();
        let data = json!({"items": found.data, "saved": saved});
        Ok(OperationResult { text, data, artifacts, warnings, next_action: None })
    }
    pub async fn maintenance(input: MaintenanceInput) -> Result<OperationResult, AppError> {
        let root = input.root.or_else(|| env::var("CANVAS_PLUGIN_ROOT").ok()).map(PathBuf::from).unwrap_or(env::current_dir()?);
        let checks = inspect_plugin(&root)?;
        let warnings = checks.as_array().into_iter().flatten().filter(|check| matches!(check.get("status").and_then(Value::as_str), Some("warn" | "fail"))).filter_map(|check| Some(format!("{}: {}", check.get("status")?.as_str()?, check.get("detail")?.as_str()?))).collect::<Vec<_>>();
        let data = json!({
            "root": root.display().to_string(),
            "checks": checks,
        });
        Ok(OperationResult { text: render::maintenance_results(&data), data, artifacts: Vec::new(), warnings, next_action: None })
    }
    async fn resolve_course_scope(&self, within: &[String], courses: &[Value]) -> Result<Option<String>, AppError> {
        self.bootstrap_student_context(courses).await?;
        if within.len() > 1 {
            return Err(AppError::InvalidInput("within accepts one course or parent name".to_string()));
        }
        let Some(value) = within.first() else {
            return Ok(None);
        };
        let saved = self.inner.profile.as_ref().filter(|profile| durable_context_enabled(profile)).and_then(|profile| context::load_profile(&profile.name, &profile.base_url).ok().flatten());
        let aliases = saved
            .iter()
            .flat_map(|saved| saved.courses.iter())
            .filter_map(|course| {
                let id = course.id.clone()?;
                let names = course.aliases.iter().flatten().chain(course.period.iter()).chain(course.teacher.iter()).chain(course.name.iter()).chain(course.code.iter()).cloned().collect();
                Some((id, names))
            })
            .collect::<Vec<_>>();
        match_course_scope(value, courses, &aliases)
    }
    async fn resolve_target(&self, session: &CanvasSession, target: &str, within: &[String], courses: &[Value]) -> Result<EntityRef, AppError> {
        if target.trim().is_empty() {
            return Err(AppError::InvalidInput("the Canvas target cannot be empty".to_string()));
        }
        if let Some(reference) = render::parse_reference(target) {
            return Ok(reference);
        }
        if let Some(reference) = render::parse_canvas_url(target, session.base_url())? {
            return Ok(reference);
        }
        let short = render::short_reference(target);
        let (qualified_course, qualified_title) = match short {
            Some((_, id)) => (None, id),
            None => target.split_once('>').map(|(course, title)| (Some(course.trim()), title.trim())).unwrap_or((None, target.trim())),
        };
        let kind_allowed = |item: &Value| short.is_none_or(|(kind, _)| item.get("kind").and_then(Value::as_str) == Some(kind));
        let id_only = |item: &Value| short.is_none() || item.get("id").and_then(Value::as_str) == Some(qualified_title);
        let normalized = render::normalize_name(qualified_title);
        let scope = if let Some(course) = qualified_course { if within.is_empty() { self.resolve_course_scope(&[course.to_string()], courses).await? } else { self.resolve_course_scope(within, courses).await? } } else { self.resolve_course_scope(within, courses).await? };
        let mut matches = Vec::new();
        for course in courses.iter().filter(|_| short.is_none()) {
            let course_id = course.get("id").and_then(Value::as_str).unwrap_or_default();
            if scope.as_deref().is_some_and(|id| id != course_id) {
                continue;
            }
            let course_title = course.get("name").and_then(Value::as_str).unwrap_or("Course");
            if course.get("id").and_then(Value::as_str) == Some(qualified_title) || render::normalize_name(course_title) == normalized {
                matches.push(EntityRef { kind: "course".to_string(), id: course_id.to_string(), course_id: Some(course_id.to_string()), title: course_title.to_string(), endpoint: format!("/api/v1/courses/{course_id}") });
            }
        }
        if matches.len() == 1 && matches[0].kind == "course" {
            return Ok(matches.remove(0));
        }
        let assignment_kinds = ["assignment".to_string()];
        for item in session.search_sources(courses, scope.as_deref(), &assignment_kinds, 100).await?.items {
            let title = item.get("title").and_then(Value::as_str).unwrap_or("");
            if !kind_allowed(&item) || !id_only(&item) || (item.get("id").and_then(Value::as_str) != Some(qualified_title) && render::normalize_name(title) != normalized) {
                continue;
            }
            let Some(reference) = item.get("reference").and_then(Value::as_str).and_then(render::parse_reference) else {
                continue;
            };
            matches.push(EntityRef { title: item.get("course").and_then(Value::as_str).map(|course| format!("{course} > {title}")).unwrap_or_else(|| title.to_string()), ..reference });
        }
        if matches.is_empty() {
            let kinds = ["module".to_string(), "page".to_string(), "file".to_string(), "discussion".to_string()];
            for item in session.search_sources(courses, scope.as_deref(), &kinds, 100).await?.items {
                let title = item.get("title").and_then(Value::as_str).unwrap_or("");
                if !kind_allowed(&item) || !id_only(&item) || (item.get("id").and_then(Value::as_str) != Some(qualified_title) && render::normalize_name(title) != normalized) {
                    continue;
                }
                let Some(reference) = item.get("reference").and_then(Value::as_str).and_then(render::parse_reference) else {
                    continue;
                };
                matches.push(EntityRef { title: item.get("course").and_then(Value::as_str).map(|course| format!("{course} > {title}")).unwrap_or_else(|| title.to_string()), ..reference });
            }
        }
        match matches.len() {
            0 => Err(AppError::NotFound(format!("\"{target}\""))),
            1 => Ok(matches.remove(0)),
            _ => Err(AppError::Ambiguous(render::ambiguity_message(target, &matches))),
        }
    }
    async fn read_virtual(&self, session: &CanvasSession, target: &str, within: &[String], select: &[String], limit: usize, courses: Option<&[Value]>) -> Result<Option<(Vec<Value>, Vec<String>)>, AppError> {
        let state = virtual_state(target);
        let Some(state) = state else {
            return Ok(None);
        };
        if limit == 0 {
            return Ok(Some((Vec::new(), Vec::new())));
        }
        if matches!(state, "courses" | "me") && !within.is_empty() {
            return Err(AppError::InvalidInput("this view does not use a course scope".to_string()));
        }
        let scope = if matches!(state, "calendar" | "today" | "todo" | "activity" | "courses" | "me") && within.is_empty() {
            None
        } else {
            let courses = courses.ok_or_else(|| AppError::Config("Canvas course list was not loaded for this view.".to_string()))?;
            self.resolve_course_scope(within, courses).await?
        };
        let source = session.virtual_collection(state, scope.as_deref(), limit, self.inner.profile.as_ref().and_then(|profile| profile.timezone.as_deref())).await?;
        let items = source
            .items
            .into_iter()
            .map(render::normalize_value)
            .map(|value| {
                json!({
                    "reference": value.get("reference").cloned().unwrap_or(Value::Null),
                    "kind": value.get("kind").cloned().unwrap_or(Value::String("item".to_string())),
                    "title": value.get("title").cloned().unwrap_or(Value::String("Canvas item".to_string())),
                    "data": if select.is_empty() { value } else { render::select_value(value, select) }
                })
            })
            .collect::<Vec<_>>();
        Ok(Some((items, source.warnings)))
    }
}
/// A course whose end date or concluded state has passed; hidden from `profile` unless `include_past`.
const MAX_TEACHERS_SHOWN: usize = 5;
fn course_has_ended(course: &Value) -> bool {
    let ended = |key: &str| course.get(key).and_then(Value::as_str).and_then(|value| DateTime::parse_from_rfc3339(value).ok()).is_some_and(|end| end < Utc::now());
    course.get("workflow_state").and_then(Value::as_str) == Some("completed") || course.get("concluded").and_then(Value::as_bool) == Some(true) || ended("end_at")
}
/// What an agent sees about each course: reference, name, code, teachers, and dates.
fn course_summary(course: &Value) -> Value {
    let id = course.get("id").and_then(Value::as_str).unwrap_or_default();
    let teachers = course.get("teachers").and_then(Value::as_array).into_iter().flatten().filter_map(|teacher| teacher.get("display_name").or_else(|| teacher.get("name")).and_then(Value::as_str)).map(|name| render::compact_text(name, 80)).collect::<Vec<_>>();
    // Shared or template courses can list hundreds of teacher-role users; keep the first few.
    let teacher_total = teachers.len();
    let teachers = teachers.into_iter().take(MAX_TEACHERS_SHOWN).collect::<Vec<_>>();
    json!({
        "reference": format!("course:{id}"),
        "name": course.get("name").and_then(Value::as_str),
        "code": course.get("course_code").and_then(Value::as_str),
        "teachers": teachers,
        "teachers_total": (teacher_total > MAX_TEACHERS_SHOWN).then_some(teacher_total),
        "start_at": course.get("start_at").and_then(Value::as_str),
        "end_at": course.get("end_at").and_then(Value::as_str),
    })
}
/// Resolve one course scope. Precedence: exact ID (bare or `course:ID`), then exact
/// name/code/teacher/remembered alias, then a unique whole-word phrase in the name or code
/// (so "Biology" finds "AP Biology - Period 2"). Ambiguity and misses name the candidates.
fn match_course_scope(value: &str, courses: &[Value], aliases: &[(String, Vec<String>)]) -> Result<Option<String>, AppError> {
    let normalized = render::normalize_name(value);
    let id_query = normalized.strip_prefix("course:").unwrap_or(&normalized);
    let id_of = |course: &Value| course.get("id").and_then(Value::as_str).map(ToOwned::to_owned);
    if let Some(id) = courses.iter().filter_map(id_of).find(|id| id == id_query) {
        return Ok(Some(id));
    }
    let field = |course: &Value, key: &str| render::normalize_name(course.get(key).and_then(Value::as_str).unwrap_or(""));
    let teacher_is = |course: &Value| course.get("teachers").and_then(Value::as_array).is_some_and(|teachers| teachers.iter().any(|teacher| render::normalize_name(teacher.get("display_name").or_else(|| teacher.get("name")).and_then(Value::as_str).unwrap_or("")) == normalized));
    let active_ids = courses.iter().filter_map(id_of).collect::<std::collections::BTreeSet<_>>();
    let mut exact = courses.iter().filter(|course| field(course, "name") == normalized || field(course, "course_code") == normalized || teacher_is(course)).filter_map(id_of).collect::<std::collections::BTreeSet<_>>();
    exact.extend(aliases.iter().filter(|(id, names)| active_ids.contains(id) && names.iter().any(|name| render::normalize_name(name) == normalized)).map(|(id, _)| id.clone()));
    let matched = if exact.is_empty() { courses.iter().filter(|course| contains_phrase(&field(course, "name"), &normalized) || contains_phrase(&field(course, "course_code"), &normalized)).filter_map(id_of).collect() } else { exact };
    match matched.len() {
        1 => Ok(matched.into_iter().next()),
        0 if normalized.starts_with("course:") => Ok(Some(id_query.to_string())),
        0 => Err(AppError::NotFound(format!("course \"{value}\" is not one of your active courses. Active courses: {}", course_choices(courses, None)))),
        count => Err(AppError::Ambiguous(format!("course \"{value}\" matches {count} courses: {}. Retry with one of these references as course=", course_choices(courses, Some(&matched))))),
    }
}
/// True when every word of `needle` appears, in order and contiguously, as whole words of `haystack`.
fn contains_phrase(haystack: &str, needle: &str) -> bool {
    let words = |text: &str| text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(ToOwned::to_owned).collect::<Vec<_>>();
    let (haystack, needle) = (words(haystack), words(needle));
    !needle.is_empty() && haystack.windows(needle.len()).any(|window| window == needle.as_slice())
}
/// Compact `"Name" (course:ID)` list for recovery messages; Canvas names are untrusted, so bound them.
fn course_choices(courses: &[Value], only: Option<&std::collections::BTreeSet<String>>) -> String {
    const MAX_CHOICES: usize = 12;
    let choices = courses
        .iter()
        .filter_map(|course| {
            let id = course.get("id").and_then(Value::as_str)?;
            if only.is_some_and(|only| !only.contains(id)) {
                return None;
            }
            let name = course.get("name").or_else(|| course.get("course_code")).and_then(Value::as_str).unwrap_or("Untitled course");
            Some(format!("\"{}\" (course:{id})", render::compact_text(name, 80)))
        })
        .collect::<Vec<_>>();
    match choices.len() {
        0 => "none".to_string(),
        count if count > MAX_CHOICES => format!("{}, and {} more", choices[..MAX_CHOICES].join(", "), count - MAX_CHOICES),
        _ => choices.join(", "),
    }
}
/// Most items fetched from any single activity, to-do, or planner read. Activity is newest-first,
/// so reads usually stop at the window start long before this cap.
const ACTIVITY_LIMIT: usize = 200;
/// An explicit warning (code `truncated`) whenever a limit hides results, with the true total.
fn truncation_warning(what: &str, total: usize, limit: usize) -> Option<String> {
    (total > limit).then(|| format!("Results truncated: showing {limit} of {total} {what}. Raise limit (maximum 100) or narrow with course=, a query, or dates."))
}
/// Most recent timestamp on an item, for newest-first ordering (Canvas uses sortable ISO-8601 UTC).
fn item_time(item: &Value) -> String {
    ["updated_at", "created_at", "posted_at", "due"].iter().find_map(|key| item.get(*key).and_then(Value::as_str)).unwrap_or("").to_string()
}
/// Soonest due first; undated items last.
fn due_order(left: &Value, right: &Value) -> std::cmp::Ordering {
    let due = |item: &Value| item.get("due").or_else(|| item.get("due_at")).and_then(Value::as_str).map(ToOwned::to_owned);
    match (due(left), due(right)) {
        (Some(left), Some(right)) => left.cmp(&right),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}
/// `(kind, id) -> (title, course name, canonical reference)` for everything seen in this refresh.
fn describe_live_items(courses: &[Value], items: &[Value]) -> BTreeMap<(String, String), (String, Option<String>, String)> {
    let course_names = courses.iter().filter_map(|course| Some((course.get("id")?.as_str()?.to_string(), course.get("name").and_then(Value::as_str).unwrap_or("").to_string()))).collect::<BTreeMap<_, _>>();
    let mut live = courses.iter().filter_map(|course| Some((("course".to_string(), course.get("id")?.as_str()?.to_string()), (course.get("name").and_then(Value::as_str).unwrap_or("Course").to_string(), None, format!("course:{}", course.get("id")?.as_str()?))))).collect::<BTreeMap<_, _>>();
    for item in items {
        let (Some(kind), Some(id)) = (item.get("kind").and_then(Value::as_str), item.get("id").and_then(|id| id.as_str().map(ToOwned::to_owned).or_else(|| id.as_i64().map(|id| id.to_string())))) else { continue };
        let title = item.get("title").or_else(|| item.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
        let course = item.get("course").and_then(Value::as_str).map(ToOwned::to_owned).or_else(|| item.get("course_id").and_then(Value::as_str).and_then(|id| course_names.get(id).cloned()));
        let reference = item.get("reference").and_then(Value::as_str).map_or_else(|| format!("{kind}:{id}"), ToOwned::to_owned);
        live.insert((kind.to_string(), id), (title, course, reference));
    }
    live
}
/// A semantic change an agent can read and act on: what it is, where, and how to open it.
/// Grades and feedback are keyed `assignment:<id>:...` in the snapshot, so they point at their assignment.
fn describe_change(entity: &str, id: &str, change: &str, live: &BTreeMap<(String, String), (String, Option<String>, String)>) -> Value {
    let (lookup_kind, lookup_id) = match id.strip_prefix("assignment:").and_then(|rest| rest.split(':').next()) {
        Some(assignment) if matches!(entity, "grade" | "feedback") => ("assignment", assignment),
        _ => (entity, id),
    };
    let found = live.get(&(lookup_kind.to_string(), lookup_id.to_string()));
    let title = found.map(|(title, _, _)| title.as_str()).filter(|title| !title.is_empty());
    json!({
        "entity": entity,
        "id": id,
        "change": change,
        "title": title.map(|title| match entity { "grade" => format!("Grade: {title}"), "feedback" => format!("Feedback: {title}"), _ => title.to_string() }),
        "course": found.and_then(|(_, course, _)| course.clone()),
        "reference": found.map_or_else(|| format!("{lookup_kind}:{lookup_id}"), |(_, _, reference)| reference.clone()),
    })
}
fn durable_context_enabled(profile: &ActiveProfile) -> bool {
    profile.name != "hosted"
}
fn baseline_can_advance(runtime: &AcademicRuntime, warnings: &[String]) -> bool {
    warnings.is_empty() && runtime.snapshot.source_coverage.required.iter().all(|source| runtime.snapshot.source_coverage.complete.contains(source)) && runtime.snapshot.source_coverage.partial.is_empty()
}
fn read_requests_submission_evidence(view: &View, select: &[String]) -> bool {
    if select.is_empty() {
        return !matches!(view, View::Detail);
    }
    select.iter().any(|field| {
        let field = field.to_ascii_lowercase();
        field.starts_with("submission") || matches!(field.as_str(), "status" | "score" | "feedback")
    })
}
fn has_submission_evidence(value: &Value) -> bool {
    canvas::submission_has_evidence(value.get("submission")) || ["submission.id", "submission.attempt", "submission.submitted_at", "submission.workflow_state", "status", "score", "feedback"].iter().any(|key| value.get(*key).is_some_and(|item| !item.is_null()))
}
fn workflow_date(raw: Option<&str>, default: NaiveDate) -> Result<NaiveDate, AppError> {
    raw.map(parse_workflow_date).transpose().map(|date| date.unwrap_or(default))
}
fn review_dates_in_timezone(from: Option<&str>, to: Option<&str>, timezone: Option<&str>) -> Result<(NaiveDate, NaiveDate), AppError> {
    let today = canvas::profile_today(timezone);
    let days_since_monday = i64::from(today.weekday().num_days_from_monday());
    let default_from = today - ChronoDuration::days(days_since_monday);
    let default_to = default_from + ChronoDuration::days(6);
    let parsed_from = from.map(parse_workflow_date).transpose()?;
    let parsed_to = to.map(parse_workflow_date).transpose()?;
    // One bound alone means the seven days starting (from) or ending (to) there, not a single day.
    let (from, to) = match (parsed_from, parsed_to) {
        (Some(from), Some(to)) => (from, to),
        (Some(from), None) => (from, from + ChronoDuration::days(6)),
        (None, Some(to)) => (to - ChronoDuration::days(6), to),
        (None, None) => (default_from, default_to),
    };
    if from > to {
        return Err(AppError::InvalidInput("the review start date cannot be after the end date".to_string()));
    }
    Ok((from, to))
}
fn parse_workflow_date(value: &str) -> Result<NaiveDate, AppError> {
    NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d").map_err(|_| AppError::InvalidInput("dates use YYYY-MM-DD".to_string()))
}
/// A planner entry that is the same assignment as a list item: same Canvas id, or same title and course.
fn same_work_item(item: &Value, assignments: &[Value]) -> bool {
    // Canvas ids are per table: only an assignment-type planner entry can share an assignment's id.
    let planner_id = item.get("plannable_id").filter(|_| is_planner_assignment(item)).and_then(id_text);
    let title = item.get("title").and_then(Value::as_str).unwrap_or("");
    let course = item.get("course").and_then(Value::as_str).unwrap_or("");
    assignments.iter().any(|assignment| (planner_id.is_some() && assignment.get("id").and_then(id_text) == planner_id) || (assignment.get("title").and_then(Value::as_str) == Some(title) && assignment.get("course").and_then(Value::as_str) == Some(course)))
}
/// Submitted, graded, pending review, or excused work: nothing left for the student to do.
fn is_finished_work(item: &Value) -> bool {
    matches!(item.get("status").and_then(Value::as_str), Some("submitted" | "graded" | "pending_review" | "complete")) || item.get("excused").and_then(Value::as_bool) == Some(true)
}
/// Planner entries keep Canvas's plannable type in `status`; quizzes are graded assignments too.
fn is_planner_assignment(item: &Value) -> bool {
    matches!(item.get("status").and_then(Value::as_str), Some("assignment" | "quiz"))
}
/// Canvas ids arrive as strings or numbers; compare them as text.
fn id_text(value: &Value) -> Option<String> {
    value.as_str().map(ToOwned::to_owned).or_else(|| value.as_i64().map(|id| id.to_string())).or_else(|| value.as_u64().map(|id| id.to_string()))
}
fn sort_work_items(values: &mut [Value]) {
    values.sort_by(|left, right| left.get("due").and_then(Value::as_str).unwrap_or("").cmp(right.get("due").and_then(Value::as_str).unwrap_or("")).then_with(|| left.get("title").and_then(Value::as_str).unwrap_or("").cmp(right.get("title").and_then(Value::as_str).unwrap_or(""))));
}
fn is_optional_read_error(error: &AppError) -> bool {
    matches!(error, AppError::PermissionDenied(_) | AppError::NotFound(_) | AppError::RateLimited | AppError::Network { .. }) || matches!(error, AppError::Http { status, .. } if *status >= 500)
}
fn append_warnings(mut text: String, warnings: &[String]) -> String {
    if !warnings.is_empty() {
        text.push_str("\n\nNotes:\n");
        text.push_str(&warnings.join("\n"));
    }
    text
}
/// Host-neutral package checks: valid manifests for whichever agent hosts are present, a portable
/// MCP entry, the two required skills with metadata, no generated debris, and no Canvas tokens.
fn inspect_plugin(root: &Path) -> Result<Value, AppError> {
    if !root.is_dir() {
        return Err(AppError::InvalidInput(format!("plugin folder does not exist: {}", root.display())));
    }
    let mut checks = Vec::new();
    let add = |checks: &mut Vec<Value>, name: &str, status: &str, detail: String| {
        checks.push(json!({"name": name, "status": status, "detail": detail}));
    };
    let mut manifests = 0;
    for manifest in [".claude-plugin/plugin.json", ".codex-plugin/plugin.json", ".claude-plugin/marketplace.json"] {
        match stdfs::read_to_string(root.join(manifest)) {
            Ok(text) => {
                manifests += usize::from(manifest.ends_with("plugin.json"));
                match serde_json::from_str::<Value>(&text) {
                    Ok(value) if value.get("name").and_then(Value::as_str).is_some_and(|name| !name.trim().is_empty()) && !text.contains("[TODO") => add(&mut checks, "manifest", "pass", format!("{manifest} is valid.")),
                    Ok(_) => add(&mut checks, "manifest", "fail", format!("{manifest} needs a name and no placeholders.")),
                    Err(error) => add(&mut checks, "manifest", "fail", format!("{manifest} is not valid JSON: {error}")),
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => add(&mut checks, "manifest", "fail", format!("{manifest} could not be read: {error}")),
        }
    }
    if manifests == 0 {
        add(&mut checks, "manifest", "fail", "No agent-host plugin manifest (.claude-plugin/plugin.json or .codex-plugin/plugin.json) was found.".to_string());
    }
    let server = stdfs::read_to_string(root.join(".mcp.json")).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).and_then(|value| value.pointer("/mcpServers/canvas/command").and_then(Value::as_str).map(ToOwned::to_owned));
    match server {
        Some(command) => add(&mut checks, "agent connection", "pass", format!(".mcp.json starts the canvas server with `{command}`.")),
        None => add(&mut checks, "agent connection", "fail", ".mcp.json must define mcpServers.canvas.command.".to_string()),
    }
    if !root.join("README.md").is_file() {
        add(&mut checks, "main guide", "fail", "README.md is missing.".to_string());
    }
    let skill_name = |path: &Path| stdfs::read_to_string(path).ok().filter(|text| text.starts_with("---") && text.contains("\ndescription:") && !text.contains("[TODO")).and_then(|text| text.lines().find_map(|line| line.strip_prefix("name:").map(|name| name.trim().trim_matches('"').to_string())));
    for required in ["school", "canvas-setup"] {
        let path = root.join("skills").join(required).join("SKILL.md");
        match skill_name(&path) {
            Some(name) if name == required => add(&mut checks, "skill", "pass", format!("skills/{required} is present with metadata.")),
            Some(name) => add(&mut checks, "skill", "fail", format!("skills/{required}/SKILL.md declares name \"{name}\".")),
            None => add(&mut checks, "skill", "fail", format!("skills/{required}/SKILL.md is missing or lacks name/description metadata.")),
        }
    }
    for entry in stdfs::read_dir(root.join("skills")).into_iter().flatten().flatten() {
        let path = entry.path().join("SKILL.md");
        if entry.path().is_dir() && skill_name(&path).is_none() {
            add(&mut checks, "skill", "fail", format!("{} lacks name/description metadata.", path.display()));
        }
    }
    for artifact in ["target", "dist", ".DS_Store", ".canvas-plans", ".env", ".vercel"] {
        if root.join(artifact).exists() {
            add(&mut checks, "clean package", "warn", format!("Remove generated or private item {artifact} before packaging."));
        }
    }
    let mut text_files = Vec::new();
    collect_text_files(root, &mut text_files)?;
    let leaks = text_files.iter().filter(|path| stdfs::read_to_string(path).is_ok_and(|text| text.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '=' | ',' | '`')).any(render::looks_like_canvas_token))).map(|path| path.display().to_string()).collect::<Vec<_>>();
    if leaks.is_empty() {
        add(&mut checks, "credentials", "pass", "No Canvas access tokens were found in package text.".to_string());
    } else {
        add(&mut checks, "credentials", "fail", format!("Possible Canvas access tokens in: {}. Revoke them in Canvas and remove them.", leaks.join(", ")));
    }
    Ok(Value::Array(checks))
}
fn collect_text_files(root: &Path, output: &mut Vec<PathBuf>) -> Result<(), AppError> {
    for entry in stdfs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            if !matches!(path.file_name().and_then(|name| name.to_str()), Some("target" | ".git" | "node_modules" | "worktrees")) {
                collect_text_files(&path, output)?;
            }
        } else if file_type.is_file() && (matches!(path.extension().and_then(|extension| extension.to_str()), Some("md" | "json" | "yaml" | "yml" | "toml" | "sh" | "ps1" | "py" | "rs" | "txt")) || path.file_name().and_then(|name| name.to_str()).is_some_and(|name| name.starts_with(".env"))) {
            output.push(path);
        }
    }
    Ok(())
}
fn virtual_state(target: &str) -> Option<&'static str> {
    match render::normalize_name(target).as_str() {
        "me" => Some("me"),
        "courses" => Some("courses"),
        "week" | "this week" => Some("week"),
        "upcoming" => Some("upcoming"),
        "missing" => Some("missing"),
        "overdue" => Some("overdue"),
        "grades" => Some("graded"),
        "feedback" => Some("feedback"),
        "calendar" => Some("calendar"),
        "today" => Some("today"),
        "todo" => Some("todo"),
        "activity" | "new" | "recent" => Some("activity"),
        _ => None,
    }
}
fn kind_matches(item: &Value, kinds: &[String]) -> bool {
    let kind = item.get("kind").and_then(Value::as_str).unwrap_or_default();
    kinds.iter().any(|requested| match requested.as_str() {
        "submission" => kind == "assignment",
        "feedback" => kind == "assignment" && (item.get("score").is_some_and(|value| !value.is_null()) || item.get("feedback").is_some_and(|value| !value.is_null() && !value.as_array().is_some_and(Vec::is_empty))),
        "module-item" => kind == "module-item",
        "announcement" => kind == "discussion",
        requested => kind == requested,
    })
}
fn matches_state(item: &Value, state: Option<&str>, from: &Option<String>, to: &Option<String>, timezone: Option<&str>) -> bool {
    let Some(state) = state else {
        return date_matches(item, from, to, timezone);
    };
    let item_state = item.get("state").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    let status = item.get("status").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    let matches = match state {
        "missing" => item_state == "missing" || status == "missing" || item.get("missing").and_then(Value::as_bool) == Some(true),
        "overdue" => item_state == "overdue" || item_state == "missing" || status == "overdue",
        "upcoming" => item_state == state || status == state,
        "available" => item_state == "available" || item_state == "upcoming" || status == "available" || status == "upcoming",
        "submitted" => matches!(status.as_str(), "submitted" | "graded") || matches!(item_state.as_str(), "submitted" | "graded"),
        "graded" => status == "graded" || item_state == "graded" || item.get("score").is_some_and(|value| !value.is_null()),
        "ungraded" => status == "ungraded" || item_state == "ungraded" || (matches!(status.as_str(), "submitted" | "pending") && item.get("score").is_none_or(Value::is_null)),
        "unsubmitted" => status == "unsubmitted" || item_state == "unsubmitted",
        "feedback" => item.get("score").is_some_and(|value| !value.is_null()) || item.get("feedback").is_some_and(|value| !value.is_null() && !value.as_array().is_some_and(Vec::is_empty)),
        "new" | "activity" | "recent" => item.get("kind").and_then(Value::as_str) == Some("activity") || item_state == "new",
        _ => true,
    };
    matches && date_matches(item, from, to, timezone)
}
fn validate_search_filters(kinds: &[String], states: &[String]) -> Result<(), AppError> {
    const KINDS: &[&str] = &["course", "assignment", "submission", "feedback", "module", "module-item", "page", "file", "discussion", "announcement", "activity"];
    const STATES: &[&str] = &["missing", "overdue", "upcoming", "available", "submitted", "graded", "ungraded", "unsubmitted", "feedback", "new", "activity", "recent"];
    if let Some(kind) = kinds.iter().map(|kind| kind.to_ascii_lowercase()).find(|kind| !KINDS.contains(&kind.as_str())) {
        return Err(AppError::InvalidInput(format!("search does not support kind \"{kind}\"")));
    }
    if let Some(state) = states.iter().map(|state| state.to_ascii_lowercase()).find(|state| !STATES.contains(&state.as_str())) {
        return Err(AppError::InvalidInput(format!("search does not support state \"{state}\"")));
    }
    Ok(())
}
fn date_matches(item: &Value, from: &Option<String>, to: &Option<String>, timezone: Option<&str>) -> bool {
    let date = ["due", "start_at", "created_at", "updated_at"].into_iter().find_map(|key| item.get(key).and_then(Value::as_str)).unwrap_or("");
    let item_date = canvas::local_date_in_timezone(date, timezone).map(|date| date.to_string()).unwrap_or_else(|| date.get(..10).unwrap_or(date).to_string());
    if (from.is_some() || to.is_some()) && date.is_empty() {
        return false;
    }
    if let Some(from) = from.as_deref()
        && !date.is_empty()
        && item_date.as_str() < from
    {
        return false;
    }
    if let Some(to) = to.as_deref()
        && !date.is_empty()
        && item_date.as_str() > to
    {
        return false;
    }
    true
}
fn validate_date_range(from: &Option<String>, to: &Option<String>) -> Result<(), AppError> {
    let parse = |value: &str| NaiveDate::parse_from_str(value, "%Y-%m-%d").map_err(|_| AppError::InvalidInput("date filters use YYYY-MM-DD".to_string()));
    let from_date = from.as_deref().map(parse).transpose()?;
    let to_date = to.as_deref().map(parse).transpose()?;
    if from_date.zip(to_date).is_some_and(|(from, to)| from > to) {
        return Err(AppError::InvalidInput("the start date cannot be after the end date".to_string()));
    }
    Ok(())
}
fn same_precondition(before: &Value, current: &Value) -> bool {
    if before.get("state_digest") != current.get("state_digest") {
        return false;
    }
    !matches!(
        (before.get("updated_at"), current.get("updated_at")),
        (Some(left), Some(right)) if left != right
    )
}
struct Postcondition {
    verified: bool,
    scope: String,
}
fn readback_value<'a>(readback: &'a Value, path: &str) -> Option<&'a Value> {
    readback.get(path).or_else(|| path.split('.').try_fold(readback, |current, segment| current.get(segment)))
}
fn verify_postcondition(action: &ActionInput, response: &Value, readback: &Value) -> Postcondition {
    let op = action.op.to_ascii_lowercase();
    if op == "submit" {
        let workflow = readback_value(readback, "submission.workflow_state").or_else(|| readback_value(readback, "workflow_state")).and_then(Value::as_str).unwrap_or("");
        let terminal = matches!(workflow, "submitted" | "pending_review" | "graded");
        let identity = ["submission.id", "submission.attempt", "submission.submitted_at"].iter().any(|key| readback_value(readback, key).is_some_and(|value| !value.is_null()));
        return Postcondition { verified: terminal && identity, scope: "submission workflow plus Canvas submission identity".to_string() };
    }
    if op == "publish" {
        return Postcondition { verified: readback.get("published").and_then(Value::as_bool) == Some(true), scope: "published=true readback".to_string() };
    }
    if op == "update" {
        let fields_match = action.set.iter().all(|(key, expected)| readback.get(key).is_some_and(|actual| update_field_matches(key, actual, expected)));
        return Postcondition { verified: fields_match, scope: "allowlisted update fields read back".to_string() };
    }
    if op == "message" {
        let conversations = readback.as_array().map(Vec::as_slice).unwrap_or_default();
        let verified = !conversations.is_empty() && action.text.as_deref().is_some_and(|expected| conversations.iter().all(|conversation| value_contains_text_field(conversation, expected, &["body"])));
        return Postcondition { verified, scope: "message text visible in every conversation Canvas created".to_string() };
    }
    let receipt = response.get("id").or_else(|| response.get("file_id")).or_else(|| response.get("submission").and_then(|value| value.get("id")));
    let receipt_verified = receipt.filter(|value| !value.is_null()).is_some_and(|value| value_contains_scalar(readback, value));
    let text_verified = action.text.as_deref().is_some_and(|expected| value_contains_text_field(readback, expected, &["message", "body"]));
    Postcondition { verified: receipt_verified || text_verified, scope: "Canvas receipt identity or exact text visible in readback".to_string() }
}
/// Canvas normalizes stored values (numbers as floats, datetimes in UTC, sanitized HTML), so
/// compare meaning rather than raw text; otherwise a successful update reads back as uncertain.
fn update_field_matches(key: &str, actual: &Value, expected: &str) -> bool {
    let expected = expected.trim();
    let actual_text = match actual {
        Value::Null => return expected.is_empty(),
        Value::String(text) => text.trim().to_string(),
        other => other.to_string(),
    };
    if actual_text == expected {
        return true;
    }
    if let (Ok(actual), Ok(expected)) = (actual_text.parse::<f64>(), expected.parse::<f64>()) {
        return (actual - expected).abs() < 1e-9;
    }
    if let (Ok(actual), Ok(expected)) = (DateTime::parse_from_rfc3339(&actual_text), DateTime::parse_from_rfc3339(expected)) {
        return actual == expected;
    }
    key == "description" && render::normalize_name(&render::plain_text(&actual_text)) == render::normalize_name(&render::plain_text(expected))
}
fn value_contains_scalar(value: &Value, expected: &Value) -> bool {
    match value {
        Value::Array(values) => values.iter().any(|value| value_contains_scalar(value, expected)),
        Value::Object(values) => values.values().any(|value| value == expected || value_contains_scalar(value, expected)),
        _ => value == expected,
    }
}
fn value_contains_text_field(value: &Value, expected: &str, fields: &[&str]) -> bool {
    match value {
        Value::Array(values) => values.iter().any(|value| value_contains_text_field(value, expected, fields)),
        Value::Object(values) => values.iter().any(|(key, value)| (fields.contains(&key.as_str()) && value.as_str() == Some(expected)) || value_contains_text_field(value, expected, fields)),
        _ => false,
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WriteState {
    /// The write request was never sent.
    NotAttempted,
    /// Canvas definitively refused the request; nothing changed.
    Rejected,
    /// Canvas may have applied the change.
    Uncertain,
}
struct StepFailure {
    error: AppError,
    write: WriteState,
}
/// Only explicit refusals prove nothing was written; every other failure is treated as uncertain.
fn write_definitely_rejected(error: &AppError) -> bool {
    matches!(error, AppError::Unauthenticated | AppError::TokenRejected | AppError::PermissionDenied(_) | AppError::NotFound(_) | AppError::InvalidInput(_) | AppError::Locked(_) | AppError::Closed(_) | AppError::Unsupported(_)) || matches!(error, AppError::Http { status: 400..=499, .. })
}
fn error_message(error: &AppError) -> String {
    let message = error.to_string();
    message.strip_prefix("Canvas setup problem: ").unwrap_or(&message).to_string()
}
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs()
}
fn fingerprint(schema_version: &str, user_id: &str, profile: &ActiveProfile, actions: &[PlannedAction], created_at: u64, expires_at: u64, nonce: &str) -> Result<String, AppError> {
    let payload = serde_json::to_vec(&json!({"schema_version": schema_version, "user_id": user_id, "profile": profile.name, "base_url": profile.base_url, "actions": actions, "created_at": created_at, "expires_at": expires_at, "nonce": nonce}))?;
    let mut digest = Sha256::new();
    digest.update(payload);
    Ok(format!("{:x}", digest.finalize()))
}
#[derive(Debug, Parser)]
#[command(
    name = "canvas",
    version,
    about = "Search, read, save, and safely act on a student's own Canvas account",
    long_about = "Search, read, save, and safely act on a student's own Canvas account.\n\nRun `canvas auth setup` once to connect, then `canvas mcp` from any MCP host (Claude Code, Claude Desktop, Cursor, VS Code, Codex, ...). Every command accepts --format json and prints a canvas.agent.v2 envelope; errors include error.code and error.retryable."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}
#[derive(Debug, Subcommand)]
enum Command {
    /// Find assignments, pages, files, modules, and activity (typo-tolerant)
    Search(SearchArgs),
    /// Read one or more Canvas items by reference, link, or title
    Read(ReadArgs),
    /// Save Canvas items (files, pages, snapshots) to a local folder
    Save(SaveArgs),
    /// What is due on one day (default today, in the student's Canvas timezone)
    Agenda(AgendaArgs),
    /// Due, missing, overdue, and feedback for a date range (default this week)
    Review(ReviewArgs),
    /// One assignment's full task packet: instructions, rubric, dates, submission state, route
    Context(ContextArgs),
    /// Find course files, pages, and modules; optionally save them
    Resources(ResourcesArgs),
    /// Preview a Canvas change and get a plan token (never writes)
    Plan(PlanArgs),
    /// Apply an approved plan token: recheck, write, and verify
    Commit(CommitArgs),
    /// Read-only GET of a Canvas /api/ path (escape hatch)
    Api(ApiArgs),
    /// Check a plugin package: manifests, skills, no credentials (exits 1 on failure)
    Maintain(MaintainArgs),
    /// Remember a course nickname or class period, e.g. --period '2nd period'
    Remember(RememberArgs),
    /// Connect, inspect, switch, or remove Canvas credentials
    Auth(AuthArgs),
    /// Run the MCP server over stdio (what agent hosts launch)
    Mcp,
}
#[derive(Debug, Args)]
struct SearchArgs {
    query: Option<String>,
    /// Limit to one course: name, code, ID, or remembered nickname/period
    #[arg(long = "within")]
    within: Vec<String>,
    #[arg(long = "kind")]
    kinds: Vec<String>,
    #[arg(long = "state")]
    states: Vec<String>,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
    #[arg(long)]
    limit: Option<u32>,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[derive(Debug, Args)]
struct ReadArgs {
    targets: Vec<String>,
    /// Limit to one course: name, code, ID, or remembered nickname/period
    #[arg(long = "within")]
    within: Vec<String>,
    #[arg(long, value_enum)]
    view: Option<ViewArg>,
    #[arg(long = "select", value_delimiter = ',')]
    select: Vec<String>,
    #[arg(long)]
    depth: Option<u8>,
    #[arg(long)]
    limit: Option<u32>,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[derive(Debug, Args)]
struct SaveArgs {
    targets: Vec<String>,
    #[arg(long)]
    to: Option<String>,
    #[arg(long, value_enum)]
    mode: Option<SaveModeArg>,
    #[arg(long, value_enum)]
    conflict: Option<ConflictArg>,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[derive(Debug, Args)]
struct AgendaArgs {
    #[arg(long)]
    date: Option<String>,
    /// Limit to one course: name, code, ID, or remembered nickname/period
    #[arg(long = "within")]
    within: Vec<String>,
    #[arg(long)]
    include_completed: bool,
    #[arg(long, help = "Include Canvas calendar events and reminders")]
    calendar: bool,
    #[arg(long)]
    limit: Option<u32>,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[derive(Debug, Args)]
struct ReviewArgs {
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    to: Option<String>,
    /// Limit to one course: name, code, ID, or remembered nickname/period
    #[arg(long = "within")]
    within: Vec<String>,
    #[arg(long, help = "Include Canvas calendar events and reminders")]
    calendar: bool,
    #[arg(long)]
    limit: Option<u32>,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[derive(Debug, Args)]
struct ContextArgs {
    target: String,
    /// Limit to one course: name, code, ID, or remembered nickname/period
    #[arg(long = "within")]
    within: Vec<String>,
    #[arg(long)]
    depth: Option<u8>,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[derive(Debug, Args)]
struct ResourcesArgs {
    query: Option<String>,
    /// Limit to one course: name, code, ID, or remembered nickname/period
    #[arg(long = "within")]
    within: Vec<String>,
    #[arg(long)]
    limit: Option<u32>,
    #[arg(long)]
    to: Option<String>,
    #[arg(long, value_enum)]
    conflict: Option<ConflictArg>,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[derive(Debug, Args)]
struct PlanArgs {
    #[arg(long)]
    op: Option<String>,
    #[arg(long)]
    target: Option<String>,
    #[arg(long)]
    text: Option<String>,
    #[arg(long)]
    file: Option<String>,
    #[arg(long)]
    url: Option<String>,
    #[arg(long = "recipient")]
    recipients: Vec<String>,
    #[arg(long = "set", value_parser = parse_set)]
    set: Vec<(String, String)>,
    #[arg(long = "actions-file")]
    actions_file: Option<String>,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[derive(Debug, Args)]
struct CommitArgs {
    plan: String,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[derive(Debug, Args)]
struct ApiArgs {
    path: String,
    #[arg(long = "param", value_parser = parse_set)]
    params: Vec<(String, String)>,
    #[arg(long = "select", value_delimiter = ',')]
    select: Vec<String>,
    #[arg(long)]
    limit: Option<u32>,
    #[arg(long)]
    save_to: Option<String>,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[derive(Debug, Args)]
struct MaintainArgs {
    #[arg(long)]
    root: Option<String>,
    /// text for people, json for a canvas.agent.v2 envelope
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    format: OutputFormat,
}
#[rustfmt::skip]
#[derive(Debug, Args)] struct RememberArgs { course: String, #[arg(long)] alias: Option<String>, #[arg(long)] period: Option<String>, #[arg(long)] source: Option<String>, #[arg(long)] confidence: Option<f32>, #[arg(long, value_enum, default_value_t = OutputFormat::Text)] format: OutputFormat }
#[derive(Debug, Args)]
struct AuthArgs {
    #[command(subcommand)]
    command: AuthCommand,
}
#[derive(Debug, Subcommand)]
enum AuthCommand {
    /// Save a token typed into this terminal (prefer `setup`)
    Login(AuthLoginArgs),
    /// Open a local page to enter the Canvas address and token securely
    Setup(AuthSetupArgs),
    /// Show the active profile and whether its token is available
    Status,
    /// List saved profiles
    List,
    /// Make a saved profile the default
    Use { profile: String },
    /// Remove a profile and its stored token
    Logout { profile: Option<String> },
}
#[derive(Debug, Args)]
struct AuthSetupArgs {
    #[arg(long)]
    profile: Option<String>,
    #[arg(long, help = "Print the local setup link without opening a browser")]
    no_open: bool,
}
#[derive(Debug, Args)]
struct AuthLoginArgs {
    #[arg(long)]
    profile: Option<String>,
    #[arg(long)]
    url: Option<String>,
}
#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    Text,
    Json,
}
#[derive(Debug, Clone, Copy, ValueEnum)]
enum ViewArg {
    Brief,
    Detail,
    Context,
    Full,
}
#[derive(Debug, Clone, Copy, ValueEnum)]
enum SaveModeArg {
    Auto,
    Files,
    Snapshot,
}
#[derive(Debug, Clone, Copy, ValueEnum)]
enum ConflictArg {
    Rename,
    Skip,
    Replace,
}
impl From<ViewArg> for View {
    fn from(value: ViewArg) -> Self {
        match value {
            ViewArg::Brief => Self::Brief,
            ViewArg::Detail => Self::Detail,
            ViewArg::Context => Self::Context,
            ViewArg::Full => Self::Full,
        }
    }
}
impl From<SaveModeArg> for SaveMode {
    fn from(value: SaveModeArg) -> Self {
        match value {
            SaveModeArg::Auto => Self::Auto,
            SaveModeArg::Files => Self::Files,
            SaveModeArg::Snapshot => Self::Snapshot,
        }
    }
}
impl From<ConflictArg> for ConflictMode {
    fn from(value: ConflictArg) -> Self {
        match value {
            ConflictArg::Rename => Self::Rename,
            ConflictArg::Skip => Self::Skip,
            ConflictArg::Replace => Self::Replace,
        }
    }
}
fn parse_set(value: &str) -> Result<(String, String), String> {
    value.split_once('=').filter(|(key, _)| !key.trim().is_empty()).map(|(key, value)| (key.to_string(), value.to_string())).ok_or_else(|| "use name=value".to_string())
}
pub async fn run() -> Result<(), AppError> {
    let cli = Cli::parse();
    if let Command::Auth(args) = cli.command {
        return run_auth(args.command).await;
    }
    if matches!(cli.command, Command::Mcp) {
        return crate::mcp::run(App::load()).await;
    }
    if let Command::Maintain(args) = cli.command {
        let result = App::maintenance(MaintenanceInput { root: args.root }).await?;
        let failed = result.warnings.iter().any(|warning| warning.starts_with("fail:"));
        match args.format {
            OutputFormat::Text => println!("{}", result.text),
            OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&result.envelope())?),
        }
        if failed {
            // Packaging scripts gate on this exit status.
            std::process::exit(1);
        }
        return Ok(());
    }
    let app = App::load();
    let (result, format) = match cli.command {
        Command::Search(args) => (app.search(SearchInput { q: args.query, within: args.within, kinds: args.kinds, states: args.states, from: args.from, to: args.to, limit: args.limit }).await?, args.format),
        Command::Read(args) => (app.read(ReadInput { targets: args.targets, within: args.within, view: args.view.map(Into::into), select: args.select, depth: args.depth, limit: args.limit }).await?, args.format),
        Command::Save(args) => (app.save(SaveInput { targets: args.targets, to: args.to, mode: args.mode.map(Into::into), view: Some(View::Context), depth: None, conflict: args.conflict.map(Into::into) }).await?, args.format),
        Command::Agenda(args) => (app.agenda(AgendaInput { query: None, date: args.date, within: args.within, include_completed: args.include_completed, include_calendar: args.calendar, limit: args.limit }).await?, args.format),
        Command::Review(args) => (app.review(ReviewInput { unfinished_only: false, from: args.from, to: args.to, within: args.within, include_calendar: args.calendar, limit: args.limit }).await?, args.format),
        Command::Context(args) => (app.assignment_context(AssignmentContextInput { target: args.target, within: args.within, depth: args.depth }).await?, args.format),
        Command::Resources(args) => (app.resources(ResourcesInput { query: args.query, within: args.within, limit: args.limit, save_to: args.to, conflict: args.conflict.map(Into::into) }).await?, args.format),
        Command::Plan(args) => {
            if args.actions_file.is_some() && (args.op.is_some() || args.target.is_some() || args.text.is_some() || args.file.is_some() || args.url.is_some() || !args.set.is_empty() || !args.recipients.is_empty()) {
                return Err(AppError::InvalidInput("use --actions-file or one inline action, not both".to_string()));
            }
            let actions = if let Some(path) = args.actions_file {
                let bytes = fs::read(path).await?;
                serde_json::from_slice(&bytes)?
            } else {
                let op = args.op.ok_or_else(|| AppError::InvalidInput("plan needs --op or --actions-file".to_string()))?;
                let target = args.target.ok_or_else(|| AppError::InvalidInput("plan needs --target".to_string()))?;
                vec![ActionInput { op, target, text: args.text, file: args.file, url: args.url, recipients: args.recipients, set: args.set.into_iter().collect() }]
            };
            (app.plan(PlanInput { actions }).await?, args.format)
        }
        Command::Commit(args) => (app.commit(CommitInput { plan: args.plan }).await?, args.format),
        Command::Api(args) => (app.api(ApiInput { path: args.path, params: args.params.into_iter().collect(), select: args.select, limit: args.limit, save_to: args.save_to }).await?, args.format),
        Command::Remember(args) => (app.remember_context(args.course, args.alias, args.period, args.source, args.confidence).await?, args.format),
        Command::Mcp | Command::Maintain(_) | Command::Auth(_) => unreachable!(),
    };
    match format {
        OutputFormat::Text => println!("{}", result.text),
        OutputFormat::Json => println!("{}", serde_json::to_string_pretty(&result.envelope())?),
    }
    Ok(())
}
async fn run_auth(command: AuthCommand) -> Result<(), AppError> {
    match command {
        AuthCommand::Login(args) => {
            let profile = args.profile.unwrap_or_else(|| "default".to_string());
            let raw_url = args.url.unwrap_or_else(|| env::var("CANVAS_BASE_URL").unwrap_or_default());
            let base_url = if raw_url.is_empty() {
                return Err(AppError::Config("canvas auth login needs --url https://your-school.instructure.com".to_string()));
            } else {
                config::normalize_base_url(&raw_url)?
            };
            let token = if let Ok(value) = env::var("CANVAS_ACCESS_TOKEN") { value } else { rpassword::prompt_password("Canvas access token (hidden): ").map_err(AppError::Io)? };
            if token.trim().is_empty() {
                return Err(AppError::Config("Canvas access token cannot be empty.".to_string()));
            }
            let session = CanvasSession::new(&base_url, &token)?;
            let user = session.current_user().await?;
            let active = ActiveProfile { name: profile, base_url, token, user: user.get("name").and_then(Value::as_str).map(ToOwned::to_owned), timezone: user.get("time_zone").or_else(|| user.get("timezone")).and_then(Value::as_str).map(ToOwned::to_owned) };
            config::save_profile(&active)?;
            println!("Signed in to Canvas as {}.", active.user.as_deref().unwrap_or("the current user"));
        }
        AuthCommand::Setup(args) => run_auth_setup(args).await?,
        AuthCommand::Status => {
            let Some(active) = config::active_summary()? else {
                println!("Canvas sign-in is not set up.");
                return Ok(());
            };
            let token = if std::env::var("CANVAS_ACCESS_TOKEN").is_ok_and(|value| !value.trim().is_empty()) { "CANVAS_ACCESS_TOKEN" } else { crate::credentials::source(&active.name) };
            let file = crate::credentials::path().map_or_else(|| "unavailable".to_string(), |path| path.display().to_string());
            println!("Profile: {}\nCanvas: {}\nUser: {}\nToken: {token}\nCredentials file: {file}", active.name, active.base_url, active.user.as_deref().unwrap_or("saved"));
            if token == "missing" {
                println!("No token is saved for this profile. Run canvas auth setup.");
            }
        }
        AuthCommand::List => {
            let profiles = config::profiles()?;
            if profiles.is_empty() {
                println!("No Canvas profiles saved.");
            } else {
                for profile in profiles {
                    println!("{} — {}", profile.name, profile.base_url);
                }
            }
        }
        AuthCommand::Use { profile } => {
            config::set_default(&profile)?;
            println!("Canvas will use profile \"{profile}\".");
        }
        AuthCommand::Logout { profile } => {
            let name = profile.unwrap_or_else(|| "default".to_string());
            config::remove_profile(&name)?;
            println!("Removed Canvas profile \"{name}\".");
        }
    }
    Ok(())
}
async fn run_auth_setup(args: AuthSetupArgs) -> Result<(), AppError> {
    let profile = args.profile.unwrap_or_else(|| "default".to_string());
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let address = listener.local_addr()?;
    let nonce = Uuid::new_v4().to_string();
    let setup_url = format!("http://{address}/?nonce={nonce}");
    println!("Open this local page to connect Canvas: {setup_url}");
    if !args.no_open {
        let _ = crate::browser::open_secret_url(&setup_url);
    }
    println!("The page stays on this computer and closes after the connection is saved.");
    let _ = std::io::stdout().flush();
    loop {
        let accepted = tokio::time::timeout(std::time::Duration::from_secs(900), listener.accept()).await.map_err(|_| AppError::Config("The local setup page expired. Run it again.".to_string()))?;
        let (mut stream, _) = accepted?;
        let request = match tokio::time::timeout(std::time::Duration::from_secs(10), read_setup_request(&mut stream)).await {
            Ok(Ok(request)) => request,
            Ok(Err(error)) => {
                write_setup_response(&mut stream, 400, &setup_page(Some(&error.to_string()), &nonce)).await?;
                continue;
            }
            Err(_) => continue,
        };
        let Some((method, path, body)) = request else {
            write_setup_response(&mut stream, 400, &setup_page(Some("That setup request was incomplete."), &nonce)).await?;
            continue;
        };
        let parsed = match Url::parse(&format!("http://localhost{path}")) {
            Ok(parsed) => parsed,
            Err(_) => {
                write_setup_response(&mut stream, 400, &setup_page(Some("That setup link was not valid."), &nonce)).await?;
                continue;
            }
        };
        if parsed.query_pairs().find(|(key, _)| key == "nonce").map(|(_, value)| value == nonce) != Some(true) {
            write_setup_response(&mut stream, 403, "This setup link is no longer valid.").await?;
            continue;
        }
        if method == "GET" && parsed.path() == "/" {
            write_setup_response(&mut stream, 200, &setup_page(None, &nonce)).await?;
            continue;
        }
        if method != "POST" || parsed.path() != "/save" {
            write_setup_response(&mut stream, 404, "That setup page was not found.").await?;
            continue;
        }
        let form = url::form_urlencoded::parse(&body).into_owned().collect::<std::collections::BTreeMap<_, _>>();
        let raw_url = form.get("url").map(String::as_str).unwrap_or("");
        let token = form.get("token").cloned().unwrap_or_default();
        let base_url = match config::normalize_base_url(raw_url) {
            Ok(base_url) => base_url,
            Err(error) => {
                write_setup_response(&mut stream, 400, &setup_page(Some(&error.to_string()), &nonce)).await?;
                continue;
            }
        };
        if token.trim().is_empty() {
            write_setup_response(&mut stream, 400, &setup_page(Some("Enter an access token."), &nonce)).await?;
            continue;
        }
        let session = match CanvasSession::new(&base_url, &token) {
            Ok(session) => session,
            Err(error) => {
                write_setup_response(&mut stream, 400, &setup_page(Some(&error.to_string()), &nonce)).await?;
                continue;
            }
        };
        let user = match session.current_user().await {
            Ok(user) => user,
            Err(error) => {
                write_setup_response(&mut stream, 400, &setup_page(Some(&error.to_string()), &nonce)).await?;
                continue;
            }
        };
        let active = ActiveProfile { name: profile.clone(), base_url, token, user: user.get("name").and_then(Value::as_str).map(ToOwned::to_owned), timezone: user.get("time_zone").or_else(|| user.get("timezone")).and_then(Value::as_str).map(ToOwned::to_owned) };
        config::save_profile(&active)?;
        write_setup_response(&mut stream, 200, "<html><body><h1>Canvas is connected</h1><p>You can close this page.</p></body></html>").await?;
        println!("Signed in to Canvas as {}.", active.user.as_deref().unwrap_or("the current user"));
        return Ok(());
    }
}
async fn read_setup_request(stream: &mut tokio::net::TcpStream) -> Result<Option<(String, String, Vec<u8>)>, AppError> {
    let mut bytes = Vec::new();
    let mut header_end = None;
    let mut chunk = [0_u8; 4096];
    while bytes.len() <= 64 * 1024 {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
        if let Some(index) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            header_end = Some(index + 4);
            break;
        }
    }
    let Some(header_end) = header_end else {
        return Ok(None);
    };
    let (method, path, content_length) = {
        let headers = String::from_utf8_lossy(&bytes[..header_end]);
        let mut lines = headers.lines();
        let Some(request_line) = lines.next() else {
            return Ok(None);
        };
        let mut parts = request_line.split_whitespace();
        let Some(method) = parts.next() else {
            return Ok(None);
        };
        let Some(path) = parts.next() else {
            return Ok(None);
        };
        let content_length = lines
            .find_map(|line| {
                let (key, value) = line.split_once(':')?;
                (key.eq_ignore_ascii_case("content-length")).then(|| value.trim().parse::<usize>().ok())
            })
            .flatten()
            .unwrap_or(0);
        (method.to_ascii_uppercase(), path.to_string(), content_length)
    };
    if content_length > 32 * 1024 {
        return Err(AppError::InvalidInput("That setup form is too large.".to_string()));
    }
    while bytes.len() < header_end + content_length {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    if bytes.len() < header_end + content_length {
        return Ok(None);
    }
    Ok(Some((method, path, bytes[header_end..header_end + content_length].to_vec())))
}
async fn write_setup_response(stream: &mut tokio::net::TcpStream, status: u16, body: &str) -> Result<(), AppError> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let response = format!("HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(())
}
fn setup_page(error: Option<&str>, nonce: &str) -> String {
    let message = error.map(|error| format!("<p class=error>{}</p>", escape_html(error))).unwrap_or_default();
    format!(
        "<!doctype html><html><head><meta name=viewport content='width=device-width,initial-scale=1'><title>Connect Canvas</title><style>body{{font:16px system-ui;max-width:34rem;margin:4rem auto;padding:0 1rem;color:#202124}}label{{display:block;margin:1rem 0 .35rem;font-weight:600}}input{{box-sizing:border-box;width:100%;padding:.7rem;border:1px solid #bbb;border-radius:.4rem;font:inherit}}button{{margin-top:1.2rem;padding:.7rem 1rem;border:0;border-radius:.4rem;background:#1264a3;color:white;font:inherit;cursor:pointer}}.error{{padding:.7rem;background:#fff1f0;color:#9c1c16;border-radius:.4rem}}</style></head><body><h1>Connect Canvas</h1><p>Enter your school’s Canvas address and access token. This page stays on your computer.</p>{message}<form method=post action='/save?nonce={nonce}'><label for=url>Canvas website</label><input id=url name=url type=url placeholder='https://your-school.instructure.com' required><label for=token>Access token</label><input id=token name=token type=password autocomplete=off required><button type=submit>Save connection</button></form></body></html>",
        nonce = escape_html(nonce)
    )
}
fn escape_html(value: &str) -> String {
    value.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{MockResponse, TempDir, mock_canvas};
    /// Discussion `course:1/discussion:5` whose state digest changes with every reply.
    /// `fail_second_post` returns that status for the second POST (and records nothing).
    async fn discussion_commit_fixture(fail_second_post: Option<u16>) -> (App, String, tokio::task::JoinHandle<()>, TempDir) {
        let entries = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let posts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (base, task) = mock_canvas(move |method, path, body| -> MockResponse {
            let mut entries = entries.lock().unwrap();
            match (method, path.split('?').next().unwrap_or("")) {
                ("GET", "/api/v1/users/self/profile") => MockResponse::json(200, r#"{"id":"7","name":"Student"}"#),
                ("GET", "/api/v1/courses") => MockResponse::json(200, r#"[{"id":"1","name":"Biology"}]"#),
                ("GET", "/api/v1/courses/1/discussion_topics/5") => MockResponse::json(200, json!({"id":"5","title":"Week 1","discussion_subentry_count":entries.len(),"updated_at":format!("2026-10-01T00:00:0{}Z", entries.len())}).to_string()),
                ("GET", "/api/v1/courses/1/discussion_topics/5/entries") => MockResponse::json(200, Value::Array(entries.iter().enumerate().map(|(index, message)| json!({"id": format!("e{index}"), "message": message})).collect()).to_string()),
                ("POST", "/api/v1/courses/1/discussion_topics/5/entries") => {
                    let attempt = posts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    if attempt == 1
                        && let Some(status) = fail_second_post
                    {
                        return MockResponse::json(status, r#"{"errors":[{"message":"no"}]}"#);
                    }
                    let message = url::form_urlencoded::parse(body.as_bytes()).find(|(key, _)| key == "message").map(|(_, value)| value.into_owned()).unwrap_or_default();
                    entries.push(message.clone());
                    MockResponse::json(200, json!({"id": format!("e{}", entries.len() - 1), "message": message}).to_string())
                }
                _ => MockResponse::json(404, r#"{"errors":[{"message":"unexpected"}]}"#),
            }
        })
        .await;
        let dir = TempDir::new();
        let profile = ActiveProfile { name: "test".into(), base_url: base, token: "token".into(), user: None, timezone: Some("UTC".into()) };
        let app = App::from_profile(profile, dir.path().to_path_buf()).unwrap();
        let actions = ["first reply", "second reply"].map(|text| ActionInput { op: "reply".into(), target: "course:1/discussion:5".into(), text: Some(text.into()), file: None, url: None, recipients: Vec::new(), set: BTreeMap::new() });
        let prepared = app.plan(PlanInput { actions: actions.to_vec() }).await.expect("prepare");
        let token = prepared.next_action.and_then(|action| action.arguments).and_then(|arguments| arguments["plan"].as_str().map(ToOwned::to_owned)).expect("prepare names the commit token");
        (app, token, task, dir)
    }
    #[tokio::test]
    async fn two_writes_to_one_target_commit_without_self_invalidating() {
        let (app, token, task, _dir) = discussion_commit_fixture(None).await;
        let result = app.commit(CommitInput { plan: token.clone() }).await.expect("both replies commit");
        task.abort();
        assert_eq!(result.data.as_array().map(Vec::len), Some(2));
        assert!(result.warnings.is_empty());
        assert!(matches!(app.commit(CommitInput { plan: token }).await, Err(AppError::PlanConsumed { uncertain: false })), "a committed plan is consumed, not 'expired'");
    }
    #[tokio::test]
    async fn rejected_second_write_reports_the_first_as_applied_and_consumes_the_plan() {
        let (app, token, task, _dir) = discussion_commit_fixture(Some(403)).await;
        let error = app.commit(CommitInput { plan: token.clone() }).await.expect_err("second reply is refused");
        task.abort();
        let AppError::CommitIncomplete { uncertain, report, .. } = &error else { panic!("expected a structured outcome, got {error}") };
        assert!(!uncertain);
        assert_eq!(report["completed"].as_array().map(Vec::len), Some(1));
        assert_eq!(report["failed"]["write"], "rejected");
        assert!(matches!(app.commit(CommitInput { plan: token }).await, Err(AppError::PlanConsumed { uncertain: false })));
    }
    #[tokio::test]
    async fn uncertain_second_write_keeps_the_plan_uncertain() {
        let (app, token, task, _dir) = discussion_commit_fixture(Some(502)).await;
        let error = app.commit(CommitInput { plan: token.clone() }).await.expect_err("second reply is uncertain");
        task.abort();
        let AppError::CommitIncomplete { uncertain, report, .. } = &error else { panic!("expected a structured outcome, got {error}") };
        assert!(uncertain);
        assert_eq!(report["completed"].as_array().map(Vec::len), Some(1));
        assert_eq!(report["failed"]["write"], "uncertain");
        assert!(matches!(app.commit(CommitInput { plan: token }).await, Err(AppError::PlanConsumed { uncertain: true })), "an uncertain plan must never look re-preparable");
    }
    #[test]
    fn course_scope_accepts_ids_partial_names_and_names_ambiguous_candidates() {
        let courses = [json!({"id":"11","name":"AP Biology - Period 2","course_code":"BIO-AP"}), json!({"id":"12","name":"English 10","course_code":"ENG10"}), json!({"id":"13","name":"English Literature","course_code":"ENGLIT"}), json!({"id":"14","name":"Martial Arts","course_code":"PE"})];
        let aliases = vec![("12".to_string(), vec!["2nd period".to_string()])];
        assert_eq!(match_course_scope("11", &courses, &[]).unwrap(), Some("11".into()));
        assert_eq!(match_course_scope("course:12", &courses, &[]).unwrap(), Some("12".into()));
        assert_eq!(match_course_scope("Biology", &courses, &[]).unwrap(), Some("11".into()));
        assert_eq!(match_course_scope("eng10", &courses, &[]).unwrap(), Some("12".into()));
        assert_eq!(match_course_scope("2nd  Period", &courses, &aliases).unwrap(), Some("12".into()));
        let ambiguous = match_course_scope("English", &courses, &[]).unwrap_err().to_string();
        assert!(ambiguous.contains("course:12") && ambiguous.contains("course:13") && !ambiguous.contains("course:11"), "{ambiguous}");
        let missing = match_course_scope("Art", &courses, &[]).unwrap_err().to_string();
        assert!(matches!(match_course_scope("Art", &courses, &[]), Err(AppError::NotFound(_))) && missing.contains("Martial Arts"), "whole words only: {missing}");
        assert_eq!(match_course_scope("course:99", &courses, &[]).unwrap(), Some("99".into()), "explicit references to inactive courses still pass through");
    }
    #[test]
    fn module_item_kind_filter_is_exact() {
        assert!(kind_matches(&json!({"kind":"module-item"}), &["module-item".to_string()]));
        assert!(!kind_matches(&json!({"kind":"module"}), &["module-item".to_string()]));
    }
    #[test]
    fn hosted_profiles_never_use_shared_local_context() {
        let profile = ActiveProfile { name: "hosted".into(), base_url: "https://school.test".into(), token: "secret".into(), user: None, timezone: None };
        assert!(!durable_context_enabled(&profile));
    }
    #[test]
    fn plan_schema_v2_rejects_legacy_records_and_binds_user_fingerprint() {
        let legacy = json!({"token":"p_12345678901234567890","profile":"default","base_url":"https://school.test","created_at":1,"expires_at":2,"nonce":"n","actions":[],"fingerprint":"x","committed":false});
        assert!(serde_json::from_value::<PlanRecord>(legacy).is_err());
        let profile = ActiveProfile { name: "default".into(), base_url: "https://school.test".into(), token: "t".into(), user: None, timezone: None };
        let first = fingerprint("canvas.plan.v2", "10", &profile, &[], 1, 2, "n").unwrap();
        let second = fingerprint("canvas.plan.v2", "11", &profile, &[], 1, 2, "n").unwrap();
        assert_ne!(first, second);
    }
    #[test]
    fn submit_postcondition_accepts_nested_canvas_submission_readback() {
        let action = ActionInput { op: "submit".into(), target: "assignment:2".into(), text: Some("response".into()), file: None, url: None, recipients: Vec::new(), set: BTreeMap::new() };
        let postcondition = verify_postcondition(&action, &json!({"id":"receipt"}), &json!({"submission":{"id":"50","attempt":1,"workflow_state":"submitted"}}));
        assert!(postcondition.verified);
    }
    #[test]
    fn one_date_bound_means_a_week_and_planner_entries_dedupe_by_id() {
        let (from, to) = review_dates_in_timezone(Some("2026-10-05"), None, Some("UTC")).unwrap();
        assert_eq!((from.to_string(), to.to_string()), ("2026-10-05".to_string(), "2026-10-11".to_string()));
        let (from, to) = review_dates_in_timezone(None, Some("2026-10-11"), Some("UTC")).unwrap();
        assert_eq!((from.to_string(), to.to_string()), ("2026-10-05".to_string(), "2026-10-11".to_string()));
        let assignments = [json!({"id":"34","title":"Lab report","course":"Biology","status":"submitted"})];
        assert!(same_work_item(&json!({"plannable_id":34,"status":"assignment","title":"Lab Report (renamed)","course":"Bio"}), &assignments), "matching id is the same work even when titles differ");
        assert!(!same_work_item(&json!({"plannable_id":34,"status":"calendar_event","title":"Field trip","course":"Biology"}), &assignments), "an event that happens to share the id is different work");
        assert!(!same_work_item(&json!({"plannable_id":99,"title":"Field trip","course":"Biology"}), &assignments));
    }
    #[test]
    fn unfinished_excludes_submitted_graded_pending_and_excused_work() {
        for status in ["submitted", "graded", "pending_review", "complete"] {
            assert!(is_finished_work(&json!({"status": status})), "{status} is finished");
        }
        assert!(is_finished_work(&json!({"status": "unsubmitted", "excused": true})), "excused is finished");
        assert!(!is_finished_work(&json!({"status": "unsubmitted", "missing": true})), "missing work is still unfinished");
        assert!(!is_finished_work(&json!({"status": "unknown"})), "unknown evidence is not treated as finished");
    }
    #[test]
    fn profile_hides_ended_courses_and_shows_codes_and_teachers() {
        let old = json!({"id":"1","name":"Old","end_at":"2020-01-01T00:00:00Z"});
        let current = json!({"id":"2","name":"Biology","course_code":"BIO-101","teachers":[{"display_name":"Ms. Rivera"}]});
        assert!(course_has_ended(&old) && !course_has_ended(&current));
        assert!(course_has_ended(&json!({"id":"3","workflow_state":"completed"})));
        let crowded = json!({"id":"9","teachers":(0..200).map(|n| json!({"display_name": format!("T{n}")})).collect::<Vec<_>>()});
        let crowded = course_summary(&crowded);
        assert_eq!((crowded["teachers"].as_array().map(Vec::len), crowded["teachers_total"].as_u64()), (Some(5), Some(200)));
        let summary = course_summary(&current);
        assert_eq!((summary["code"].as_str(), summary["teachers"][0].as_str()), (Some("BIO-101"), Some("Ms. Rivera")));
    }
    #[test]
    fn semantic_changes_carry_titles_and_resolvable_references() {
        let courses = [json!({"id":"1","name":"Biology"})];
        let items = [json!({"kind":"assignment","id":"34","title":"Lab report","course_id":"1","reference":"course:1/assignment:34"})];
        let live = describe_live_items(&courses, &items);
        let grade = describe_change("grade", "assignment:34:grade", "modified", &live);
        assert_eq!((grade["title"].as_str(), grade["course"].as_str(), grade["reference"].as_str()), (Some("Grade: Lab report"), Some("Biology"), Some("course:1/assignment:34")));
        assert!(render::match_score("lab", &grade) > 0, "queries can now match changes by title");
        let removed = describe_change("page", "old", "removed", &live);
        assert_eq!(removed["reference"], "page:old");
        assert!(truncation_warning("matches", 45, 20).is_some_and(|warning| warning.contains("20 of 45")));
        assert!(truncation_warning("matches", 20, 20).is_none());
    }
    #[test]
    fn update_verification_tolerates_canvas_normalization() {
        assert!(update_field_matches("points_possible", &json!(10.0), "10"));
        assert!(update_field_matches("due_at", &json!("2026-10-10T04:59:00Z"), "2026-10-09T23:59:00-05:00"));
        assert!(update_field_matches("description", &json!("<p>Read chapter 3</p>"), "Read chapter 3"));
        assert!(update_field_matches("lock_at", &Value::Null, ""));
        assert!(!update_field_matches("points_possible", &json!(12.0), "10"));
        assert!(!update_field_matches("name", &json!("<b>Lab</b>"), "Lab"), "only description is compared as rendered text");
    }
    #[test]
    fn write_receipt_without_matching_readback_is_uncertain() {
        let action = ActionInput { op: "reply".into(), target: "discussion:2".into(), text: Some("exact reply".into()), file: None, url: None, recipients: Vec::new(), set: BTreeMap::new() };
        assert!(!verify_postcondition(&action, &json!({"id":"77"}), &json!([{"id":"76","message":"older"}]),).verified);
        assert!(verify_postcondition(&action, &json!({"id":"77"}), &json!([{"id":"77","message":"exact reply"}]),).verified);
    }
}
