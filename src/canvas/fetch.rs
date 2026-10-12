//! Canvas reads, mapped straight into the typed model. Every request here is side-effect free:
//! no `include[]=read_state`, no conversation GETs that mark messages read.
use super::http::{Client, Job, decode};
use crate::err::{Code, Error, Result};
use crate::model::{Announcement, Course, Group, Kind, Sub, Todo, User, Work};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
struct RestProfile {
    id: Value,
    name: Option<String>,
    short_name: Option<String>,
    time_zone: Option<String>,
}

pub fn user(client: &Client) -> Result<User> {
    let profile: RestProfile = client.get("/api/v1/users/self/profile", &[])?;
    Ok(User { id: id_text(&profile.id), name: profile.name.or(profile.short_name).unwrap_or_default(), tz: profile.time_zone })
}

#[derive(Deserialize)]
struct RestCourse {
    id: Value,
    name: Option<String>,
    original_name: Option<String>,
    course_code: Option<String>,
    #[serde(default)]
    access_restricted_by_date: bool,
    start_at: Option<String>,
    term: Option<RestTerm>,
    #[serde(default)]
    teachers: Vec<RestPerson>,
    #[serde(default)]
    enrollments: Vec<RestEnrollment>,
    #[serde(default)]
    hide_final_grades: bool,
    #[serde(default)]
    apply_assignment_group_weights: bool,
}
#[derive(Deserialize)]
struct RestTerm {
    name: Option<String>,
    start_at: Option<String>,
}
#[derive(Deserialize)]
struct RestPerson {
    display_name: Option<String>,
}
#[derive(Deserialize)]
struct RestEnrollment {
    #[serde(rename = "type")]
    kind: Option<String>,
    computed_current_score: Option<f64>,
    computed_current_grade: Option<String>,
    current_period_computed_current_score: Option<f64>,
    current_period_computed_current_grade: Option<String>,
    #[serde(default)]
    multiple_grading_periods_enabled: bool,
}

pub fn courses(client: &Client) -> Result<Vec<Course>> {
    let query = [("enrollment_state", "active".to_string()), ("include[]", "total_scores".into()), ("include[]", "current_grading_period_scores".into()), ("include[]", "term".into()), ("include[]", "teachers".into()), ("per_page", "100".into())];
    let (raw, _) = client.get_all::<RestCourse>("/api/v1/courses", &query, 200)?;
    Ok(raw
        .into_iter()
        .filter(|c| !c.access_restricted_by_date && c.name.is_some())
        .map(|c| {
            let student = c.enrollments.iter().find(|e| e.kind.as_deref().is_some_and(|k| k.contains("student"))).or(c.enrollments.first());
            let (score, grade) = student.map_or((None, None), |e| if e.multiple_grading_periods_enabled && e.current_period_computed_current_score.is_some() { (e.current_period_computed_current_score, e.current_period_computed_current_grade.clone()) } else { (e.computed_current_score, e.computed_current_grade.clone()) });
            let name = c.name.unwrap_or_default();
            let (name, nickname) = match c.original_name {
                Some(original) if original != name => (original, Some(name)),
                _ => (name, None),
            };
            Course {
                id: id_text(&c.id),
                code: c.course_code.unwrap_or_default(),
                name,
                nickname,
                start: c.term.as_ref().and_then(|t| t.start_at.clone()).or(c.start_at),
                term: c.term.and_then(|t| t.name).filter(|t| !t.eq_ignore_ascii_case("default term")),
                teachers: c.teachers.into_iter().filter_map(|t| t.display_name).collect(),
                score,
                grade,
                hide_totals: c.hide_final_grades,
                weighted: c.apply_assignment_group_weights,
                groups: Vec::new(),
            }
        })
        .collect())
}

/// Assignments, own submissions, and grading groups for every course in one GraphQL request
/// (plus follow-up pages for courses with more than 100 items).
/// The per-course selection for the dashboard query. Courses are requested by id with aliases
/// (`c0: course(id: …)`), never via `allCourses`, which also returns every past enrollment
/// (measured: 28.6 s and 1.27 MB on a real account with prior-year courses).
const COURSE_FRAGMENT: &str = r#"
fragment C on Course {
  _id
  applyGroupWeights
  assignmentGroupsConnection { nodes { _id name groupWeight rules { dropLowest dropHighest neverDrop { _id } } } }
  assignmentsConnection(filter: {gradingPeriodId: null}, first: 100) { pageInfo { hasNextPage endCursor } nodes { ...A } }
  submissionsConnection(filter: {states: [unsubmitted, submitted, pending_review, graded]}, first: 100) { pageInfo { hasNextPage endCursor } nodes { ...S } }
}
fragment A on Assignment { _id name dueAt lockAt unlockAt pointsPossible submissionTypes assignmentGroupId omitFromFinalGrade updatedAt published quiz { _id } discussion { _id } }
fragment S on Submission { assignmentId state submittedAt gradedAt score grade late missing excused gradeHidden attempt unreadCommentCount }
"#;

