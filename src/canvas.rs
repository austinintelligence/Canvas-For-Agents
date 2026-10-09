use crate::app::AppError;
use crate::model::{ActionInput, EntityRef, PlannedAction, View};
use crate::render;
use chrono::{DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDate, Utc};
use futures_util::stream::{self, StreamExt};
use reqwest::header::{ACCEPT, AUTHORIZATION, LOCATION, USER_AGENT};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncWriteExt;
use tokio::sync::{Mutex, RwLock};
use url::Url;
use uuid::Uuid;
const MAX_DOWNLOAD_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_TRANSFER_REDIRECTS: usize = 5;
const USER_AGENT_VALUE: &str = "canvas-lms-agent/0.5";
const MAX_RESPONSE_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_ERROR_BODY_BYTES: usize = 64 * 1024;
const MAX_SESSION_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_ASSIGNMENT_CACHE_ENTRIES: usize = 256;
const MAX_ASSIGNMENT_GATES: usize = 256;
pub const RETRIEVAL_BUDGET: usize = 5_000;

/// One paged read: the items gathered and whether a limit, not the end of the list, stopped it.
#[derive(Debug, Default)]
pub struct Collected {
    pub items: Vec<Value>,
    pub capped: bool,
}
#[derive(Clone)]
struct CacheEntry {
    fetched: Instant,
    limit: usize,
    values: Arc<[Value]>,
}
type CourseCache = Arc<RwLock<Option<CacheEntry>>>;
type AssignmentCache = Arc<RwLock<BTreeMap<String, CacheEntry>>>;
type AssignmentGates = Arc<RwLock<BTreeMap<String, Arc<Mutex<()>>>>>;
#[derive(Clone)]
pub struct CanvasSession {
    http: Client,
    base_url: String,
    host: String,
    scheme: String,
    port: Option<u16>,
    allow_private_origin: bool,
    pinned_origin_addresses: Option<Arc<[SocketAddr]>>,
    token: String,
    course_cache: CourseCache,
    course_gate: Arc<Mutex<()>>,
    assignment_cache: AssignmentCache,
    assignment_gates: AssignmentGates,
    planner_cache: CourseCache,
    planner_gate: Arc<Mutex<()>>,
}
struct Page {
    value: Value,
    next: Option<String>,
}
pub struct SourceSearch {
    pub items: Vec<Value>,
    pub warnings: Vec<String>,
}
impl CanvasSession {
    pub fn new(base_url: &str, token: &str) -> Result<Self, AppError> {
        let mut parsed = Url::parse(base_url)?;
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(AppError::Config("Canvas web addresses cannot include a username or password.".to_string()));
        }
        if parsed.scheme() != "https" && !(parsed.scheme() == "http" && matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "::1"))) {
            return Err(AppError::Config("Canvas needs a secure web address.".to_string()));
        }
        let host = parsed.host_str().ok_or_else(|| AppError::Config("Canvas web address has no school name.".to_string()))?.to_ascii_lowercase();
        let scheme = parsed.scheme().to_ascii_lowercase();
        let port = parsed.port_or_known_default();
        parsed.set_query(None);
        parsed.set_fragment(None);
        let base_url = parsed.to_string().trim_end_matches('/').to_string();
        let origin = parsed.clone();
        let http = Client::builder().timeout(Duration::from_secs(45)).connect_timeout(Duration::from_secs(10)).redirect(same_origin_redirect_policy(origin)).build()?;
        Ok(Self {
            http,
            base_url,
            host,
            scheme,
            port,
            allow_private_origin: true,
            pinned_origin_addresses: None,
            token: token.to_string(),
            course_cache: Arc::new(RwLock::new(None)),
            course_gate: Arc::new(Mutex::new(())),
            assignment_cache: Arc::new(RwLock::new(BTreeMap::new())),
            assignment_gates: Arc::new(RwLock::new(BTreeMap::new())),
            planner_cache: Arc::new(RwLock::new(None)),
            planner_gate: Arc::new(Mutex::new(())),
        })
    }
    pub(crate) async fn new_public_hosted(base_url: &str, token: &str) -> Result<Self, AppError> {
        let mut session = Self::new(base_url, token)?;
        let origin = Url::parse(&session.base_url)?;
        let addresses = validate_transfer_url(&origin, false, false).await?;
        session.allow_private_origin = false;
        session.pinned_origin_addresses = Some(Arc::from(addresses.clone().into_boxed_slice()));
        session.http = Client::builder().timeout(Duration::from_secs(45)).connect_timeout(Duration::from_secs(10)).no_proxy().resolve_to_addrs(&session.host, &addresses).redirect(same_origin_redirect_policy(origin)).build()?;
        Ok(session)
    }
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
    pub async fn session_url(&self, return_to: Option<&str>) -> Result<String, AppError> {
        let return_to = return_to.map(|value| self.validate_return_to(value)).transpose().map_err(|_| session_handoff_error())?;
        let endpoint = self.build_url("/login/session_token").map_err(|_| session_handoff_error())?;
        let mut request = self.http.get(endpoint).header(ACCEPT, "application/json+canvas-string-ids").header(USER_AGENT, USER_AGENT_VALUE).header(AUTHORIZATION, format!("Bearer {}", self.token));
        if let Some(return_to) = return_to.as_deref() {
            request = request.query(&[("return_to", return_to)]);
        }
        let response = request.send().await.map_err(|_| session_handoff_error())?;
        let status = response.status();
        if !status.is_success() {
            return Err(session_status_error(status));
        }
        let value = parse_body_with_limit(response, MAX_SESSION_RESPONSE_BYTES).await.map_err(|_| session_handoff_error())?;
        let session_url = value.get("session_url").and_then(Value::as_str).ok_or_else(session_handoff_error)?;
        self.validate_session_url(session_url).map_err(|_| session_handoff_error())
    }
    fn validate_return_to(&self, return_to: &str) -> Result<String, AppError> {
        let value = return_to.trim();
        if value.is_empty() || value.starts_with("//") {
            return Err(AppError::InvalidInput("Canvas browser handoff needs a same-school path.".to_string()));
        }
        let parsed = Url::parse(value).ok();
        let absolute = parsed.as_ref().is_some_and(|candidate| !candidate.scheme().is_empty());
        if absolute && !parsed.as_ref().is_some_and(|candidate| matches!(candidate.scheme(), "http" | "https")) {
            return Err(AppError::InvalidInput("Canvas browser handoff needs a same-school path.".to_string()));
        }
        let candidate = if absolute {
            parsed.ok_or_else(|| AppError::InvalidInput("Canvas browser handoff needs a same-school path.".to_string()))?
        } else {
            let path = if value.starts_with('/') { value.to_string() } else { format!("/{value}") };
            Url::parse(&format!("{}{}", self.base_url, path)).map_err(|_| AppError::InvalidInput("Canvas browser handoff needs a same-school path.".to_string()))?
        };
        if !self.is_same_origin(&candidate) || !is_safe_canvas_web_url(&candidate) || !candidate.username().is_empty() || candidate.password().is_some() || candidate.fragment().is_some() || has_credential_query(&candidate) || candidate.path_segments().is_some_and(|mut segments| segments.any(|segment| segment == "..")) {
            return Err(AppError::InvalidInput("Canvas browser handoff needs a same-school path.".to_string()));
        }
        Ok(candidate.to_string())
    }
    fn validate_session_url(&self, session_url: &str) -> Result<String, AppError> {
        let candidate = Url::parse(session_url).map_err(|_| session_handoff_error())?;
        if !self.is_same_origin(&candidate) || !is_safe_canvas_web_url(&candidate) || !candidate.username().is_empty() || candidate.password().is_some() || candidate.fragment().is_some() {
            return Err(session_handoff_error());
        }
        Ok(candidate.to_string())
    }
    fn is_same_origin(&self, url: &Url) -> bool {
        url.scheme().eq_ignore_ascii_case(&self.scheme) && url.host_str().map(|host| host.eq_ignore_ascii_case(&self.host)).unwrap_or(false) && url.port_or_known_default() == self.port
    }
    pub async fn current_user(&self) -> Result<Value, AppError> {
        self.get_json("/api/v1/users/self/profile", &[]).await
    }
    pub async fn active_courses(&self, limit: usize) -> Result<Arc<[Value]>, AppError> {
        if let Some(entry) = self.course_cache.read().await.as_ref()
            && entry.fetched.elapsed() < COURSE_CACHE_TTL
            && entry.limit >= limit
        {
            return Ok(Arc::clone(&entry.values));
        }
        let _gate = self.course_gate.lock().await;
        if let Some(entry) = self.course_cache.read().await.as_ref()
            && entry.fetched.elapsed() < COURSE_CACHE_TTL
            && entry.limit >= limit
        {
            return Ok(Arc::clone(&entry.values));
        }
        let values = self.collect("/api/v1/courses", &[pair("enrollment_state", "active"), pair("include[]", "teachers"), pair("per_page", "100")], limit).await?;
        let values: Arc<[Value]> = Arc::from(values.into_boxed_slice());
        *self.course_cache.write().await = Some(CacheEntry { fetched: Instant::now(), limit, values: Arc::clone(&values) });
        Ok(values)
    }
    pub async fn course_assignments(&self, course_id: &str, limit: usize) -> Result<Arc<[Value]>, AppError> {
        if let Some(entry) = self.assignment_cache.read().await.get(course_id)
            && entry.fetched.elapsed() < Duration::from_secs(15)
            && entry.limit >= limit
        {
            return Ok(Arc::clone(&entry.values));
        }
        let gate = {
            if let Some(gate) = self.assignment_gates.read().await.get(course_id) {
                gate.clone()
            } else {
                let mut gates = self.assignment_gates.write().await;
                let gate = gates.entry(course_id.to_string()).or_insert_with(|| Arc::new(Mutex::new(()))).clone();
                while gates.len() > MAX_ASSIGNMENT_GATES {
                    let candidate = gates.iter().find(|(_, value)| Arc::strong_count(value) == 1).map(|(key, _)| key.clone());
                    let Some(candidate) = candidate else { break };
                    gates.remove(&candidate);
                }
                gate
            }
        };
        let _gate = gate.lock().await;
        if let Some(entry) = self.assignment_cache.read().await.get(course_id)
            && entry.fetched.elapsed() < Duration::from_secs(15)
            && entry.limit >= limit
        {
            return Ok(Arc::clone(&entry.values));
        }
        let values = self.collect(&format!("/api/v1/courses/{course_id}/assignments"), &[pair("include[]", "submission"), pair("per_page", "100")], limit).await?;
        let values: Arc<[Value]> = Arc::from(values.into_boxed_slice());
        let mut cache = self.assignment_cache.write().await;
        cache.insert(course_id.to_string(), CacheEntry { fetched: Instant::now(), limit, values: Arc::clone(&values) });
        while cache.len() > MAX_ASSIGNMENT_CACHE_ENTRIES {
            let candidate = cache.iter().min_by_key(|(_, entry)| entry.fetched).map(|(key, _)| key.clone());
            let Some(candidate) = candidate else { break };
            cache.remove(&candidate);
        }
        Ok(values)
    }
    pub async fn assignment_sources(&self, course_scope: Option<&str>, limit: usize) -> Result<SourceSearch, AppError> {
        self.assignment_sources_for_courses(&self.active_courses(100).await?, course_scope, limit).await
    }
    pub async fn assignment_sources_for_courses(&self, courses: &[Value], course_scope: Option<&str>, _limit: usize) -> Result<SourceSearch, AppError> {
        let fetch_limit = RETRIEVAL_BUDGET;
        let jobs = courses
            .iter()
            .cloned()
            .filter_map(|course| {
                let course_id = course.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
                if course_scope.is_some_and(|scope| scope != course_id.as_str()) {
                    return None;
                }
                let course_title = course.get("name").and_then(Value::as_str).unwrap_or("Course").to_string();
                let session = self.clone();
                Some(async move {
                    let assignments = session.course_assignments(&course_id, fetch_limit).await;
                    let mut warnings = Vec::new();
                    let assignments = match assignments {
                        Ok(values) => values,
                        Err(error) if is_optional_source_error(&error) => {
                            warnings.push(format!("{}: assignments could not be read ({})", course_title, error));
                            return Ok((Vec::new(), warnings, Some(error)));
                        }
                        Err(error) => return Err(error),
                    };
                    if assignments.len() >= fetch_limit {
                        warnings.push(format!("assignments in {course_title}: retrieval capped at {fetch_limit}; narrow the course or date scope"));
                    }
                    let compacted = assignments.iter().map(|assignment| compact_assignment(assignment, &course_id, &course_title)).collect::<Vec<_>>();
                    if compacted.iter().any(|item| item.get("submission_evidence").and_then(Value::as_str) == Some("unavailable")) {
                        warnings.push(format!("assignments in {course_title}: submission data unavailable; workflow is unknown"));
                    }
                    Ok::<(Vec<Value>, Vec<String>, Option<AppError>), AppError>((compacted, warnings, None))
                })
            })
            .collect::<Vec<_>>();
        let job_count = jobs.len();
        let batches = stream::iter(jobs).buffer_unordered(4).collect::<Vec<_>>().await;
        let mut items = Vec::new();
        let mut warnings = Vec::new();
        let mut failures = Vec::new();
        for batch in batches {
            let (mut values, batch_warnings, failure) = batch?;
            items.append(&mut values);
            warnings.extend(batch_warnings);
            failures.extend(failure);
        }
        // One unreadable course is a partial answer; every course failing is not "nothing due".
        if job_count > 0 && failures.len() == job_count {
            return Err(failures.swap_remove(0));
        }
        items.sort_by(|left, right| left.get("due").and_then(Value::as_str).unwrap_or("").cmp(right.get("due").and_then(Value::as_str).unwrap_or("")).then_with(|| left.get("title").and_then(Value::as_str).unwrap_or("").cmp(right.get("title").and_then(Value::as_str).unwrap_or(""))));
        warnings.sort();
        Ok(SourceSearch { items, warnings })
    }
    pub async fn planner_collection(&self, course_scope: Option<&str>, limit: usize) -> Result<Vec<Value>, AppError> {
        let values = if let Some(entry) = self.planner_cache.read().await.as_ref()
            && entry.fetched.elapsed() < Duration::from_secs(15)
            && entry.limit >= limit
        {
            Arc::clone(&entry.values)
        } else {
            let _gate = self.planner_gate.lock().await;
            if let Some(entry) = self.planner_cache.read().await.as_ref()
                && entry.fetched.elapsed() < Duration::from_secs(15)
                && entry.limit >= limit
            {
                Arc::clone(&entry.values)
            } else {
                let fetch_limit = RETRIEVAL_BUDGET;
                let values = self.collect("/api/v1/planner/items", &[pair("per_page", "100")], fetch_limit).await?;
                let values: Arc<[Value]> = Arc::from(values.into_boxed_slice());
                *self.planner_cache.write().await = Some(CacheEntry { fetched: Instant::now(), limit: fetch_limit, values: Arc::clone(&values) });
                values
            }
        };
        Ok(values
            .iter()
            .filter(|value| {
                let course_id = value.get("course_id").or_else(|| value.get("context_id")).or_else(|| value.get("plannable").and_then(|item| item.get("course_id"))).and_then(Value::as_str);
                course_scope.is_none_or(|scope| course_id == Some(scope))
            })
            .map(compact_planner_item)
            .collect())
    }
    pub async fn planner_collection_window(&self, course_scope: Option<&str>, from: Option<NaiveDate>, to: Option<NaiveDate>, limit: usize) -> Result<Collected, AppError> {
        let mut params = vec![pair("per_page", "100")];
        if let Some(from) = from {
            params.push(pair("start_date", &from.to_string()));
        }
        if let Some(to) = to {
            params.push(pair("end_date", &to.to_string()));
        }
        if let Some(scope) = course_scope {
            params.push(pair("context_codes[]", &format!("course_{scope}")));
        }
        let found = self.collect_until("/api/v1/planner/items", &params, limit, |_| false).await?;
        Ok(Collected { items: found.items.iter().map(compact_planner_item).collect(), capped: found.capped })
    }
    /// Newest activity first, stopping at `since` (a UTC date; a one-day margin covers timezone offsets).
    pub async fn activity_since(&self, since: NaiveDate, limit: usize) -> Result<Collected, AppError> {
        let floor = since - ChronoDuration::days(1);
        let is_past_window = move |item: &Value| item.get("created_at").or_else(|| item.get("updated_at")).and_then(Value::as_str).and_then(|value| value.get(..10)).and_then(|day| NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()).is_some_and(|day| day < floor);
        self.collect_until("/api/v1/users/self/activity_stream", &[pair("per_page", "100")], limit, is_past_window).await
    }
    pub async fn activity_collection(&self, limit: usize) -> Result<Collected, AppError> {
        self.collect_until("/api/v1/users/self/activity_stream", &[pair("per_page", "100")], limit, |_| false).await
    }
    pub async fn todo_collection(&self, limit: usize) -> Result<Collected, AppError> {
        self.collect_until("/api/v1/users/self/todo", &[pair("per_page", "100")], limit, |_| false).await
    }
    pub async fn assignment_placement(&self, target: &EntityRef) -> Result<Vec<Value>, AppError> {
        let Some(course_id) = target.course_id.as_deref() else {
            return Ok(Vec::new());
        };
        let modules = self.course_modules(course_id, 100).await?;
        let mut placement = Vec::new();
        for module in modules {
            let module_id = module.get("id").cloned().unwrap_or(Value::Null);
            let module_name = module.get("name").cloned().unwrap_or(Value::Null);
            for item in module.get("items").and_then(Value::as_array).into_iter().flatten() {
                let content_id = item.get("content_id").or_else(|| item.get("contentId"));
                let matches = content_id.and_then(Value::as_str).is_some_and(|id| id == target.id) || content_id.and_then(Value::as_i64).is_some_and(|id| id.to_string() == target.id);
                if matches {
                    placement.push(json!({
                        "module_id": module_id,
                        "module": module_name,
                        "item_id": item.get("id"),
                        "title": item.get("title"),
                        "position": item.get("position"),
                        "completion_requirement": item.get("completion_requirement")
                    }));
                }
            }
        }
        Ok(placement)
    }
    pub async fn clear_caches(&self) {
        *self.course_cache.write().await = None;
        self.assignment_cache.write().await.clear();
        self.assignment_gates.write().await.clear();
        *self.planner_cache.write().await = None;
    }
    async fn course_modules(&self, course_id: &str, limit: usize) -> Result<Vec<Value>, AppError> {
        self.collect(&format!("/api/v1/courses/{course_id}/modules"), &[pair("include[]", "items"), pair("per_page", "100")], limit).await
    }
    async fn course_pages(&self, course_id: &str, limit: usize) -> Result<Vec<Value>, AppError> {
        self.collect(&format!("/api/v1/courses/{course_id}/pages"), &[pair("per_page", "100")], limit).await
    }
    async fn course_files(&self, course_id: &str, limit: usize) -> Result<Vec<Value>, AppError> {
        self.collect(&format!("/api/v1/courses/{course_id}/files"), &[pair("per_page", "100")], limit).await
    }
    async fn course_discussions(&self, course_id: &str, limit: usize) -> Result<Vec<Value>, AppError> {
        self.collect(&format!("/api/v1/courses/{course_id}/discussion_topics"), &[pair("per_page", "100")], limit).await
    }
    pub async fn search_sources(&self, courses: &[Value], course_scope: Option<&str>, kinds: &[String], _limit: usize) -> Result<SourceSearch, AppError> {
        let fetch_limit = RETRIEVAL_BUDGET;
        let include_courses = kinds.is_empty() || kinds.iter().any(|kind| kind == "course");
        let include_assignments = kinds.is_empty() || kinds.iter().any(|kind| kind == "assignment" || kind == "submission" || kind == "feedback");
        let include_modules = kinds.iter().any(|kind| kind == "module" || kind == "module-item");
        let include_pages = kinds.is_empty() || kinds.iter().any(|kind| kind == "page");
        let include_files = kinds.is_empty() || kinds.iter().any(|kind| kind == "file");
        let include_discussions = kinds.is_empty() || kinds.iter().any(|kind| kind == "discussion" || kind == "announcement");
        let mut result = Vec::new();
        if include_courses {
            result.extend(courses.iter().filter_map(|course| {
                Some(json!({
                    "kind": "course",
                    "reference": format!("course:{}", course.get("id")?.as_str()?),
                    "id": course.get("id"),
                    "title": course.get("name").or_else(|| course.get("course_code")),
                    "summary": course.get("course_code"),
                    "state": course.get("workflow_state"),
                }))
            }));
        }
        let scoped_courses = courses
            .iter()
            .filter(|course| course_scope.is_none_or(|scope| course.get("id").and_then(Value::as_str) == Some(scope)))
            .filter_map(|course| {
                let id = course.get("id").and_then(Value::as_str)?.to_string();
                let title = course.get("name").and_then(Value::as_str).unwrap_or("Course").to_string();
                Some((id, title))
            })
            .collect::<Vec<_>>();
        let session = self.clone();
        let jobs = scoped_courses
            .into_iter()
            .map(|(course_id, course_title)| {
                let session = session.clone();
                async move {
                    let mut local = Vec::new();
                    let assignments = async {
                        if include_assignments {
                            session.course_assignments(&course_id, fetch_limit).await
                        } else {
                            Ok(Arc::from(Vec::<Value>::new().into_boxed_slice()))
                        }
                    };
                    let modules = async {
                        if include_modules {
                            session.course_modules(&course_id, fetch_limit).await
                        } else {
                            Ok(Vec::new())
                        }
                    };
                    let pages = async {
                        if include_pages {
                            session.course_pages(&course_id, fetch_limit).await
                        } else {
                            Ok(Vec::new())
                        }
                    };
                    let files = async {
                        if include_files {
                            session.course_files(&course_id, fetch_limit).await
                        } else {
                            Ok(Vec::new())
                        }
                    };
                    let discussions = async {
                        if include_discussions {
                            session.course_discussions(&course_id, fetch_limit).await
                        } else {
                            Ok(Vec::new())
                        }
                    };
                    let (assignments, modules, pages, files, discussions) =
                        tokio::join!(assignments, modules, pages, files, discussions);
                    let mut warnings = Vec::new();
                    let assignments = match assignments {
                        Ok(values) => values,
                        Err(error) if is_optional_source_error(&error) => {
                            warnings.push(format!(
                                "{}: assignments could not be read ({})",
                                course_title, error
                            ));
                            Arc::from(Vec::<Value>::new().into_boxed_slice())
                        }
                        Err(error) => return Err(error),
                    };
                    let modules = optional_source(modules, &course_title, "modules", &mut warnings)?;
                    let pages = optional_source(pages, &course_title, "pages", &mut warnings)?;
                    let files = optional_source(files, &course_title, "files", &mut warnings)?;
                    let discussions = optional_source(
                        discussions,
                        &course_title,
                        "discussions",
                        &mut warnings,
                    )?;
                    for (label, count) in [("assignments", assignments.len()), ("modules", modules.len()), ("pages", pages.len()), ("files", files.len()), ("discussions", discussions.len())] {
                        if count >= fetch_limit { warnings.push(format!("{label} in {course_title}: retrieval capped at {fetch_limit}")); }
                    }
                    for assignment in assignments.iter() {
                        let item = compact_assignment(assignment, &course_id, &course_title);
                        if item.get("submission_evidence").and_then(Value::as_str) == Some("unavailable") {
                            warnings.push(format!("assignments in {course_title}: submission data unavailable; workflow is unknown"));
                        }
                        local.push(item);
                    }
                    for module in modules {
                        local.push(json!({"kind":"module","reference":format!("course:{course_id}/module:{}", module.get("id").and_then(Value::as_str).unwrap_or("")),"id":module.get("id"),"course":course_title,"title":module.get("name"),"summary":module.get("items_count"),"state":module.get("state")}));
                        if let Some(items) = module.get("items").and_then(Value::as_array) {
                            for item in items {
                                let Some(id) = item.get("id").and_then(Value::as_str) else {
                                    continue;
                                };
                                local.push(json!({
                                    "kind": "module-item",
                                    "reference": format!("course:{course_id}/module:{}/item:{id}", module.get("id").and_then(Value::as_str).unwrap_or("")),
                                    "id": id,
                                    "module_id": module.get("id"),
                                    "course": course_title,
                                    "title": item.get("title").or_else(|| item.get("page_url")),
                                    "summary": item.get("type"),
                                    "state": item.get("completion_requirement")
                                }));
                            }
                        }
                    }
                    for page in pages {
                        local.push(json!({"kind":"page","reference":format!("course:{course_id}/page:{}", page.get("url").and_then(Value::as_str).unwrap_or_else(|| page.get("page_id").and_then(Value::as_str).unwrap_or(""))),"id":page.get("page_id").or_else(|| page.get("url")),"course":course_title,"title":page.get("title"),"summary":page.get("body").and_then(Value::as_str).map(|body| render::compact_text(body, 240))}));
                    }
                    for file in files {
                        local.push(json!({"kind":"file","reference":format!("course:{course_id}/file:{}", file.get("id").and_then(Value::as_str).unwrap_or("")),"id":file.get("id"),"course":course_title,"title":file.get("display_name").or_else(|| file.get("filename")),"summary":file.get("content-type"),"state":file.get("locked" ).map(|value| if value.as_bool()==Some(true) {"locked"} else {"available"})}));
                    }
                    for discussion in discussions {
                        local.push(json!({"kind":"discussion","reference":format!("course:{course_id}/discussion:{}", discussion.get("id").and_then(Value::as_str).unwrap_or("")),"id":discussion.get("id"),"course":course_title,"title":discussion.get("title"),"summary":discussion.get("message").and_then(Value::as_str).map(|message| render::compact_text(message, 240)),"state":discussion.get("published").and_then(Value::as_bool).map(|published| if published {"published"} else {"unpublished"})}));
                    }
                    Ok::<(Vec<Value>, Vec<String>), AppError>((local, warnings))
                }
            });
        let batches = stream::iter(jobs).buffer_unordered(4).collect::<Vec<_>>().await;
        let mut warnings = Vec::new();
        for batch in batches {
            let (items, batch_warnings) = batch?;
            result.extend(items);
            warnings.extend(batch_warnings);
        }
        warnings.sort();
        Ok(SourceSearch { items: result, warnings })
    }
    pub async fn virtual_collection(&self, state: &str, course_scope: Option<&str>, limit: usize, timezone: Option<&str>) -> Result<SourceSearch, AppError> {
        if state == "courses" {
            let items = self
                .active_courses(limit)
                .await?
                .iter()
                .filter_map(|course| {
                    let id = course.get("id").and_then(Value::as_str)?;
                    Some(json!({
                        "kind": "course",
                        "reference": format!("course:{id}"),
                        "id": id,
                        "title": course.get("name").or_else(|| course.get("course_code")),
                        "summary": course.get("course_code"),
                        "state": course.get("workflow_state")
                    }))
                })
                .collect();
            return Ok(SourceSearch { items, warnings: Vec::new() });
        }
        if state == "me" {
            let user = self.current_user().await?;
            return Ok(SourceSearch {
                items: vec![json!({
                    "kind": "person",
                    "reference": "person:me",
                    "title": user.get("name").or_else(|| user.get("short_name")),
                    "id": user.get("id"),
                    "email": user.get("primary_email").or_else(|| user.get("email")),
                    "timezone": user.get("time_zone").or_else(|| user.get("timezone"))
                })],
                warnings: Vec::new(),
            });
        }
        if state == "todo" {
            let found = self.todo_collection(limit.max(50)).await?;
            let warnings = found.capped.then(|| format!("todo: truncated at {} items; narrow the request or raise limit", limit.max(50))).into_iter().collect();
            let values = found.items;
            let items = values
                .into_iter()
                .filter(|value| {
                    let course_id = value.get("course_id").or_else(|| value.get("context_id"));
                    course_scope.is_none_or(|scope| id_matches(course_id, scope))
                })
                .take(limit)
                .map(|value| {
                    json!({
                        "kind": value.get("type").and_then(Value::as_str).unwrap_or("todo"),
                        "reference": value.get("url").or_else(|| value.get("id")).cloned().unwrap_or(Value::Null),
                        "title": value.get("assignment_name").or_else(|| value.get("title")).or_else(|| value.get("name")).cloned().unwrap_or(Value::String("Canvas to-do".to_string())),
                        "due": value.get("due_at").or_else(|| value.get("due")),
                        "course_id": value.get("course_id").or_else(|| value.get("context_id")),
                        "data": value
                    })
                })
                .collect();
            return Ok(SourceSearch { items, warnings });
        }
        if matches!(state, "calendar" | "today") {
            let values = self.planner_collection(course_scope, if state == "calendar" { limit } else { limit.saturating_mul(4).clamp(1, 200) }).await?;
            let today = profile_today(timezone);
            let mut result = Vec::new();
            for value in values {
                let due = value.get("due").and_then(Value::as_str);
                if state == "today" && due.and_then(|value| local_date_in_timezone(value, timezone)).is_none_or(|value| value != today) {
                    continue;
                }
                result.push(value);
                if result.len() >= limit {
                    break;
                }
            }
            return Ok(SourceSearch { items: result, warnings: Vec::new() });
        }
        if state == "activity" || state == "new" {
            let activity = self.activity_collection(limit.max(50)).await?;
            let todo = self.todo_collection(limit.max(50)).await?;
            let mut warnings = Vec::new();
            if activity.capped {
                warnings.push(format!("activity: truncated at {} items; narrow the window or raise limit", limit.max(50)));
            }
            if todo.capped {
                warnings.push(format!("todo: truncated at {} items; narrow the request or raise limit", limit.max(50)));
            }
            let (activity, todo) = (activity.items, todo.items);
            let mut result = activity
                .into_iter()
                .map(|value| {
                    json!({
                        "kind": "activity", "reference": value.get("url").or_else(|| value.get("id")).cloned().unwrap_or(Value::Null),
                        "title": value.get("title").or_else(|| value.get("message")).cloned().unwrap_or(Value::String("Canvas activity".to_string())),
                        "course_id": value.get("course_id").or_else(|| value.get("context_id")), "created_at": value.get("created_at").or_else(|| value.get("updated_at")), "data": value
                    })
                })
                .collect::<Vec<_>>();
            result.extend(todo.into_iter().map(|value| {
                json!({
                    "kind": "todo", "reference": value.get("url").or_else(|| value.get("id")).cloned().unwrap_or(Value::Null),
                    "title": value.get("assignment_name").or_else(|| value.get("title")).or_else(|| value.get("name")).cloned().unwrap_or(Value::String("Canvas to-do".to_string())),
                    "course_id": value.get("course_id").or_else(|| value.get("context_id")), "due": value.get("due_at").or_else(|| value.get("due")), "data": value
                })
            }));
            // Each source is capped on its own above, so a full activity stream cannot crowd out to-dos.
            result.retain(|value| course_scope.is_none_or(|scope| id_matches(value.get("course_id"), scope)));
            return Ok(SourceSearch { items: result, warnings });
        }
        let state = state.to_string();
        let courses = self.active_courses(100).await?;
        let source = self.assignment_sources_for_courses(&courses, course_scope, limit.max(100)).await?;
        let mut result = source.items;
        result.retain(|item| {
            let status = item.get("status").and_then(Value::as_str).unwrap_or_default();
            if state == "graded" && status != "graded" && item.get("score").is_none_or(Value::is_null) {
                return false;
            }
            if state == "feedback" && item.get("score").is_none_or(Value::is_null) && item.get("feedback").is_none_or(|value| value.is_null() || value.as_array().is_some_and(Vec::is_empty)) {
                return false;
            }
            if matches!(state.as_str(), "week" | "upcoming" | "overdue") {
                let due = item.get("due").and_then(Value::as_str).unwrap_or("");
                if due.is_empty() {
                    return false;
                }
                let due_date = local_date_in_timezone(due, timezone);
                let today = profile_today(timezone);
                let is_overdue = due_date.is_some_and(|date| date < today) && matches!(status, "unsubmitted" | "pending");
                let is_upcoming = due_date.is_some_and(|date| date >= today) && matches!(status, "unsubmitted" | "pending");
                let week_start = today - ChronoDuration::days(i64::from(today.weekday().num_days_from_monday()));
                let is_this_week = due_date.is_some_and(|date| date >= week_start && date <= week_start + ChronoDuration::days(6));
                if (state == "overdue" && !is_overdue) || (state == "upcoming" && !is_upcoming) || (state == "week" && !is_this_week) {
                    return false;
                }
            }
            if state == "missing" && item.get("missing").and_then(Value::as_bool) != Some(true) {
                return false;
            }
            true
        });
        for item in &mut result {
            item["state"] = Value::String(state.clone());
        }
        result.sort_by(|left, right| left.get("due").and_then(Value::as_str).unwrap_or("").cmp(right.get("due").and_then(Value::as_str).unwrap_or("")).then_with(|| left.get("title").and_then(Value::as_str).unwrap_or("").cmp(right.get("title").and_then(Value::as_str).unwrap_or(""))));
        result.truncate(limit);
        Ok(SourceSearch { items: result, warnings: source.warnings })
    }
    pub async fn read_entity(&self, target: &EntityRef, view: &View, select: &[String], depth: u8) -> Result<Value, AppError> {
        let mut params = vec![pair("include[]", "submission")];
        if target.kind == "assignment" && matches!(view, View::Context | View::Full) {
            params.push(pair("include[]", "rubric"));
            params.push(pair("include[]", "can_submit"));
        }
        let mut value = self.get_json(&target.endpoint, &params).await?;
        if target.kind == "course" && matches!(view, View::Context | View::Full) && depth > 0 {
            let modules = self.course_modules(&target.id, 100).await?;
            value["modules"] = Value::Array(modules);
        }
        if !select.is_empty() {
            return Ok(render::normalize_value(render::select_value(value, select)));
        }
        let normalized = render::normalize_value(value);
        let fields = match view {
            View::Brief => vec!["id", "name", "title", "course_id", "due_at", "workflow_state", "published", "submission.id", "submission.attempt", "submission.submitted_at", "submission.workflow_state", "points_possible"],
            View::Detail => vec!["id", "name", "title", "course_id", "description", "due_at", "unlock_at", "lock_at", "points_possible", "published", "submission_types", "html_url"],
            View::Context => vec!["id", "name", "title", "course_id", "description", "due_at", "unlock_at", "lock_at", "close_at", "points_possible", "published", "submission_types", "external_tool_tag_attributes", "is_quiz_assignment", "quiz_id", "allowed_extensions", "allowed_attempts", "can_submit", "submission", "rubric", "attachments", "all_dates", "modules", "html_url"],
            View::Full => return Ok(normalized),
        };
        let fields = fields.into_iter().map(str::to_string).collect::<Vec<_>>();
        let mut projected = render::select_value(normalized, &fields);
        let mut truncated = false;
        if let Some(description) = projected.get_mut("description")
            && let Some(text) = description.as_str()
        {
            // Task packets need whole instructions; lists only need a preview.
            let max = match view {
                View::Detail => 1_200,
                View::Context => 16_000,
                _ => 4_000,
            };
            truncated = text.chars().count() > max;
            *description = Value::String(render::compact_text(text, max));
        }
        if truncated && let Some(object) = projected.as_object_mut() {
            object.insert("description_truncated".to_string(), Value::Bool(true));
        }
        Ok(projected)
    }
    pub async fn file_detail(&self, target: &EntityRef) -> Result<Value, AppError> {
        self.get_json(&target.endpoint, &[]).await
    }
    pub async fn preflight(&self, target: &EntityRef, action: &ActionInput) -> Result<Value, AppError> {
        let op = action.op.to_ascii_lowercase();
        let allowed = ["submit", "comment", "post", "reply", "message", "upload", "update", "delete", "publish"];
        if !allowed.contains(&op.as_str()) {
            return Err(AppError::Unsupported(format!("{op} is not modeled")));
        }
        if action.set.keys().any(|key| key.trim().is_empty()) {
            return Err(AppError::InvalidInput("change fields need names".to_string()));
        }
        let payloads = [action.file.is_some(), action.text.is_some(), action.url.is_some()].into_iter().filter(|present| *present).count();
        if action.recipients.iter().any(|recipient| recipient.trim().is_empty()) {
            return Err(AppError::InvalidInput("message recipients cannot be empty".to_string()));
        }
        match op.as_str() {
            "delete" => return Err(AppError::Unsupported("delete is intentionally disabled; Canvas content is preserved".to_string())),
            "update" => {
                if target.kind != "assignment" {
                    return Err(AppError::Unsupported("update is allowlisted for assignments only".to_string()));
                }
                const FIELDS: &[&str] = &["name", "description", "due_at", "lock_at", "unlock_at", "points_possible"];
                if action.set.keys().any(|key| !FIELDS.contains(&key.as_str())) {
                    return Err(AppError::Unsupported("that update field is not allowlisted".to_string()));
                }
                if action.text.is_some() {
                    return Err(AppError::Unsupported("assignment updates use only allowlisted --set fields; use description=... for instructions".to_string()));
                }
            }
            "publish" if !matches!(target.kind.as_str(), "assignment" | "module" | "page" | "discussion") => {
                return Err(AppError::Unsupported("publish target is not allowlisted".to_string()));
            }
            "publish" if !action.set.is_empty() || action.text.is_some() => {
                return Err(AppError::Unsupported("publish only permits the implicit published=true change".to_string()));
            }
            "message" if target.kind != "person" && target.kind != "course" => {
                return Err(AppError::Unsupported("message target is not allowlisted".to_string()));
            }
            _ => {}
        }
        match op.as_str() {
            "submit" => {
                if target.kind != "assignment" {
                    return Err(AppError::InvalidInput("submit targets an assignment".to_string()));
                }
                if payloads != 1 {
                    return Err(AppError::InvalidInput("submit needs exactly one file, text, or URL".to_string()));
                }
                if let Some(url) = action.url.as_deref() {
                    let parsed = Url::parse(url).map_err(|_| AppError::InvalidInput("online submissions need a valid web link".to_string()))?;
                    if !matches!(parsed.scheme(), "http" | "https") {
                        return Err(AppError::InvalidInput("online submissions need an http or https link".to_string()));
                    }
                }
            }
            "upload" if target.kind != "assignment" || action.file.is_none() || payloads != 1 => {
                return Err(AppError::InvalidInput("upload targets an assignment and needs a file".to_string()));
            }
            "upload" => {}
            "comment" | "post" | "reply" => {
                if target.kind != "discussion" {
                    return Err(AppError::InvalidInput("discussion replies target a discussion".to_string()));
                }
                if action.text.as_deref().is_none_or(|text| text.trim().is_empty()) {
                    return Err(AppError::InvalidInput(format!("{op} needs text")));
                }
            }
            "message" if action.recipients.is_empty() || action.text.as_deref().is_none_or(|text| text.trim().is_empty()) => {
                return Err(AppError::InvalidInput("message needs text and at least one recipient".to_string()));
            }
            "message" => {}
            "update" if action.set.is_empty() => {
                return Err(AppError::InvalidInput("update needs at least one allowlisted field".to_string()));
            }
            "update" => {}
            _ => {}
        }
        let params = if matches!(op.as_str(), "submit" | "upload") { vec![pair("include[]", "submission"), pair("include[]", "can_submit")] } else { Vec::new() };
        let current = self.get_json(&target.endpoint, &params).await?;
        if current.get("locked_for_user").and_then(Value::as_bool) == Some(true) {
            return Err(AppError::Locked(target.title.clone()));
        }
        if current.get("lock_at").and_then(Value::as_str).and_then(parse_canvas_time).is_some_and(|lock| lock < Utc::now()) {
            return Err(AppError::Closed(target.title.clone()));
        }
        if matches!(op.as_str(), "submit" | "upload") {
            readiness_gate(&current, target, action)?;
        }
        Ok(json!({
            "updated_at": current.get("updated_at"),
            "state": current.get("workflow_state").or_else(|| current.get("state")),
            "status": current.get("submission").and_then(|submission| submission.get("workflow_state")).or_else(|| current.get("status")),
            "target": target.key(),
            "state_digest": value_digest(&current),
        }))
    }
    pub async fn commit_action(&self, action: &PlannedAction) -> Result<Value, AppError> {
        let op = action.input.op.to_ascii_lowercase();
        validate_commit_shape(&op, &action.target, &action.input)?;
        match op.as_str() {
            "submit" => {
                let mut form = Vec::new();
                let mut file_id = None;
                if let Some(path) = &action.input.file {
                    file_id = Some(self.upload_submission_file(&action.target, Path::new(path)).await?);
                    form.push(("submission[submission_type]".to_string(), "online_upload".to_string()));
                    form.push(("submission[file_ids][]".to_string(), file_id.clone().unwrap_or_default()));
                } else if let Some(text) = &action.input.text {
                    form.push(("submission[submission_type]".to_string(), "online_text_entry".to_string()));
                    form.push(("submission[body]".to_string(), text.clone()));
                } else if let Some(url) = &action.input.url {
                    form.push(("submission[submission_type]".to_string(), "online_url".to_string()));
                    form.push(("submission[url]".to_string(), url.clone()));
                }
                let value = self.send_form(Method::POST, &format!("{}/submissions", action.target.endpoint), &form, false).await?;
                Ok(json!({"submission": value, "file_id": file_id}))
            }
            "comment" | "post" | "reply" => {
                let text = action.input.text.clone().ok_or_else(|| AppError::InvalidInput(format!("{op} needs text")))?;
                let endpoint = format!("{}/entries", action.target.endpoint);
                let form = vec![("message".to_string(), text)];
                self.send_form(Method::POST, &endpoint, &form, false).await
            }
            "message" => {
                let text = action.input.text.clone().ok_or_else(|| AppError::InvalidInput("message needs text".to_string()))?;
                let mut form = vec![("body".to_string(), text)];
                for recipient in &action.input.recipients {
                    form.push(("recipients[]".to_string(), recipient.clone()));
                }
                self.send_form(Method::POST, "/api/v1/conversations", &form, false).await
            }
            "publish" | "update" => {
                let mut form = Vec::new();
                for (key, value) in &action.input.set {
                    form.push(semantic_field(action.target.kind.as_str(), key, value));
                }
                if op == "publish" {
                    form.push(("published".to_string(), "true".to_string()));
                }
                self.send_form(Method::PUT, &action.target.endpoint, &form, false).await
            }
            "delete" => Err(AppError::Unsupported("delete is disabled".to_string())),
            "upload" => {
                let path = action.input.file.as_ref().ok_or_else(|| AppError::InvalidInput("upload needs a file".to_string()))?;
                let id = self.upload_submission_file(&action.target, Path::new(path)).await?;
                Ok(json!({"file_id": id}))
            }
            _ => Err(AppError::Unsupported(op)),
        }
    }
    pub async fn read_after_write(&self, action: &PlannedAction, response: &Value) -> Result<Value, AppError> {
        match action.input.op.to_ascii_lowercase().as_str() {
            "comment" | "post" | "reply" => self.collect(&format!("{}/entries", action.target.endpoint), &[pair("per_page", "100")], 100).await.map(Value::Array),
            "message" => {
                // Canvas answers with an array: one conversation per recipient unless it is a group conversation.
                let receipts = match response {
                    Value::Array(items) => items.iter().collect::<Vec<_>>(),
                    other => vec![other],
                };
                let ids = receipts.iter().filter_map(|receipt| json_id(receipt.get("id"))).collect::<Vec<_>>();
                if ids.is_empty() {
                    return Err(AppError::StateUncertain("Canvas returned no conversation identity for readback".to_string()));
                }
                let mut readbacks = Vec::with_capacity(ids.len());
                for id in ids.iter().take(50) {
                    readbacks.push(self.get_json(&format!("/api/v1/conversations/{id}"), &[]).await?);
                }
                Ok(Value::Array(readbacks))
            }
            "upload" => {
                let id = json_id(response.get("file_id")).ok_or_else(|| AppError::StateUncertain("Canvas returned no file identity for readback".to_string()))?;
                self.get_json(&format!("/api/v1/files/{id}"), &[]).await
            }
            _ => self.read_entity(&action.target, &View::Full, &[], 0).await,
        }
    }
    async fn upload_submission_file(&self, target: &EntityRef, path: &Path) -> Result<String, AppError> {
        if tokio::fs::symlink_metadata(path).await?.file_type().is_symlink() {
            return Err(AppError::InvalidInput("the local upload file cannot be a symbolic link".to_string()));
        }
        let metadata = tokio::fs::metadata(path).await?;
        if !metadata.is_file() {
            return Err(AppError::InvalidInput("the local upload file must be a regular file".to_string()));
        }
        let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("upload.bin");
        let form = vec![("name".to_string(), name.to_string()), ("size".to_string(), metadata.len().to_string()), ("on_duplicate".to_string(), "rename".to_string())];
        let init = self.send_form(Method::POST, &format!("{}/submissions/self/files", target.endpoint), &form, false).await?;
        let upload_url = init.get("upload_url").and_then(Value::as_str).ok_or_else(|| AppError::Http { status: 200, message: "Canvas did not return an upload destination.".to_string() })?;
        let upload_url_parsed = Url::parse(upload_url)?;
        let params = init.get("upload_params").and_then(Value::as_object).ok_or_else(|| AppError::Http { status: 200, message: "Canvas did not return upload fields.".to_string() })?;
        let mut upload = reqwest::multipart::Form::new();
        for (key, value) in params {
            if let Some(value) = value.as_str() {
                upload = upload.text(key.clone(), value.to_string());
            }
        }
        let mime = mime_guess::from_path(path).first_or_octet_stream();
        let part = reqwest::multipart::Part::file(path).await?.mime_str(mime.as_ref()).map_err(|error| AppError::InvalidInput(error.to_string()))?.file_name(name.to_string());
        upload = upload.part("file", part);
        let response = self.transfer_client_for(&upload_url_parsed).await?.post(upload_url_parsed.clone()).multipart(upload).send().await?;
        let status = response.status();
        if status.is_redirection() || status == StatusCode::CREATED {
            let location = response.headers().get(LOCATION).and_then(|value| value.to_str().ok()).ok_or_else(|| AppError::StateUncertain("Canvas accepted the file transfer but returned no confirmation address.".to_string()))?;
            let confirmation = upload_url_parsed.join(location)?;
            if !self.is_same_origin(&confirmation) || !is_safe_canvas_web_url(&confirmation) || !confirmation.username().is_empty() || confirmation.password().is_some() || confirmation.fragment().is_some() || !confirmation.path().starts_with("/api/") {
                return Err(AppError::StateUncertain("Canvas returned an unsafe file confirmation address.".to_string()));
            }
            let response = self.http.get(confirmation).header(ACCEPT, "application/json+canvas-string-ids").header(USER_AGENT, USER_AGENT_VALUE).header(AUTHORIZATION, format!("Bearer {}", self.token)).send().await?;
            if !response.status().is_success() {
                return Err(AppError::StateUncertain("Canvas received the file bytes but did not confirm the file object.".to_string()));
            }
            return upload_file_id(parse_body(response, true).await?);
        }
        if !status.is_success() {
            return Err(AppError::Http { status: status.as_u16(), message: "Canvas rejected the file transfer.".to_string() });
        }
        upload_file_id(parse_body(response, true).await?)
    }
    pub async fn download(&self, url: &str, destination: &Path) -> Result<u64, AppError> {
        let mut current = Url::parse(url)?;
        let mut response = None;
        for hop in 0..=MAX_TRANSFER_REDIRECTS {
            let transfer = self.transfer_client_for(&current).await?;
            let same_origin = self.is_same_origin(&current);
            let mut request = transfer.get(current.clone()).header(USER_AGENT, USER_AGENT_VALUE);
            if same_origin {
                request = request.header(AUTHORIZATION, format!("Bearer {}", self.token));
            }
            let candidate = request.send().await?;
            if candidate.status().is_redirection() {
                if hop == MAX_TRANSFER_REDIRECTS {
                    return Err(AppError::Http { status: 502, message: "Canvas returned too many file redirects.".to_string() });
                }
                let location = candidate.headers().get(LOCATION).and_then(|value| value.to_str().ok()).ok_or_else(|| AppError::Http { status: 502, message: "Canvas returned a file redirect without a destination.".to_string() })?;
                current = current.join(location)?;
                continue;
            }
            response = Some(candidate);
            break;
        }
        let mut response = response.ok_or_else(|| AppError::Http { status: 502, message: "Canvas did not provide a final file response.".to_string() })?;
        if !response.status().is_success() {
            return Err(AppError::Http { status: response.status().as_u16(), message: "Canvas could not provide that file.".to_string() });
        }
        if response.content_length().is_some_and(|length| length > MAX_DOWNLOAD_BYTES) {
            return Err(AppError::InvalidInput("Canvas file exceeds the 2 GiB download safety limit; open it in Canvas instead".to_string()));
        }
        let temp = destination.with_file_name(format!(".{}.canvas-partial-{}", destination.file_name().and_then(|name| name.to_str()).unwrap_or("download"), Uuid::new_v4()));
        let mut file = tokio::fs::File::create(&temp).await?;
        let mut bytes = 0_u64;
        let stream_result: Result<(), AppError> = async {
            while let Some(chunk) = response.chunk().await.map_err(AppError::from)? {
                if bytes.saturating_add(chunk.len() as u64) > MAX_DOWNLOAD_BYTES {
                    return Err(AppError::InvalidInput("Canvas file exceeds the 2 GiB download safety limit; open it in Canvas instead".to_string()));
                }
                file.write_all(&chunk).await.map_err(AppError::Io)?;
                bytes += chunk.len() as u64;
            }
            file.flush().await.map_err(AppError::Io)
        }
        .await;
        if let Err(error) = stream_result {
            drop(file);
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(error);
        }
        drop(file);
        if let Err(error) = crate::atomic::replace(&temp, destination) {
            let _ = tokio::fs::remove_file(&temp).await;
            return Err(AppError::Io(error));
        }
        Ok(bytes)
    }
    async fn transfer_client_for(&self, url: &Url) -> Result<Client, AppError> {
        let allow_local = self.scheme == "http" && is_loopback_host(&self.host) && url.host_str().is_some_and(is_loopback_host);
        let same_origin = self.is_same_origin(url);
        let addresses = if same_origin {
            if let Some(pinned) = &self.pinned_origin_addresses {
                validate_transfer_url_shape(url, allow_local)?;
                pinned.to_vec()
            } else {
                validate_transfer_url(url, allow_local, self.allow_private_origin).await?
            }
        } else {
            validate_transfer_url(url, allow_local, false).await?
        };
        let host = url.host_str().ok_or_else(|| AppError::InvalidInput("Canvas returned an unsafe transfer address".to_string()))?;
        // Large files on slow links need progress-based timeouts, not a fixed wall clock.
        let builder = Client::builder().connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(60)).resolve_to_addrs(host, &addresses).redirect(reqwest::redirect::Policy::none());
        let builder = if self.pinned_origin_addresses.is_some() { builder.no_proxy() } else { builder };
        builder.build().map_err(AppError::from)
    }
    pub async fn read_api(&self, path: &str, params: &BTreeMap<String, String>, limit: usize) -> Result<Value, AppError> {
        // Check the normalized URL, not the raw string: `/api/v1/../../login` would otherwise escape.
        if !Url::parse(&self.build_url(path)?)?.path().starts_with("/api/") {
            return Err(AppError::InvalidInput("raw reads are limited to Canvas /api/ paths".to_string()));
        }
        let pairs = params.iter().map(|(key, value)| (key.clone(), value.clone())).collect::<Vec<_>>();
        self.collect(path, &pairs, limit).await.map(Value::Array)
    }
    async fn collect(&self, path: &str, params: &[(String, String)], limit: usize) -> Result<Vec<Value>, AppError> {
        self.collect_until(path, params, limit, |_| false).await.map(|collected| collected.items)
    }
    /// Page through a list endpoint until `limit` items, the end of the list, or the first item for
    /// which `is_past_window` is true. `capped` is set only when the limit stopped paging early, which
    /// means the caller's answer is incomplete. Stopping at the window edge is complete for that window.
    async fn collect_until(&self, path: &str, params: &[(String, String)], limit: usize, is_past_window: impl Fn(&Value) -> bool) -> Result<Collected, AppError> {
        let mut next = Some(self.build_url(path)?);
        let mut query = Some(params.to_vec());
        let mut values = Vec::new();
        let mut seen = HashSet::new();
        let mut pages = 0_u32;
        while let Some(url) = next {
            if !seen.insert(url.clone()) {
                return Err(AppError::Http { status: 502, message: "Canvas returned a repeated page link.".to_string() });
            }
            pages += 1;
            if pages > 100 {
                return Err(AppError::Http { status: 502, message: "Canvas returned too many pages.".to_string() });
            }
            let page = self.send_url(Method::GET, &url, query.as_deref().unwrap_or(&[]), None, true).await?;
            match page.value {
                Value::Array(items) => {
                    for item in items {
                        if is_past_window(&item) {
                            return Ok(Collected { items: values, capped: false });
                        }
                        values.push(item);
                        if values.len() >= limit {
                            return Ok(Collected { items: values, capped: true });
                        }
                    }
                }
                value => {
                    values.push(value);
                    return Ok(Collected { items: values, capped: false });
                }
            }
            if page.next.as_ref().is_some_and(|candidate| seen.contains(candidate)) {
                return Err(AppError::Http { status: 502, message: "Canvas returned a repeated page link.".to_string() });
            }
            next = page.next;
            query = None;
        }
        Ok(Collected { items: values, capped: false })
    }
    async fn get_json(&self, path: &str, params: &[(String, String)]) -> Result<Value, AppError> {
        let page = self.send_url(Method::GET, &self.build_url(path)?, params, None, true).await?;
        Ok(page.value)
    }
    async fn send_form(&self, method: Method, path: &str, form: &[(String, String)], read_only: bool) -> Result<Value, AppError> {
        self.send_url(method, &self.build_url(path)?, &[], Some(form), read_only).await.map(|page| page.value)
    }
    async fn send_url(&self, method: Method, url: &str, query: &[(String, String)], form: Option<&[(String, String)]>, read_only: bool) -> Result<Page, AppError> {
        let mut attempt = 0_u32;
        loop {
            let mut request = self.http.request(method.clone(), url).header(ACCEPT, "application/json+canvas-string-ids").header(USER_AGENT, USER_AGENT_VALUE).header(AUTHORIZATION, format!("Bearer {}", self.token));
            if !query.is_empty() {
                request = request.query(query);
            }
            if let Some(form) = form {
                request = request.form(form);
            }
            let response = match request.send().await {
                Ok(response) => response,
                // Idempotent reads survive transient connection failures; writes are never resent.
                Err(error) if read_only && attempt < MAX_READ_RETRIES && (error.is_connect() || error.is_timeout()) => {
                    tokio::time::sleep(retry_delay(attempt, None)).await;
                    attempt += 1;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            let status = response.status();
            let headers = response.headers().clone();
            let retry_after = headers.get("retry-after").and_then(|value| value.to_str().ok()).and_then(|value| value.parse::<u64>().ok());
            let next = headers.get("link").and_then(|value| value.to_str().ok()).and_then(render::next_link).map(|value| self.build_url(&value)).transpose()?;
            let value = parse_body(response, status.is_success()).await?;
            if status.is_success() {
                if read_only && matches!(value, Value::String(_)) {
                    return Err(AppError::Http { status: 502, message: "Canvas returned a web page instead of API data (often a login, single sign-on, or maintenance page).".to_string() });
                }
                return Ok(Page { value, next });
            }
            let rate_limited = status == StatusCode::TOO_MANY_REQUESTS || (status == StatusCode::FORBIDDEN && is_rate_limit_rejection(&headers, &value));
            if read_only && (rate_limited || matches!(status, StatusCode::INTERNAL_SERVER_ERROR | StatusCode::BAD_GATEWAY | StatusCode::SERVICE_UNAVAILABLE | StatusCode::GATEWAY_TIMEOUT)) && attempt < MAX_READ_RETRIES {
                tokio::time::sleep(retry_delay(attempt, retry_after)).await;
                attempt += 1;
                continue;
            }
            if rate_limited {
                return Err(AppError::RateLimited);
            }
            let safe_value = render::normalize_value(value);
            let message = safe_value.get("errors").and_then(Value::as_array).and_then(|errors| errors.first()).and_then(|error| error.get("message")).and_then(Value::as_str).or_else(|| safe_value.get("message").and_then(Value::as_str)).or_else(|| safe_value.as_str()).unwrap_or("Canvas did not accept the request").to_string();
            let message = render::compact_text(&message, 2_000);
            return Err(match status {
                StatusCode::UNAUTHORIZED => classify_unauthorized(&headers, &safe_value, message),
                StatusCode::FORBIDDEN => AppError::PermissionDenied(message),
                StatusCode::NOT_FOUND => AppError::NotFound(message),
                _ => AppError::Http { status: status.as_u16(), message },
            });
        }
    }
    fn build_url(&self, path: &str) -> Result<String, AppError> {
        let raw_path = path.split(['?', '#']).next().unwrap_or(path);
        if raw_path.split(['/', '\\']).any(|segment| matches!(segment, "." | "..")) || raw_path.to_ascii_lowercase().contains("%2e") {
            return Err(AppError::Config("Canvas returned an unsafe path.".to_string()));
        }
        let url = if path.starts_with("http://") || path.starts_with("https://") {
            Url::parse(path)?
        } else {
            let normalized = if path.starts_with('/') { path.to_string() } else { format!("/{path}") };
            Url::parse(&format!("{}{}", self.base_url, normalized))?
        };
        if url.scheme().to_ascii_lowercase() != self.scheme || url.host_str().map(|host| host.to_ascii_lowercase()).as_deref() != Some(self.host.as_str()) || url.port_or_known_default() != self.port {
            return Err(AppError::Config("Canvas returned a link to a different school address.".to_string()));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(AppError::Config("Canvas returned a link with embedded sign-in details.".to_string()));
        }
        if has_credential_query(&url) || url.fragment().is_some() {
            return Err(AppError::Config("Canvas returned a link with credential fields.".to_string()));
        }
        Ok(url.to_string())
    }
}
fn json_id(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(value) => Some(value.clone()),
        Value::Number(value) => Some(value.to_string()),
        _ => None,
    }
}
fn upload_file_id(value: Value) -> Result<String, AppError> {
    json_id(value.get("id")).ok_or_else(|| AppError::StateUncertain("Canvas accepted the transfer but did not return a file reference.".to_string()))
}
async fn validate_transfer_url(url: &Url, allow_local: bool, allow_configured_origin: bool) -> Result<Vec<SocketAddr>, AppError> {
    validate_transfer_url_shape(url, allow_local)?;
    let unsafe_address = || AppError::InvalidInput("Canvas returned an unsafe transfer address".to_string());
    let host = url.host_str().ok_or_else(unsafe_address)?;
    let port = url.port_or_known_default().ok_or_else(unsafe_address)?;
    if let Ok(ip) = host.parse::<IpAddr>() {
        if allow_local && !ip.is_loopback() || !allow_local && !allow_configured_origin && !is_public_ip(ip) || allow_configured_origin && !is_configured_origin_ip(ip) {
            return Err(unsafe_address());
        }
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let addresses = tokio::net::lookup_host((host, port)).await.map_err(|_| unsafe_address())?.collect::<BTreeSet<_>>();
    if addresses.is_empty() {
        return Err(unsafe_address());
    }
    let valid = if allow_local {
        addresses.iter().all(|address| address.ip().is_loopback())
    } else if allow_configured_origin {
        addresses.iter().all(|address| is_configured_origin_ip(address.ip()))
    } else {
        addresses.iter().all(|address| is_public_ip(address.ip()))
    };
    if !valid {
        return Err(unsafe_address());
    }
    Ok(addresses.into_iter().collect())
}
fn validate_transfer_url_shape(url: &Url, allow_local: bool) -> Result<(), AppError> {
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() || (url.scheme() != "https" && !(allow_local && url.scheme() == "http")) {
        return Err(AppError::InvalidInput("Canvas returned an unsafe transfer address".to_string()));
    }
    Ok(())
}
fn is_configured_origin_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => !address.is_unspecified() && !address.is_multicast(),
        IpAddr::V6(address) => !address.is_unspecified() && !address.is_multicast(),
    }
}
fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok_and(|address| address.is_loopback())
}
/// Globally routable unicast only; shared by Canvas transfers and hosted OAuth metadata fetches.
pub(crate) fn is_public_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_ipv4(address),
        IpAddr::V6(address) => is_public_ipv6(address),
    }
}
fn is_public_ipv4(address: Ipv4Addr) -> bool {
    let [a, b, c, d] = address.octets();
    !(address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_broadcast()
        || address.is_multicast()
        || address.is_unspecified()
        || a == 0
        || (a == 100 && (64..=127).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 0 && c == 2)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a >= 240
        || (a == 255 && b == 255 && c == 255 && d == 255))
}
fn is_public_ipv6(address: Ipv6Addr) -> bool {
    if let Some(v4) = address.to_ipv4_mapped() {
        return is_public_ipv4(v4);
    }
    let segments = address.segments();
    (segments[0] & 0xe000) == 0x2000 && !(segments[0] == 0x2001 && segments[1] < 0x0200) && !(segments[0] == 0x2001 && segments[1] == 0x0db8) && segments[0] != 0x2002 && !(segments[0] == 0x2620 && segments[1] == 0x004f && segments[2] == 0x8000) && !(segments[0] == 0x3fff && (segments[1] & 0xf000) == 0)
}
fn validate_commit_shape(op: &str, target: &EntityRef, input: &ActionInput) -> Result<(), AppError> {
    if op == "delete" {
        return Err(AppError::Unsupported("delete is disabled".to_string()));
    }
    if op == "publish" && (!matches!(target.kind.as_str(), "assignment" | "module" | "page" | "discussion") || !input.set.is_empty() || input.text.is_some()) {
        return Err(AppError::Unsupported("publish only permits published=true on an allowlisted target".to_string()));
    }
    if op == "update" {
        if target.kind != "assignment" {
            return Err(AppError::Unsupported("update is allowlisted for assignments only".to_string()));
        }
        const FIELDS: &[&str] = &["name", "description", "due_at", "lock_at", "unlock_at", "points_possible"];
        if input.set.keys().any(|key| !FIELDS.contains(&key.as_str())) {
            return Err(AppError::Unsupported("that update field is not allowlisted".to_string()));
        }
        if input.text.is_some() {
            return Err(AppError::Unsupported("assignment updates use only allowlisted fields".to_string()));
        }
    }
    if matches!(op, "submit" | "upload") && target.kind != "assignment" {
        return Err(AppError::InvalidInput("submission actions target assignments only".to_string()));
    }
    if matches!(op, "comment" | "post" | "reply") && target.kind != "discussion" {
        return Err(AppError::InvalidInput("discussion actions target discussions only".to_string()));
    }
    if op == "message" && !matches!(target.kind.as_str(), "person" | "course") {
        return Err(AppError::InvalidInput("message target is not allowlisted".to_string()));
    }
    Ok(())
}
fn readiness_gate(current: &Value, target: &EntityRef, action: &ActionInput) -> Result<(), AppError> {
    if current.get("locked_for_user").and_then(Value::as_bool) == Some(true) {
        return Err(AppError::Locked(target.title.clone()));
    }
    let now = Utc::now();
    for key in ["unlock_at"] {
        if current.get(key).and_then(Value::as_str).and_then(parse_canvas_time).is_some_and(|time| time > now) {
            return Err(AppError::Closed(format!("{} is not open until {}", target.title, current.get(key).and_then(Value::as_str).unwrap_or("later"))));
        }
    }
    for key in ["lock_at", "close_at"] {
        if current.get(key).and_then(Value::as_str).and_then(parse_canvas_time).is_some_and(|time| time <= now) {
            return Err(AppError::Closed(target.title.clone()));
        }
    }
    if current.get("can_submit").and_then(Value::as_bool) != Some(true) {
        return Err(AppError::Unsupported("Canvas did not explicitly report that this assignment can accept submissions".to_string()));
    }
    if let Some(allowed) = current.get("allowed_attempts").and_then(Value::as_i64)
        && allowed > 0
    {
        let attempt = current.get("submission").and_then(|submission| submission.get("attempt")).and_then(Value::as_i64).ok_or_else(|| AppError::Unsupported("Canvas did not report the current attempt for this limited-attempt assignment".to_string()))?;
        if attempt >= allowed {
            return Err(AppError::Unsupported("the allowed submission attempts are exhausted".to_string()));
        }
    }
    let types = current.get("submission_types").and_then(Value::as_array).ok_or_else(|| AppError::Unsupported("Canvas did not report accepted submission types for this assignment".to_string()))?.iter().filter_map(Value::as_str).collect::<Vec<_>>();
    let wanted = if action.file.is_some() {
        "online_upload"
    } else if action.url.is_some() {
        "online_url"
    } else {
        "online_text_entry"
    };
    if !types.contains(&wanted) {
        return Err(AppError::Unsupported(format!("Canvas does not accept {wanted} submissions for this assignment")));
    }
    if let Some(path) = &action.file
        && let Some(extensions) = current.get("allowed_extensions").and_then(Value::as_array)
        && !extensions.is_empty()
    {
        let extension = Path::new(path).extension().and_then(|value| value.to_str()).unwrap_or("").to_ascii_lowercase();
        if !extensions.iter().filter_map(Value::as_str).any(|value| value.trim_start_matches('.').eq_ignore_ascii_case(&extension)) {
            return Err(AppError::Unsupported("the file extension is not accepted by Canvas".to_string()));
        }
    }
    Ok(())
}
const MAX_READ_RETRIES: u32 = 3;
/// Active courses change about once a term, and writes clear every cache, so most agent turns can
/// skip refetching them. Assignment, planner, and activity data keep their short TTLs.
const COURSE_CACHE_TTL: Duration = Duration::from_secs(120);
/// Exponential backoff with jitter, honoring Retry-After but capped so hosted calls fit their deadline.
fn retry_delay(attempt: u32, retry_after: Option<u64>) -> Duration {
    let base = retry_after.map_or_else(|| Duration::from_millis(500 * 2_u64.saturating_pow(attempt)), Duration::from_secs);
    let jitter = Duration::from_millis((Uuid::new_v4().as_u128() % 400) as u64);
    (base + jitter).min(Duration::from_secs(10))
}
/// Canvas throttles with `403 Forbidden (Rate Limit Exceeded)` rather than 429.
fn is_rate_limit_rejection(headers: &reqwest::header::HeaderMap, body: &Value) -> bool {
    let exhausted = headers.get("x-rate-limit-remaining").and_then(|value| value.to_str().ok()).and_then(|value| value.trim().parse::<f64>().ok()).is_some_and(|remaining| remaining <= 0.0);
    exhausted || body.to_string().to_ascii_lowercase().contains("rate limit exceeded")
}
async fn parse_body(response: reqwest::Response, success: bool) -> Result<Value, AppError> {
    let limit = if success { MAX_RESPONSE_BODY_BYTES } else { MAX_ERROR_BODY_BYTES };
    parse_body_with_limit(response, limit).await
}
async fn parse_body_with_limit(mut response: reqwest::Response, limit: usize) -> Result<Value, AppError> {
    if response.content_length().is_some_and(|length| length > limit as u64) {
        return Err(AppError::Http { status: response.status().as_u16(), message: "Canvas response exceeded the safety size limit.".to_string() });
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len().saturating_add(chunk.len()) > limit {
            return Err(AppError::Http { status: response.status().as_u16(), message: "Canvas response exceeded the safety size limit.".to_string() });
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&bytes);
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    Ok(serde_json::from_str(&text).unwrap_or_else(|_| Value::String(render::compact_text(&text, 64 * 1024))))
}
fn same_origin_redirect_policy(origin: Url) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        let target = attempt.url();
        let same_origin = target.scheme().eq_ignore_ascii_case(origin.scheme()) && target.host_str().zip(origin.host_str()).is_some_and(|(left, right)| left.eq_ignore_ascii_case(right)) && target.port_or_known_default() == origin.port_or_known_default();
        if attempt.previous().len() >= 5 {
            attempt.error("Canvas redirected too many times")
        } else if same_origin {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}
fn has_credential_query(url: &Url) -> bool {
    url.query_pairs().any(|(key, _)| {
        let key = key.to_ascii_lowercase();
        let compact = key.replace(['_', '-'], "");
        key.starts_with("x-amz-") || key.starts_with("x-goog-") || matches!(compact.as_str(), "token" | "accesstoken" | "refreshtoken" | "secret" | "signature" | "sig" | "authorization" | "cookie" | "sessiontoken" | "xgoogcredential" | "xgoogsignature")
    })
}
fn is_safe_canvas_web_url(url: &Url) -> bool {
    url.scheme().eq_ignore_ascii_case("https") || (url.scheme().eq_ignore_ascii_case("http") && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "::1")))
}
/// Canvas answers 401 both for a dead token (`"status":"unauthenticated"`, "Invalid access token")
/// and for some ordinary permission failures (`"status":"unauthorized"`, "user not authorized to
/// perform that action"). Only the first means "reconnect"; hosted mode revokes grants on it.
/// A 401 without Canvas's own invalid-token signal (an SSO or gateway page during an incident) is
/// reported as a Canvas error, because hosted mode revokes grants on `TokenRejected`.
fn classify_unauthorized(headers: &reqwest::header::HeaderMap, body: &Value, message: String) -> AppError {
    let status = body.get("status").and_then(Value::as_str).unwrap_or("");
    let lower = message.to_ascii_lowercase();
    let canvas_challenge = headers.get(reqwest::header::WWW_AUTHENTICATE).and_then(|value| value.to_str().ok()).is_some_and(|value| value.to_ascii_lowercase().contains("canvas"));
    if status.eq_ignore_ascii_case("unauthorized") || lower.contains("not authorized") {
        AppError::PermissionDenied(message)
    } else if status.eq_ignore_ascii_case("unauthenticated") || lower.contains("access token") || canvas_challenge {
        AppError::TokenRejected
    } else {
        AppError::Http { status: 401, message }
    }
}
fn session_handoff_error() -> AppError {
    AppError::Config("Canvas could not prepare a browser session.".to_string())
}
fn session_status_error(status: StatusCode) -> AppError {
    match status {
        StatusCode::UNAUTHORIZED => AppError::TokenRejected,
        StatusCode::FORBIDDEN => AppError::PermissionDenied("Canvas did not permit a browser session.".to_string()),
        StatusCode::NOT_FOUND => AppError::NotFound("Canvas browser session is unavailable.".to_string()),
        _ => AppError::Http { status: status.as_u16(), message: "Canvas could not create a browser session.".to_string() },
    }
}
fn optional_source(result: Result<Vec<Value>, AppError>, course_title: &str, source: &str, warnings: &mut Vec<String>) -> Result<Vec<Value>, AppError> {
    match result {
        Ok(values) => Ok(values),
        // A tab the teacher turned off (Files, Pages, ...) answers 403/404 every time. That is a definite
        // "this course has none", not missing evidence, so it must not mark every result partial.
        Err(AppError::PermissionDenied(_) | AppError::NotFound(_)) => Ok(Vec::new()),
        Err(error) if is_optional_source_error(&error) => {
            warnings.push(format!("{}: {} could not be read ({})", course_title, source, error));
            Ok(Vec::new())
        }
        Err(error) => Err(error),
    }
}
fn is_optional_source_error(error: &AppError) -> bool {
    matches!(error, AppError::PermissionDenied(_) | AppError::NotFound(_) | AppError::RateLimited | AppError::Network { .. }) || matches!(error, AppError::Http { status, .. } if *status >= 500)
}
fn compact_planner_item(value: &Value) -> Value {
    let plannable = value.get("plannable");
    let title = plannable.and_then(|item| item.get("title")).or_else(|| value.get("title"));
    let reference_id = value.get("planner_id").or_else(|| value.get("id")).cloned().unwrap_or(Value::Null);
    let mut item = json!({
        "kind": "calendar",
        "reference": format!(
            "planner:{}",
            reference_id
                .as_str()
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| reference_id.to_string())
        ),
        "title": title,
        "course_id": value.get("course_id").or_else(|| value.get("context_id")),
        "course": value.get("context_name").or_else(|| value.get("course_name")),
        "due": value.get("plannable_date").or_else(|| value.get("due_at")),
        "status": value.get("plannable_type").or_else(|| value.get("workflow_state")),
    });
    if let Some(details) = value.get("details").and_then(Value::as_str) {
        item["summary"] = Value::String(render::compact_text(details, 240));
    }
    // The assignment id (joins to the assignment list) and the instructor-comment flag. Canvas has used both
    // `has_feedback` and `with_feedback` for the flag, so either is read.
    if let Some(id) = plannable.and_then(|plannable| plannable.get("id")) {
        item["plannable_id"] = id.clone();
    }
    if let Some(flag) = value.get("submissions").and_then(|submissions| submissions.get("has_feedback").or_else(|| submissions.get("with_feedback"))).and_then(Value::as_bool) {
        item["has_feedback"] = Value::Bool(flag);
    }
    if let Some(url) = plannable.and_then(|item| item.get("html_url")).or_else(|| value.get("html_url")) {
        item["url"] = url.clone();
    }
    item
}
fn compact_feedback(value: &Value) -> Value {
    match value {
        Value::Array(values) => Value::Array(
            values
                .iter()
                .filter_map(|comment| {
                    let Value::Object(object) = comment else {
                        return Some(Value::String(render::compact_text(comment.as_str().unwrap_or_default(), 240)));
                    };
                    let mut compact = serde_json::Map::new();
                    for key in ["comment", "message", "author_name", "created_at"] {
                        if let Some(value) = object.get(key) {
                            compact.insert(key.to_string(), value.as_str().map(|text| Value::String(render::compact_text(text, 240))).unwrap_or_else(|| value.clone()));
                        }
                    }
                    (!compact.is_empty()).then_some(Value::Object(compact))
                })
                .take(12)
                .collect(),
        ),
        Value::String(text) => Value::String(render::compact_text(text, 240)),
        other => other.clone(),
    }
}
fn compact_assignment(value: &Value, course_id: &str, course_title: &str) -> Value {
    let submission_evidence = if submission_has_evidence(value.get("submission")) { "included" } else { "unavailable" };
    let submission = value.get("submission").cloned().unwrap_or(Value::Null);
    let status = submission.get("workflow_state").and_then(Value::as_str).or_else(|| submission.get("status").and_then(Value::as_str)).unwrap_or("unknown");
    // Canvas's own flag is authoritative; the past-due guess applies only when Canvas is silent, and
    // never to excused work or assignments that take no online submission.
    let excused = value.get("excused").or_else(|| submission.get("excused")).and_then(Value::as_bool) == Some(true);
    let offline = value.get("submission_types").and_then(Value::as_array).is_some_and(|types| !types.is_empty() && types.iter().all(|kind| matches!(kind.as_str(), Some("none" | "on_paper" | "not_graded"))));
    let canvas_missing = submission.get("missing").or_else(|| value.get("missing")).and_then(Value::as_bool);
    let past_due = value.get("due_at").and_then(Value::as_str).and_then(parse_canvas_time).is_some_and(|due| due < Utc::now());
    let missing = !excused && canvas_missing.unwrap_or(!offline && submission_evidence == "included" && status == "unsubmitted" && past_due);
    let workflow = match status {
        "pending" | "pending_review" => "pending_review",
        "submitted" => "submitted",
        "graded" => "graded",
        "unsubmitted" => "unsubmitted",
        _ => "unknown",
    };
    let state = if missing {
        "missing"
    } else if workflow != "unknown" {
        workflow
    } else {
        "upcoming"
    };
    let item = json!({
        "kind": "assignment",
        "reference": format!("course:{course_id}/assignment:{}", value.get("id").and_then(Value::as_str).unwrap_or("")),
        "id": value.get("id"),
        "course": course_title,
        "course_id": course_id,
        "title": value.get("name"),
        "summary": value.get("description").and_then(Value::as_str).map(|description| render::compact_text(description, 240)),
        "due": value.get("due_at"),
        "points": value.get("points_possible"),
        "status": status,
        "workflow": workflow,
        "missing": missing,
        "late": value.get("late").or_else(|| submission.get("late")),
        "excused": value.get("excused").or_else(|| submission.get("excused")),
        "locked": value.get("locked"),
        "can_submit": value.get("can_submit").cloned().unwrap_or(Value::Null),
        "has_score": submission.get("score").is_some_and(|v| !v.is_null()),
        "has_feedback": submission.get("submission_comments").is_some_and(|v| !v.is_null()),
        "submission_evidence": submission_evidence,
        "state": state,
        "score": submission.get("score"),
        "feedback": submission.get("submission_comments").map(compact_feedback),
        "updated_at": value.get("updated_at"),
    });
    item
}
fn semantic_field(kind: &str, key: &str, value: &str) -> (String, String) {
    let prefix = match kind {
        "assignment" => "assignment",
        "page" => "wiki_page",
        "module" | "module-item" => "module",
        "discussion" => "discussion",
        _ => "",
    };
    let field = match key {
        "due" => "due_at",
        "title" => "name",
        "body" if kind == "page" => "body",
        "body" => "message",
        other => other,
    };
    if prefix.is_empty() { (field.to_string(), value.to_string()) } else { (format!("{prefix}[{field}]"), value.to_string()) }
}
fn pair(key: &str, value: &str) -> (String, String) {
    (key.to_string(), value.to_string())
}
pub fn submission_has_evidence(value: Option<&Value>) -> bool {
    let Some(object) = value.and_then(Value::as_object) else {
        return false;
    };
    ["id", "attempt", "submitted_at", "workflow_state", "status", "score", "grade", "missing", "late", "excused", "submission_comments"].iter().any(|key| object.contains_key(*key))
}
fn id_matches(value: Option<&Value>, expected: &str) -> bool {
    value.is_some_and(|value| value.as_str() == Some(expected) || value.as_i64().is_some_and(|number| number.to_string() == expected) || value.as_u64().is_some_and(|number| number.to_string() == expected))
}
fn value_digest(value: &Value) -> String {
    let mut digest = Sha256::new();
    digest.update(serde_json::to_vec(value).unwrap_or_default());
    format!("{:x}", digest.finalize())
}
fn parse_canvas_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value).ok().map(|value| value.with_timezone(&Utc)).or_else(|| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?.and_hms_opt(0, 0, 0).map(|value| value.and_utc()))
}
pub fn local_date(value: &str) -> Option<NaiveDate> {
    parse_canvas_time(value).map(|value| value.with_timezone(&Local).date_naive())
}
pub fn local_date_in_timezone(value: &str, timezone: Option<&str>) -> Option<NaiveDate> {
    let parsed = parse_canvas_time(value)?;
    let Some(timezone) = timezone else {
        return local_date(value);
    };
    timezone.parse::<chrono_tz::Tz>().ok().map_or_else(|| local_date(value), |zone| Some(parsed.with_timezone(&zone).date_naive()))
}
pub(crate) fn profile_today(timezone: Option<&str>) -> NaiveDate {
    let now = Utc::now();
    timezone.and_then(|value| value.parse::<chrono_tz::Tz>().ok()).map(|zone| now.with_timezone(&zone).date_naive()).unwrap_or_else(|| Local::now().date_naive())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{MockResponse, mock_canvas};
    #[test]
    fn planner_items_carry_the_assignment_id_and_comment_flag() {
        let live = json!({"plannable_type":"assignment","plannable_date":"2026-10-06T04:59:00Z","course_id":110796,"context_name":"Biology","plannable":{"id":2734251,"title":"De-extinction","due_at":"2026-10-06T04:59:00Z","points_possible":20.0},"submissions":{"submitted":true,"graded":true,"has_feedback":true,"missing":false}});
        let item = compact_planner_item(&live);
        assert_eq!(item["plannable_id"], json!(2734251));
        assert_eq!(item["has_feedback"], json!(true));
        let docs_shape = json!({"plannable_type":"assignment","plannable":{"id":7},"submissions":{"with_feedback":false}});
        assert_eq!(compact_planner_item(&docs_shape)["has_feedback"], json!(false), "docs spelling is read too");
        assert!(compact_planner_item(&json!({"plannable_type":"assignment","submissions":false})).get("has_feedback").is_none(), "no submission data means no claim");
    }
    #[test]
    fn disabled_course_tabs_are_empty_not_incomplete() {
        let mut warnings = Vec::new();
        assert!(optional_source(Err(AppError::PermissionDenied("x".into())), "Course", "files", &mut warnings).unwrap().is_empty());
        assert!(optional_source(Err(AppError::NotFound("x".into())), "Course", "pages", &mut warnings).unwrap().is_empty());
        assert!(warnings.is_empty(), "a turned-off tab is a definite answer");
        optional_source(Err(AppError::RateLimited), "Course", "files", &mut warnings).unwrap();
        assert_eq!(warnings.len(), 1, "throttling is still missing evidence");
    }
    #[tokio::test]
    async fn canvas_401_distinguishes_dead_tokens_from_permission_failures() {
        let (base, task) = mock_canvas(move |_, path, _| {
            if path.starts_with("/api/v1/forbidden") {
                MockResponse::json(401, r#"{"status":"unauthorized","errors":[{"message":"user not authorized to perform that action"}]}"#)
            } else if path.starts_with("/api/v1/gateway") {
                MockResponse::json(401, "<html>Sign in</html>")
            } else {
                MockResponse::json(401, r#"{"status":"unauthenticated","errors":[{"message":"Invalid access token."}]}"#)
            }
        })
        .await;
        let session = CanvasSession::new(&base, "token").unwrap();
        assert!(matches!(session.get_json("/api/v1/forbidden", &[]).await, Err(AppError::PermissionDenied(_))), "a permission failure must not send the student to reconnect");
        assert!(matches!(session.get_json("/api/v1/users/self/profile", &[]).await, Err(AppError::TokenRejected)));
        assert!(matches!(session.get_json("/api/v1/gateway", &[]).await, Err(AppError::Http { status: 401, .. })), "an unexplained 401 must not revoke a hosted grant");
        task.abort();
    }
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[tokio::test]
    async fn raw_reads_cannot_escape_the_api_prefix() {
        let hits = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&hits);
        let (base, task) = mock_canvas(move |_, _, _| {
            seen.fetch_add(1, Ordering::SeqCst);
            MockResponse::json(200, "[]")
        })
        .await;
        let session = CanvasSession::new(&base, "token").unwrap();
        for path in ["/api/v1/../../login/session_token", "/api/v1/%2e%2e/%2E%2E/login/session_token", "/api/v1\\..\\..\\login", "/login/session_token"] {
            assert!(session.read_api(path, &BTreeMap::new(), 10).await.is_err(), "{path} must be rejected");
        }
        assert_eq!(hits.load(Ordering::SeqCst), 0, "rejected paths never reach Canvas with the token");
        assert!(session.read_api("/api/v1/courses", &BTreeMap::new(), 10).await.is_ok());
        task.abort();
    }
    #[tokio::test]
    async fn canvas_403_rate_limit_is_retried_then_reported_as_rate_limited() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let (base, task) = mock_canvas(move |_, path, _| {
            let call = seen.fetch_add(1, Ordering::SeqCst);
            if path.starts_with("/api/v1/always") || call == 0 {
                return MockResponse::json(403, "403 Forbidden (Rate Limit Exceeded)").header("Retry-After", "0").header("X-Rate-Limit-Remaining", "0.0");
            }
            MockResponse::json(200, r#"{"id":"1"}"#)
        })
        .await;
        let session = CanvasSession::new(&base, "token").unwrap();
        assert_eq!(session.get_json("/api/v1/once", &[]).await.unwrap()["id"], "1", "one throttled read recovers");
        assert!(matches!(session.get_json("/api/v1/always", &[]).await, Err(AppError::RateLimited)), "persistent throttling is RateLimited, not PermissionDenied");
        task.abort();
    }
    #[tokio::test]
    async fn html_on_success_and_redirect_loops_fail_instead_of_looking_empty() {
        let (base, task) = mock_canvas(move |_, path, _| {
            if path.starts_with("/api/v1/loop") {
                return MockResponse::json(302, "").header("Location", "/api/v1/loop");
            }
            MockResponse::json(200, "<html>Single sign-on</html>")
        })
        .await;
        let session = CanvasSession::new(&base, "token").unwrap();
        assert!(matches!(session.active_courses(10).await, Err(AppError::Http { status: 502, .. })), "an SSO page is not zero courses");
        let started = std::time::Instant::now();
        assert!(session.get_json("/api/v1/loop", &[]).await.is_err());
        assert!(started.elapsed() < Duration::from_secs(5), "redirect loops stop at the hop cap, not the request timeout");
        task.abort();
    }
    #[tokio::test]
    async fn submission_preflight_requests_can_submit() {
        let (base, task) = mock_canvas(move |_, path, _| {
            if path.contains("include%5B%5D=can_submit") || path.contains("include[]=can_submit") {
                MockResponse::json(200, r#"{"id":"1","name":"Lab","can_submit":true,"submission_types":["online_text_entry"],"submission":{"attempt":0,"workflow_state":"unsubmitted"}}"#)
            } else {
                MockResponse::json(200, r#"{"id":"1","name":"Lab","submission_types":["online_text_entry"],"submission":{"attempt":0,"workflow_state":"unsubmitted"}}"#)
            }
        })
        .await;
        let session = CanvasSession::new(&base, "token").unwrap();
        let target = EntityRef { kind: "assignment".into(), id: "1".into(), course_id: Some("10".into()), title: "Lab".into(), endpoint: "/api/v1/courses/10/assignments/1".into() };
        let action = ActionInput { op: "submit".into(), target: target.key(), text: Some("answer".into()), file: None, url: None, recipients: Vec::new(), set: BTreeMap::new() };
        assert!(session.preflight(&target, &action).await.is_ok(), "real Canvas only returns can_submit when asked");
        task.abort();
    }
    use crate::model::OperationResult;
    async fn read_test_http_request(stream: &mut tokio::net::TcpStream) -> String {
        use tokio::io::AsyncReadExt;
        let mut bytes = Vec::new();
        let mut chunk = [0_u8; 8192];
        loop {
            let size = stream.read(&mut chunk).await.unwrap();
            if size == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..size]);
            assert!(bytes.len() <= 1024 * 1024, "test request exceeded 1 MiB");
            let Some(header_end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") else {
                continue;
            };
            let body_start = header_end + 4;
            let headers = String::from_utf8_lossy(&bytes[..header_end]).to_ascii_lowercase();
            if let Some(content_length) = headers.lines().find_map(|line| line.strip_prefix("content-length:").and_then(|value| value.trim().parse::<usize>().ok())) {
                if bytes.len() >= body_start + content_length {
                    break;
                }
            } else if headers.contains("transfer-encoding: chunked") {
                if bytes[body_start..].ends_with(b"\r\n0\r\n\r\n") {
                    break;
                }
            } else {
                break;
            }
        }
        String::from_utf8_lossy(&bytes).to_string()
    }
    async fn upload_confirmation_case(transfer_status: &str, location: Option<&str>, expect_confirmation: bool) -> (Result<String, AppError>, Vec<String>) {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let transfer_status = transfer_status.to_string();
        let location = location.map(ToOwned::to_owned);
        let task = tokio::spawn(async move {
            let mut requests = Vec::new();
            for step in 0..(2 + usize::from(expect_confirmation)) {
                let (mut stream, _) = listener.accept().await.unwrap();
                let request = read_test_http_request(&mut stream).await;
                let response = match step {
                    0 => {
                        let body = format!(r#"{{"upload_url":"http://{address}/upload","upload_params":{{}}}}"#);
                        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
                    }
                    1 => {
                        let location_header = location.as_deref().map(|value| format!("Location: {value}\r\n")).unwrap_or_default();
                        format!("HTTP/1.1 {transfer_status}\r\n{location_header}Content-Length: 0\r\nConnection: close\r\n\r\n")
                    }
                    _ => {
                        let body = r#"{"id":"42"}"#;
                        format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body)
                    }
                };
                stream.write_all(response.as_bytes()).await.unwrap();
                requests.push(request);
            }
            requests
        });
        let path = std::env::temp_dir().join(format!("canvas-upload-{}.txt", Uuid::new_v4()));
        tokio::fs::write(&path, b"test upload").await.unwrap();
        let session = CanvasSession::new(&format!("http://{address}"), "token").unwrap();
        let target = EntityRef { kind: "assignment".into(), id: "1".into(), course_id: Some("10".into()), title: "Task".into(), endpoint: "/api/v1/courses/10/assignments/1".into() };
        let result = session.upload_submission_file(&target, &path).await;
        tokio::fs::remove_file(path).await.unwrap();
        let requests = task.await.unwrap();
        (result, requests)
    }
    #[test]
    fn transfer_destinations_reject_private_and_reserved_networks() {
        for address in ["127.0.0.1", "10.0.0.1", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "192.0.2.1", "198.51.100.1", "203.0.113.1", "::1", "fc00::1", "fe80::1", "fec0::1", "64:ff9b::1", "100::1", "2001::1", "2001:2::1", "2001:20::1", "2001:db8::1", "2002::1", "2620:4f:8000::1", "3fff::1"] {
            assert!(!is_public_ip(address.parse().unwrap()), "{address} must not be a public transfer target");
        }
        assert!(is_public_ip("1.1.1.1".parse().unwrap()));
        assert!(is_public_ip("2606:4700:4700::1111".parse().unwrap()));
    }
    #[tokio::test]
    async fn transfer_url_allows_loopback_only_for_local_canvas() {
        let local = Url::parse("http://127.0.0.1:3000/file").unwrap();
        assert!(validate_transfer_url(&local, true, true).await.is_ok());
        assert!(validate_transfer_url(&local, false, false).await.is_err());
        let downgrade = Url::parse("http://example.com/file").unwrap();
        assert!(validate_transfer_url(&downgrade, false, false).await.is_err());
        let embedded = Url::parse("https://user:secret@example.com/file").unwrap();
        assert!(validate_transfer_url(&embedded, false, false).await.is_err());
        let internal = Url::parse("https://10.0.0.1/file").unwrap();
        assert!(validate_transfer_url(&internal, false, true).await.is_ok());
        assert!(validate_transfer_url(&internal, false, false).await.is_err());
    }
    #[test]
    fn chicago_timezone_handles_dst_boundary() {
        let before = local_date_in_timezone("2026-03-08T05:59:00Z", Some("America/Chicago"));
        let after = local_date_in_timezone("2026-03-08T06:01:00Z", Some("America/Chicago"));
        assert_eq!(before, Some(NaiveDate::from_ymd_opt(2026, 3, 7).unwrap()));
        assert_eq!(after, Some(NaiveDate::from_ymd_opt(2026, 3, 8).unwrap()));
    }
    #[test]
    fn missing_submission_is_unknown_not_unsubmitted() {
        let value = compact_assignment(&json!({"id":"1","name":"Task","due_at":"2099-01-01T00:00:00Z"}), "10", "Class");
        assert_eq!(value["workflow"], "unknown");
        assert_eq!(value["submission_evidence"], "unavailable");
        assert_eq!(value["missing"], false);
        let empty = compact_assignment(&json!({"id":"1","name":"Task","submission":{}}), "10", "Class");
        assert_eq!(empty["workflow"], "unknown");
        assert_eq!(empty["submission_evidence"], "unavailable");
    }
    #[test]
    fn missing_trusts_canvas_and_skips_excused_and_offline_work() {
        let past = "2020-01-01T00:00:00Z";
        let item = |extra: Value| {
            let mut value = json!({"id":"1","name":"Lab","due_at":past,"submission_types":["online_upload"],"submission":{"workflow_state":"unsubmitted","attempt":null}});
            for (key, field) in extra.as_object().unwrap() {
                if key == "submission" {
                    value["submission"].as_object_mut().unwrap().extend(field.as_object().unwrap().clone());
                } else {
                    value[key] = field.clone();
                }
            }
            compact_assignment(&value, "10", "Biology")["missing"].as_bool()
        };
        assert_eq!(item(json!({})), Some(true), "past due, unsubmitted, Canvas silent: heuristic applies");
        assert_eq!(item(json!({"submission":{"missing":false}})), Some(false), "Canvas saying not missing wins");
        assert_eq!(item(json!({"submission":{"excused":true}})), Some(false));
        assert_eq!(item(json!({"submission_types":["on_paper"]})), Some(false));
        assert_eq!(item(json!({"submission":{"workflow_state":"pending_review"}})), Some(false), "submitted work awaiting review is not missing");
    }
    #[test]
    fn readiness_rejects_future_unlock_and_bad_extension() {
        let target = EntityRef { kind: "assignment".into(), id: "1".into(), course_id: Some("10".into()), title: "Task".into(), endpoint: "/api/v1/courses/10/assignments/1".into() };
        let future = (Utc::now() + ChronoDuration::hours(1)).to_rfc3339();
        let action = ActionInput { op: "submit".into(), target: target.key(), text: None, file: Some("essay.exe".into()), url: None, recipients: Vec::new(), set: BTreeMap::new() };
        let current = json!({"unlock_at":future,"submission_types":["online_upload"],"can_submit":true,"allowed_extensions":["pdf"]});
        assert!(readiness_gate(&current, &target, &action).is_err());
        let current = json!({"submission_types":["online_upload"],"can_submit":true,"allowed_extensions":["pdf"]});
        assert!(readiness_gate(&current, &target, &action).is_err());
    }
    #[test]
    fn readiness_requires_type_evidence_and_allows_unlimited_metadata() {
        let target = EntityRef { kind: "assignment".into(), id: "1".into(), course_id: Some("10".into()), title: "Task".into(), endpoint: "/api/v1/courses/10/assignments/1".into() };
        let action = ActionInput { op: "submit".into(), target: target.key(), text: None, file: Some("essay.pdf".into()), url: None, recipients: Vec::new(), set: BTreeMap::new() };
        assert!(readiness_gate(&json!({"can_submit":true}), &target, &action).is_err());
        assert!(
            readiness_gate(
                &json!({
                    "can_submit": true,
                    "submission_types": ["online_upload"],
                    "allowed_attempts": 2
                }),
                &target,
                &action,
            )
            .is_err()
        );
        assert!(
            readiness_gate(
                &json!({
                    "can_submit": true,
                    "submission_types": ["online_upload"],
                    "allowed_extensions": [],
                    "allowed_attempts": -1,
                    "submission": {"attempt": 8}
                }),
                &target,
                &action,
            )
            .is_ok()
        );
    }
    #[test]
    fn assignment_update_rejects_unmapped_text_payload() {
        let target = EntityRef { kind: "assignment".into(), id: "1".into(), course_id: Some("10".into()), title: "Task".into(), endpoint: "/api/v1/courses/10/assignments/1".into() };
        let action = ActionInput { op: "update".into(), target: target.key(), text: Some("would otherwise map to an unsupported message field".into()), file: None, url: None, recipients: Vec::new(), set: BTreeMap::new() };
        assert!(validate_commit_shape("update", &target, &action).is_err());
    }
    #[tokio::test]
    async fn upload_step_three_confirms_redirect_with_canvas_bearer() {
        let (result, requests) = upload_confirmation_case("302 Found", Some("/api/v1/files/42/create_success"), true).await;
        assert_eq!(result.unwrap(), "42");
        assert!(requests[0].starts_with("POST /api/v1/courses/10/assignments/1/submissions/self/files"));
        assert!(requests[1].starts_with("POST /upload"));
        assert!(requests[2].starts_with("GET /api/v1/files/42/create_success"));
        assert!(requests[2].to_ascii_lowercase().contains("authorization: bearer token"));
    }
    #[tokio::test]
    async fn upload_step_three_accepts_created_location() {
        let (result, requests) = upload_confirmation_case("201 Created", Some("/api/v1/files/42/create_success"), true).await;
        assert_eq!(result.unwrap(), "42");
        assert!(requests[2].starts_with("GET /api/v1/files/42/create_success"));
    }
    #[tokio::test]
    async fn upload_step_three_rejects_missing_or_unsafe_location() {
        let (missing, _) = upload_confirmation_case("302 Found", None, false).await;
        assert!(matches!(missing, Err(AppError::StateUncertain(_))));
        let (unsafe_location, _) = upload_confirmation_case("201 Created", Some("https://evil.example/api/v1/files/42"), false).await;
        assert!(matches!(unsafe_location, Err(AppError::StateUncertain(_))));
    }
    #[tokio::test]
    async fn entity_views_are_materially_distinct() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0_u8; 4096];
                let size = stream.read(&mut request).await.unwrap();
                let body = r#"{"id":"1","name":"Task","description":"Directions","due_at":"2026-09-01T17:00:00Z","can_submit":true,"submission_types":["online_text_entry"],"submission":{"id":"2","workflow_state":"unsubmitted"},"rubric":[{"id":"3"}],"unexpected":"raw"}"#;
                let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
                stream.write_all(response.as_bytes()).await.unwrap();
                assert!(String::from_utf8_lossy(&request[..size]).starts_with("GET /api/v1/courses/10/assignments/1"));
            }
        });
        let session = CanvasSession::new(&format!("http://{}", address), "token").unwrap();
        let target = EntityRef { kind: "assignment".into(), id: "1".into(), course_id: Some("10".into()), title: "Task".into(), endpoint: "/api/v1/courses/10/assignments/1".into() };
        let detail = session.read_entity(&target, &View::Detail, &[], 0).await.unwrap();
        let context = session.read_entity(&target, &View::Context, &[], 0).await.unwrap();
        let full = session.read_entity(&target, &View::Full, &[], 0).await.unwrap();
        task.await.unwrap();
        assert!(detail.get("submission").is_none());
        assert!(context.get("submission").is_some());
        assert!(context.get("unexpected").is_none());
        assert_eq!(full["unexpected"], "raw");
    }
    #[tokio::test]
    async fn activity_read_stops_at_the_requested_limit_and_says_so() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = vec![0_u8; 16 * 1024];
                let size = stream.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..size]);
                let (body, link) = if request.contains("activity_stream") {
                    let items = (0..RETRIEVAL_BUDGET).map(|index| json!({"id":index,"title":"Activity","context_id":10,"created_at":"2026-10-09T12:00:00Z"})).collect::<Vec<_>>();
                    (serde_json::to_string(&items).unwrap(), format!("Link: <http://{}/api/v1/users/self/activity_stream?page=2>; rel=\"next\"\r\n", address))
                } else {
                    (r#"[{"id":"todo-1","title":"To-do","context_id":10}]"#.to_string(), String::new())
                };
                let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{}\r\n{}", body.len(), link, body);
                stream.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let session = CanvasSession::new(&format!("http://{}", address), "token").unwrap();
        let source = session.virtual_collection("new", Some("10"), 100, None).await.unwrap();
        task.await.unwrap();
        assert_eq!(source.items.iter().filter(|item| item["kind"] == "activity").count(), 100, "activity is capped at the requested limit, not the 5,000 budget");
        assert!(source.items.iter().any(|item| item["kind"] == "todo"));
        assert!(source.warnings.iter().any(|warning| warning.contains("activity") && warning.contains("truncated at 100")));
        let envelope = OperationResult { text: "activity".into(), data: Value::Array(source.items), artifacts: Vec::new(), warnings: source.warnings, next_action: None }.envelope();
        assert_eq!(envelope.status, crate::model::OutcomeStatus::Partial);
        assert!(envelope.completeness.truncated);
    }
    #[tokio::test]
    async fn assignment_retrieval_follows_link_to_page_two() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            for page in 1..=2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0_u8; 4096];
                let size = stream.read(&mut request).await.unwrap();
                let request = String::from_utf8_lossy(&request[..size]);
                let body = if page == 1 { r#"[{"id":"1","name":"First"}]"# } else { r#"[{"id":"2","name":"Second"}]"# };
                let link = if page == 1 { format!("Link: <http://{}/api/v1/courses/10/assignments?page=2>; rel=\"next\"\r\n", address) } else { String::new() };
                let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{}\r\n{}", body.len(), link, body);
                stream.write_all(response.as_bytes()).await.unwrap();
                assert!(request.starts_with("GET /api/v1/courses/10/assignments"));
            }
        });
        let session = CanvasSession::new(&format!("http://{}", address), "token").unwrap();
        let values = session.course_assignments("10", RETRIEVAL_BUDGET).await.unwrap();
        task.await.unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(values[1]["id"], "2");
    }
    #[test]
    fn session_token_query_is_credential_bearing() {
        let url = Url::parse("https://canvas.example/login/session_token?session_token=opaque").unwrap();
        assert!(has_credential_query(&url));
    }
    #[tokio::test]
    async fn session_url_accepts_same_origin_return_to_and_keeps_secret_out_of_errors() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 4096];
            let size = stream.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..size]);
            let request_target = request.lines().next().unwrap().split_whitespace().nth(1).unwrap();
            let request_url = Url::parse(&format!("http://{address}{request_target}")).unwrap();
            assert_eq!(request_url.query_pairs().find(|(key, _)| key == "return_to").map(|(_, value)| value.into_owned()), Some(format!("http://{address}/courses/42")));
            assert!(request.to_ascii_lowercase().contains("authorization: bearer token"));
            let body = format!(r#"{{"session_url":"http://{address}/opaque?session_token=opaque"}}"#);
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        let session = CanvasSession::new(&format!("http://{address}"), "token").unwrap();
        let value = session.session_url(Some("/courses/42")).await.unwrap();
        assert!(value.starts_with(&format!("http://{address}/opaque?")));
        assert!(value.contains("session_token=opaque"));
        task.await.unwrap();
    }
    #[tokio::test]
    async fn session_url_rejects_cross_origin_return_and_response_without_leaking_url() {
        use tokio::io::AsyncReadExt;
        let session = CanvasSession::new("https://canvas.example", "token").unwrap();
        let error = session.session_url(Some("https://evil.example/steal")).await.unwrap_err().to_string();
        assert!(!error.contains("evil.example"));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0_u8; 4096];
            let _ = stream.read(&mut request).await.unwrap();
            let body = r#"{"session_url":"https://evil.example/opaque"}"#;
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        let session = CanvasSession::new(&format!("http://{address}"), "token").unwrap();
        let error = session.session_url(None).await.unwrap_err().to_string();
        assert!(!error.contains("evil.example"));
        task.await.unwrap();
    }
    #[tokio::test]
    async fn session_url_response_is_bounded() {
        use tokio::io::AsyncWriteExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let body = "x".repeat(MAX_SESSION_RESPONSE_BYTES + 1);
            let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}", body.len(), body);
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        let session = CanvasSession::new(&format!("http://{address}"), "token").unwrap();
        let error = session.session_url(None).await.unwrap_err().to_string();
        assert!(error.contains("browser session"));
        task.await.unwrap();
    }
}