/// Canvas allows 20 aliases per GraphQL request.
const ALIASES_PER_QUERY: usize = 20;

fn dashboard_query(ids: &[&str]) -> String {
    let fields: String = ids.iter().enumerate().filter(|(_, id)| id.bytes().all(|b| b.is_ascii_digit() || b == b'~')).map(|(i, id)| format!("c{i}: course(id: \"{id}\") {{ ...C }} ")).collect();
    format!("query Dashboard {{ {fields}}}{COURSE_FRAGMENT}")
}

const ASSIGNMENT_PAGE: &str = r#"
query Page($id: ID!, $after: String) { course(id: $id) { assignmentsConnection(filter: {gradingPeriodId: null}, first: 100, after: $after) { pageInfo { hasNextPage endCursor } nodes { ...A } } } }
fragment A on Assignment { _id name dueAt lockAt unlockAt pointsPossible submissionTypes assignmentGroupId omitFromFinalGrade updatedAt published quiz { _id } discussion { _id } }
"#;

const SUBMISSION_PAGE: &str = r#"
query Page($id: ID!, $after: String) { course(id: $id) { submissionsConnection(filter: {states: [unsubmitted, submitted, pending_review, graded]}, first: 100, after: $after) { pageInfo { hasNextPage endCursor } nodes { ...S } } } }
fragment S on Submission { assignmentId state submittedAt gradedAt score grade late missing excused gradeHidden attempt unreadCommentCount }
"#;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GCourse {
    #[serde(rename = "_id")]
    id: String,
    #[serde(default)]
    apply_group_weights: Option<bool>,
    assignment_groups_connection: Option<Nodes<GGroup>>,
    assignments_connection: Option<Conn<GAssignment>>,
    submissions_connection: Option<Conn<GSubmission>>,
}
#[derive(Deserialize)]
struct Nodes<T> {
    #[serde(default = "Vec::new")]
    nodes: Vec<Option<T>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Conn<T> {
    page_info: PageInfo,
    #[serde(default = "Vec::new")]
    nodes: Vec<Option<T>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GGroup {
    #[serde(rename = "_id")]
    id: String,
    name: Option<String>,
    group_weight: Option<f64>,
    rules: Option<GRules>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GRules {
    drop_lowest: Option<u32>,
    drop_highest: Option<u32>,
    #[serde(default)]
    never_drop: Option<Vec<GId>>,
}
#[derive(Deserialize)]
struct GId {
    #[serde(rename = "_id")]
    id: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GAssignment {
    #[serde(rename = "_id")]
    id: String,
    name: Option<String>,
    due_at: Option<String>,
    lock_at: Option<String>,
    unlock_at: Option<String>,
    points_possible: Option<f64>,
    #[serde(default)]
    submission_types: Option<Vec<String>>,
    assignment_group_id: Option<String>,
    #[serde(default)]
    omit_from_final_grade: Option<bool>,
    updated_at: Option<String>,
    published: Option<bool>,
    quiz: Option<GId>,
    discussion: Option<GId>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct GSubmission {
    assignment_id: String,
    state: Option<String>,
    submitted_at: Option<String>,
    graded_at: Option<String>,
    score: Option<f64>,
    grade: Option<String>,
    #[serde(default)]
    late: Option<bool>,
    #[serde(default)]
    missing: Option<bool>,
    #[serde(default)]
    excused: Option<bool>,
    #[serde(default)]
    grade_hidden: Option<bool>,
    #[serde(default)]
    attempt: Option<u32>,
    #[serde(default)]
    unread_comment_count: Option<u32>,
}

pub struct WorkResult {
    pub work: Vec<Work>,
    /// course id → (weighted, groups)
    pub groups: BTreeMap<String, (bool, Vec<Group>)>,
    /// Courses whose work could not be read completely, with the reason.
    pub gaps: Vec<(String, String)>,
}

/// GraphQL first; any course GraphQL cannot serve falls back to REST.
pub fn work(client: &Client, course_ids: &[String]) -> Result<WorkResult> {
    let wanted: BTreeSet<&str> = course_ids.iter().map(String::as_str).collect();
    let mut result = WorkResult { work: Vec::new(), groups: BTreeMap::new(), gaps: Vec::new() };
    let mut served = BTreeSet::new();
    if crate::config::non_empty_env("CANVAS_NO_GRAPHQL").is_none() {
        // Collect into a scratch result so a failure halfway leaves nothing behind (no duplicates).
        let mut scratch = WorkResult { work: Vec::new(), groups: BTreeMap::new(), gaps: Vec::new() };
        match dashboard(client, &wanted, &mut scratch) {
            Ok(ids) => {
                served = ids;
                result.work.extend(scratch.work);
                result.groups.extend(scratch.groups);
            }
            Err(error) if matches!(error.code, Code::AuthInvalid | Code::NetworkBlocked | Code::RateLimited) => return Err(error),
            Err(_) => {}
        }
    }
    let missing: Vec<&str> = wanted.iter().copied().filter(|id| !served.contains(*id)).collect();
    let jobs: Vec<Job<'_, (String, Result<CourseWork>)>> = missing
        .iter()
        .map(|id| {
            let id = id.to_string();
            Box::new(move || (id.clone(), rest_course_work(client, &id))) as Job<'_, _>
        })
        .collect();
    for (id, outcome) in super::http::parallel(client.concurrency(), jobs) {
        match outcome {
            Ok((work, weighted, groups)) => {
                result.work.extend(work);
                result.groups.insert(id, (weighted, groups));
            }
            Err(error) if matches!(error.code, Code::AuthInvalid | Code::NetworkBlocked) => return Err(error),
            Err(error) => result.gaps.push((id, error.message)),
        }
    }
    Ok(result)
}

fn dashboard(client: &Client, wanted: &BTreeSet<&str>, out: &mut WorkResult) -> Result<BTreeSet<String>> {
    let ids: Vec<&str> = wanted.iter().copied().collect();
    let mut courses: Vec<GCourse> = Vec::new();
    for chunk in ids.chunks(ALIASES_PER_QUERY) {
        let response = client.graphql(&dashboard_query(chunk), Value::Null)?;
        let data = response.data.ok_or_else(|| Error::new(Code::Unavailable, "GraphQL returned no data"))?;
        // A course GraphQL cannot serve comes back null; it falls back to REST below.
        for value in data.as_object().into_iter().flat_map(|o| o.values()).filter(|v| !v.is_null()) {
            courses.push(serde_json::from_value(value.clone()).map_err(|e| Error::new(Code::Unavailable, format!("GraphQL shape: {e}")))?);
        }
    }
    let mut served = BTreeSet::new();
    for course in courses {
        if !wanted.contains(course.id.as_str()) {
            continue;
        }
        let (Some(mut assignments), Some(mut submissions)) = (course.assignments_connection, course.submissions_connection) else {
            continue;
        };
        let mut nodes: Vec<GAssignment> = assignments.nodes.drain(..).flatten().collect();
        let mut after = assignments.page_info.end_cursor.clone();
        let mut more = assignments.page_info.has_next_page;
        while more {
            let page: Conn<GAssignment> = page(client, ASSIGNMENT_PAGE, &course.id, after.as_deref(), "assignmentsConnection")?;
            more = page.page_info.has_next_page;
            after = page.page_info.end_cursor;
            nodes.extend(page.nodes.into_iter().flatten());
        }
        let mut subs: Vec<GSubmission> = submissions.nodes.drain(..).flatten().collect();
        let mut after = submissions.page_info.end_cursor.clone();
        let mut more = submissions.page_info.has_next_page;
        while more {
            let page: Conn<GSubmission> = page(client, SUBMISSION_PAGE, &course.id, after.as_deref(), "submissionsConnection")?;
            more = page.page_info.has_next_page;
            after = page.page_info.end_cursor;
            subs.extend(page.nodes.into_iter().flatten());
        }
        let mut by_assignment: BTreeMap<String, GSubmission> = subs.into_iter().map(|s| (s.assignment_id.clone(), s)).collect();
        for a in nodes.into_iter().filter(|a| a.published != Some(false)) {
            let sub = by_assignment.remove(&a.id).map(|s| Sub {
                state: s.state.unwrap_or_default(),
                submitted: s.submitted_at,
                graded: s.graded_at,
                score: s.score,
                grade: s.grade,
                late: s.late.unwrap_or(false),
                missing: s.missing.unwrap_or(false),
                excused: s.excused.unwrap_or(false),
                hidden: s.grade_hidden.unwrap_or(false),
                attempt: s.attempt.unwrap_or(0),
                unread_comments: s.unread_comment_count.unwrap_or(0),
            });
            let kind = if a.quiz.is_some() {
                Kind::Quiz
            } else if a.discussion.is_some() {
                Kind::Discussion
            } else {
                Kind::Assignment
            };
            out.work.push(Work {
                id: a.id,
                course: course.id.clone(),
                kind,
                title: a.name.unwrap_or_default(),
                due: a.due_at,
                lock: a.lock_at,
                unlock: a.unlock_at,
                points: a.points_possible,
                group: a.assignment_group_id,
                types: a.submission_types.unwrap_or_default(),
                omit_from_final: a.omit_from_final_grade.unwrap_or(false),
                updated: a.updated_at,
                quiz_id: a.quiz.map(|q| q.id),
                topic_id: a.discussion.map(|d| d.id),
                sub,
                done: false,
            });
        }
        let groups = course.assignment_groups_connection.map(|g| g.nodes.into_iter().flatten().map(group_from_graphql).collect()).unwrap_or_default();
        out.groups.insert(course.id.clone(), (course.apply_group_weights.unwrap_or(false), groups));
        served.insert(course.id);
    }
    Ok(served)
}

fn page<T: serde::de::DeserializeOwned>(client: &Client, query: &str, course: &str, after: Option<&str>, field: &str) -> Result<Conn<T>> {
    let response = client.graphql(query, serde_json::json!({ "id": course, "after": after }))?;
    let value = response.data.and_then(|d| d.get("course").and_then(|c| c.get(field)).cloned()).ok_or_else(|| Error::new(Code::Unavailable, "GraphQL page missing"))?;
    serde_json::from_value(value).map_err(|e| Error::new(Code::Unavailable, format!("GraphQL page shape: {e}")))
}

fn group_from_graphql(g: GGroup) -> Group {
    let rules = g.rules;
    Group { id: g.id, name: g.name.unwrap_or_default(), weight: g.group_weight.unwrap_or(0.0), drop_lowest: rules.as_ref().and_then(|r| r.drop_lowest).unwrap_or(0), drop_highest: rules.as_ref().and_then(|r| r.drop_highest).unwrap_or(0), never_drop: rules.and_then(|r| r.never_drop).unwrap_or_default().into_iter().map(|id| id.id).collect() }
}

#[derive(Deserialize)]
struct RestAssignment {
    id: Value,
    name: Option<String>,
    due_at: Option<String>,
    lock_at: Option<String>,
    unlock_at: Option<String>,
    points_possible: Option<f64>,
    #[serde(default)]
    submission_types: Vec<String>,
    assignment_group_id: Option<Value>,
    #[serde(default)]
    omit_from_final_grade: bool,
    updated_at: Option<String>,
    #[serde(default = "yes")]
    published: bool,
    quiz_id: Option<Value>,
    discussion_topic: Option<RestTopic>,
    submission: Option<RestSubmission>,
}
fn yes() -> bool {
    true
}
#[derive(Deserialize)]
struct RestTopic {
    id: Value,
}
#[derive(Deserialize)]
struct RestSubmission {
    workflow_state: Option<String>,
    submitted_at: Option<String>,
    graded_at: Option<String>,
    score: Option<f64>,
    grade: Option<String>,
    #[serde(default)]
    late: bool,
    #[serde(default)]
    missing: bool,
    #[serde(default)]
    excused: Option<bool>,
    attempt: Option<u32>,
    posted_at: Option<String>,
}
#[derive(Deserialize)]
struct RestGroup {
    id: Value,
    name: Option<String>,
    group_weight: Option<f64>,
    rules: Option<RestRules>,
}
#[derive(Deserialize)]
struct RestRules {
    drop_lowest: Option<u32>,
    drop_highest: Option<u32>,
    #[serde(default)]
    never_drop: Vec<Value>,
}

type CourseWork = (Vec<Work>, bool, Vec<Group>);

fn rest_course_work(client: &Client, course: &str) -> Result<CourseWork> {
    let query = [("include[]", "submission".to_string()), ("per_page", "100".into()), ("order_by", "due_at".into())];
    let (assignments, _) = client.get_all::<RestAssignment>(&format!("/api/v1/courses/{course}/assignments"), &query, 2000)?;
    let groups: Vec<RestGroup> = client.get_all(&format!("/api/v1/courses/{course}/assignment_groups"), &[("per_page", "100".into())], 200)?.0;
    let weighted = groups.iter().any(|g| g.group_weight.unwrap_or(0.0) > 0.0);
    let work = assignments
        .into_iter()
        .filter(|a| a.published)
        .map(|a| Work {
            id: id_text(&a.id),
            course: course.to_string(),
            kind: if a.quiz_id.is_some() {
                Kind::Quiz
            } else if a.discussion_topic.is_some() {
                Kind::Discussion
            } else {
                Kind::Assignment
            },
            title: a.name.unwrap_or_default(),
            due: a.due_at,
            lock: a.lock_at,
            unlock: a.unlock_at,
            points: a.points_possible,
            group: a.assignment_group_id.as_ref().map(id_text),
            types: a.submission_types,
            omit_from_final: a.omit_from_final_grade,
            updated: a.updated_at,
            quiz_id: a.quiz_id.as_ref().map(id_text),
            topic_id: a.discussion_topic.map(|t| id_text(&t.id)),
            sub: a.submission.map(|s| Sub { state: s.workflow_state.unwrap_or_default(), hidden: s.posted_at.is_none() && s.graded_at.is_some() && s.score.is_none(), submitted: s.submitted_at, graded: s.graded_at, score: s.score, grade: s.grade, late: s.late, missing: s.missing, excused: s.excused.unwrap_or(false), attempt: s.attempt.unwrap_or(0), unread_comments: 0 }),
            done: false,
        })
        .collect();
    let groups = groups.into_iter().map(|g| Group { id: id_text(&g.id), name: g.name.unwrap_or_default(), weight: g.group_weight.unwrap_or(0.0), drop_lowest: g.rules.as_ref().and_then(|r| r.drop_lowest).unwrap_or(0), drop_highest: g.rules.as_ref().and_then(|r| r.drop_highest).unwrap_or(0), never_drop: g.rules.map(|r| r.never_drop.iter().map(id_text).collect()).unwrap_or_default() }).collect();
    Ok((work, weighted, groups))
}

#[derive(Deserialize)]
struct RestAnnouncement {
    id: Value,
    title: Option<String>,
    posted_at: Option<String>,
    context_code: Option<String>,
    message: Option<String>,
    author: Option<RestAuthor>,
}
#[derive(Deserialize)]
struct RestAuthor {
    display_name: Option<String>,
}

pub fn announcements(client: &Client, course_ids: &[String], since_days: i64) -> Result<Vec<Announcement>> {
    let start = crate::util::now().checked_sub(jiff::SignedDuration::from_hours(24 * since_days)).unwrap_or(crate::util::now());
    let mut out = Vec::new();
    // Canvas accepts many context codes per request; chunk to keep URLs short.
    for chunk in course_ids.chunks(20) {
        let mut query: Vec<(&str, String)> = chunk.iter().map(|id| ("context_codes[]", format!("course_{id}"))).collect();
        query.push(("start_date", start.to_string()));
        query.push(("per_page", "50".into()));
        let (items, _) = client.get_all::<RestAnnouncement>("/api/v1/announcements", &query, 200)?;
        out.extend(items.into_iter().map(|a| {
            let text = a.message.as_deref().map(|html| crate::html::to_text(html).text).unwrap_or_default();
            Announcement { id: id_text(&a.id), course: a.context_code.unwrap_or_default().trim_start_matches("course_").to_string(), title: a.title.unwrap_or_default(), posted: a.posted_at, author: a.author.and_then(|x| x.display_name), text: crate::redact::scrub_string(&truncate(&text, 1500)) }
        }));
    }
    out.sort_by(|a, b| b.posted.cmp(&a.posted));
    Ok(out)
}

#[derive(Deserialize)]
struct RestPlannerItem {
    course_id: Option<Value>,
    plannable_id: Option<Value>,
    plannable_type: Option<String>,
    plannable_date: Option<String>,
    plannable: Option<Value>,
    planner_override: Option<RestOverride>,
    html_url: Option<String>,
}
#[derive(Deserialize)]
struct RestOverride {
    #[serde(default)]
    marked_complete: bool,
    #[serde(default)]
    dismissed: bool,
}

pub struct PlannerResult {
    pub etag: Option<String>,
    /// Assignment ids the student marked done.
    pub done: BTreeSet<String>,
    pub todos: Vec<Todo>,
}

/// Planner items (ETag-aware). `Ok(None)` = unchanged since `etag`.
pub fn planner(client: &Client, etag: Option<&str>) -> Result<Option<PlannerResult>> {
    let now = crate::util::now();
    let start = now.checked_sub(jiff::SignedDuration::from_hours(24 * 21)).unwrap_or(now);
    let end = now.checked_add(jiff::SignedDuration::from_hours(24 * 28)).unwrap_or(now);
    let query = [("start_date", start.to_string()), ("end_date", end.to_string()), ("per_page", "100".into())];
    let Some(first) = client.get_if_changed("/api/v1/planner/items", &query, etag)? else {
        return Ok(None);
    };
    let mut items: Vec<RestPlannerItem> = decode(&first.body)?;
    let mut next = first.next.clone();
    while let Some(url) = next.take() {
        if items.len() > 1000 {
            return Err(Error::new(Code::Unavailable, "more than 1000 planner items; the planner list is incomplete"));
        }
        let path = url::Url::parse(&url).ok().filter(|u| u.host_str() == client.base_url().host_str()).map(|u| format!("{}?{}", u.path(), u.query().unwrap_or("")));
        let Some(path) = path else { break };
        let (page_items, more) = fetch_page(client, &path)?;
        items.extend(page_items);
        next = more;
    }
    // The ETag only covers the first page; with more pages, never trust a later 304.
    let etag = if first.next.is_some() { None } else { first.etag };
    let mut result = PlannerResult { etag, done: BTreeSet::new(), todos: Vec::new() };
    for item in items {
        let kind = item.plannable_type.unwrap_or_default();
        let id = item.plannable_id.as_ref().map(id_text).unwrap_or_default();
        let marked = item.planner_override.as_ref().is_some_and(|o| o.marked_complete || o.dismissed);
        let assignment_id = item.plannable.as_ref().and_then(|p| p.get("assignment_id")).map(id_text);
        match kind.as_str() {
            "assignment" | "quiz" | "discussion_topic" if kind == "assignment" || assignment_id.is_some() => {
                if marked {
                    result.done.insert(if kind == "assignment" { id } else { assignment_id.unwrap_or(id) });
                }
            }
            _ => {
                let title = item.plannable.as_ref().and_then(|p| p.get("title").or_else(|| p.get("name"))).and_then(Value::as_str).unwrap_or("").to_string();
                let reference = match kind.as_str() {
                    "wiki_page" => item.html_url.as_deref().and_then(crate::model::Ref::from_url).map(|r| r.to_string()).unwrap_or_else(|| format!("page:{id}")),
                    "discussion_topic" => format!("d{id}"),
                    "quiz" => format!("q{id}"),
                    "announcement" => format!("n{id}"),
                    // Events and notes have no ref this tool can open.
                    _ => "-".to_string(),
                };
                result.todos.push(Todo { r#ref: reference, course: item.course_id.as_ref().map(id_text), kind: kind.replace('_', " "), title, due: item.plannable_date, done: marked });
            }
        }
    }
    Ok(Some(result))
}

fn fetch_page(client: &Client, path_and_query: &str) -> Result<(Vec<RestPlannerItem>, Option<String>)> {
    let (path, query) = path_and_query.split_once('?').unwrap_or((path_and_query, ""));
    let pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes()).into_owned().collect();
    let borrowed: Vec<(&str, String)> = pairs.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let response = client.get_if_changed(path, &borrowed, None)?.ok_or_else(|| Error::internal("unexpected 304"))?;
    Ok((decode(&response.body)?, response.next))
}

pub fn inbox_unread(client: &Client) -> Result<u32> {
    let value: Value = client.get("/api/v1/conversations/unread_count", &[])?;
    Ok(value.get("unread_count").map(id_text).and_then(|n| n.parse().ok()).unwrap_or(0))
}

pub fn id_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

pub fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut cut: String = text.chars().take(max).collect();
    cut.push('…');
    cut
}
