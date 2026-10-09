use crate::canvas::submission_has_evidence;
use crate::model::EntityRef;
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
#[derive(Clone, Debug, Serialize)]
pub struct AssignmentTask {
    pub schema_version: &'static str,
    pub identity: TaskIdentity,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rubric: Option<Value>,
    pub dates: TaskDates,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<f64>,
    pub state: TaskState,
    pub readiness: TaskReadiness,
    pub integrity: IntegrityMode,
    pub route: TaskRoute,
    pub resources: Vec<TaskResource>,
    pub module_placement: Vec<Value>,
    pub coverage: TaskCoverage,
    pub source_fingerprint: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct TaskIdentity {
    pub reference: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub course_id: Option<String>,
    pub title: String,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct TaskDates {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unlock_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub close_at: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct TaskState {
    pub workflow: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempt: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
    pub feedback_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub late: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub excused: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can_submit: Option<bool>,
    pub submission_evidence: EvidenceState,
}
#[derive(Clone, Debug, Serialize)]
pub struct TaskReadiness {
    pub submission_types: Vec<String>,
    pub allowed_extensions: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allowed_attempts: Option<i64>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrityMode {
    DraftOnly,
    StudyHelpOnly,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteMode {
    AssessmentHelp,
    ExternalTemplate,
    FillPdf,
    FillDocx,
    Slides,
    Sheet,
    CanvasText,
    Url,
    LocalDocument,
    Handwritten,
    Unknown,
}
#[derive(Clone, Debug, Serialize)]
pub struct TaskRoute {
    pub mode: RouteMode,
    pub requires_browser: bool,
    pub requires_download: bool,
    pub accepted_formats: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended_format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_tool: Option<ExternalTool>,
    pub missing_inputs: Vec<String>,
    pub evidence: Vec<String>,
    pub next_action: &'static str,
    pub submission_boundary: IntegrityMode,
}
#[derive(Clone, Debug, Serialize)]
pub struct ExternalTool {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    pub launch_reference: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct TaskResource {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    pub source: &'static str,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceState {
    Included,
    BrowserRequired,
    Unavailable,
}
#[derive(Clone, Debug, Serialize)]
pub struct TaskCoverage {
    pub instructions: EvidenceState,
    pub submission: EvidenceState,
    pub resources: EvidenceState,
    pub module_placement: EvidenceState,
    pub complete: bool,
}
pub fn compile(value: &Value, resolved: &EntityRef, placement: Option<Vec<Value>>) -> AssignmentTask {
    let object = value.as_object();
    let submission = object.and_then(|o| o.get("submission"));
    let types = strings(object.and_then(|o| o.get("submission_types")));
    let extensions = strings(object.and_then(|o| o.get("allowed_extensions"))).into_iter().map(|value| value.trim_start_matches('.').to_ascii_lowercase()).collect::<Vec<_>>();
    let instructions = text(object.and_then(|o| o.get("description")));
    let mut resources = object.and_then(|o| o.get("attachments")).and_then(Value::as_array).into_iter().flatten().map(resource).collect::<Vec<_>>();
    // Canvas assignments have no attachments field; teachers link files in the instructions instead.
    if resources.is_empty() {
        resources = linked_files(object.and_then(|o| o.get("related_links")));
    }
    let submission_evidence = if submission_has_evidence(submission) { EvidenceState::Included } else { EvidenceState::Unavailable };
    let integrity = if types.iter().any(|value| value == "online_quiz") || object.is_some_and(|object| object.get("is_quiz_assignment").and_then(Value::as_bool) == Some(true) || object.get("quiz_id").is_some_and(|value| !value.is_null())) { IntegrityMode::StudyHelpOnly } else { IntegrityMode::DraftOnly };
    let route = route(object, &types, &extensions, &resources, instructions.is_some(), integrity, resolved);
    let instruction_coverage = if instructions.is_some() {
        EvidenceState::Included
    } else if route.requires_browser {
        EvidenceState::BrowserRequired
    } else {
        EvidenceState::Unavailable
    };
    let resource_coverage = if !resources.is_empty() || !types.iter().any(|value| value == "online_upload") || object.is_some_and(|o| o.contains_key("attachments")) { EvidenceState::Included } else { EvidenceState::Unavailable };
    let (module_placement, placement_coverage) = placement.map(|items| (items, EvidenceState::Included)).unwrap_or_else(|| (Vec::new(), EvidenceState::Unavailable));
    let complete = ![instruction_coverage, submission_evidence, resource_coverage, placement_coverage].contains(&EvidenceState::Unavailable) && route.mode != RouteMode::Unknown;
    let mut task = AssignmentTask {
        schema_version: "canvas.assignment-task.v1",
        identity: TaskIdentity { reference: resolved.key(), id: resolved.id.clone(), course_id: resolved.course_id.clone(), title: text(object.and_then(|o| o.get("name"))).or_else(|| text(object.and_then(|o| o.get("title")))).unwrap_or_else(|| resolved.title.clone()) },
        instructions,
        rubric: object.and_then(|o| o.get("rubric")).filter(|value| !value.is_null()).cloned(),
        dates: TaskDates { due_at: owned(object, "due_at"), unlock_at: owned(object, "unlock_at"), lock_at: owned(object, "lock_at"), close_at: owned(object, "close_at") },
        points: object.and_then(|o| o.get("points_possible")).and_then(Value::as_f64),
        state: TaskState {
            workflow: submission.and_then(|value| value.get("workflow_state").or_else(|| value.get("status"))).and_then(Value::as_str).map(|value| if value == "pending" { "pending_review" } else { value }).unwrap_or("unknown").into(),
            attempt: submission.and_then(|value| value.get("attempt")).and_then(Value::as_i64),
            score: submission.and_then(|value| value.get("score")).and_then(Value::as_f64),
            grade: text(submission.and_then(|value| value.get("grade"))),
            feedback_available: submission.and_then(|value| value.get("submission_comments")).and_then(Value::as_array).is_some_and(|comments| !comments.is_empty()),
            missing: boolean(object, submission, "missing"),
            late: boolean(object, submission, "late"),
            excused: boolean(object, submission, "excused"),
            locked: object.and_then(|o| o.get("locked_for_user").or_else(|| o.get("locked"))).and_then(Value::as_bool),
            can_submit: object.and_then(|o| o.get("can_submit")).and_then(Value::as_bool),
            submission_evidence,
        },
        readiness: TaskReadiness { submission_types: types, allowed_extensions: extensions, allowed_attempts: object.and_then(|o| o.get("allowed_attempts")).and_then(Value::as_i64) },
        integrity,
        route,
        resources,
        module_placement,
        coverage: TaskCoverage { instructions: instruction_coverage, submission: submission_evidence, resources: resource_coverage, module_placement: placement_coverage, complete },
        source_fingerprint: String::new(),
    };
    task.source_fingerprint = format!("{:x}", Sha256::digest(serde_json::to_vec(&task).unwrap_or_default()));
    task
}
fn route(object: Option<&serde_json::Map<String, Value>>, types: &[String], extensions: &[String], resources: &[TaskResource], has_instructions: bool, integrity: IntegrityMode, resolved: &EntityRef) -> TaskRoute {
    let has = |kind: &str| types.iter().any(|value| value == kind);
    let attachment_modes = resources.iter().filter_map(|resource| extension(&resource.name)).map(mode_for_extension).collect::<BTreeSet<_>>();
    let mode = if integrity == IntegrityMode::StudyHelpOnly {
        RouteMode::AssessmentHelp
    } else if has("external_tool") {
        RouteMode::ExternalTemplate
    } else if has("online_text_entry") || has("discussion_topic") {
        // A graded discussion's deliverable is a text post (made with op=reply on the discussion).
        RouteMode::CanvasText
    } else if has("online_url") {
        RouteMode::Url
    } else if has("on_paper") || has("none") {
        RouteMode::Handwritten
    } else if attachment_modes.len() == 1 {
        *attachment_modes.first().expect("one attachment mode")
    } else if !resources.is_empty() || has("online_upload") {
        RouteMode::LocalDocument
    } else {
        RouteMode::Unknown
    };
    let provider = object.and_then(|o| o.get("external_tool_tag_attributes")).and_then(Value::as_object).and_then(|o| o.get("display_name").or_else(|| o.get("title"))).and_then(Value::as_str).map(str::to_string);
    let mut missing_inputs = Vec::new();
    if !has_instructions {
        missing_inputs.push(if has("external_tool") { "external_instructions" } else { "instructions" }.into());
    }
    if mode == RouteMode::Unknown {
        missing_inputs.push("deliverable_type".into());
    }
    if has("online_upload") && extensions.is_empty() && resources.is_empty() {
        missing_inputs.push("accepted_format".into());
    }
    let recommended_format = resources.iter().find_map(|resource| extension(&resource.name)).or_else(|| extensions.first().cloned()).or_else(|| match mode {
        RouteMode::CanvasText | RouteMode::Handwritten => Some("text".into()),
        RouteMode::Url => Some("url".into()),
        _ => None,
    });
    let next_action = match mode {
        RouteMode::AssessmentHelp => "Offer explanation or study help; do not complete the assessment.",
        RouteMode::ExternalTemplate => "Open the exact Canvas assignment in the authenticated browser and acquire its external instructions or template.",
        RouteMode::FillPdf | RouteMode::FillDocx | RouteMode::Slides | RouteMode::Sheet => "Acquire the original attachment, preserve it, and prepare a uniquely named draft copy.",
        RouteMode::CanvasText => "Draft the exact text response for user review.",
        RouteMode::Url => "Prepare and verify the URL deliverable without submitting it.",
        RouteMode::LocalDocument => "Create a draft in an accepted format and verify it before handoff.",
        RouteMode::Handwritten => "Prepare concise copy-ready answers for the paper assignment.",
        RouteMode::Unknown => "Resolve the missing instructions or deliverable type before drafting.",
    };
    TaskRoute {
        mode,
        requires_browser: has("external_tool"),
        requires_download: !resources.is_empty(),
        accepted_formats: extensions.to_vec(),
        recommended_format,
        external_tool: has("external_tool").then(|| ExternalTool { provider, launch_reference: resolved.key() }),
        missing_inputs,
        evidence: types.iter().map(|value| format!("submission_type:{value}")).chain((!resources.is_empty()).then(|| "canvas_attachments".into())).collect(),
        next_action,
        submission_boundary: integrity,
    }
}
fn resource(value: &Value) -> TaskResource {
    let name = ["display_name", "filename", "name"].into_iter().find_map(|key| value.get(key).and_then(Value::as_str)).unwrap_or("Canvas attachment").to_string();
    TaskResource { reference: value.get("id").and_then(id).map(|id| format!("file:{id}")), name, media_type: value.get("content-type").or_else(|| value.get("content_type")).and_then(Value::as_str).map(str::to_string), bytes: value.get("size").and_then(Value::as_u64), source: "canvas_attachment" }
}
/// Canvas files linked from the instructions, as stable `file:<id>` references (never download URLs).
fn linked_files(links: Option<&Value>) -> Vec<TaskResource> {
    let mut seen = BTreeSet::new();
    links
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|link| {
            let id = ["api_endpoint", "url"].into_iter().filter_map(|key| link.get(key).and_then(Value::as_str)).find_map(file_id_from_link)?;
            if !seen.insert(id.clone()) {
                return None;
            }
            let name = link.get("label").and_then(Value::as_str).map(str::trim).filter(|label| !label.is_empty()).unwrap_or("Linked Canvas file").to_string();
            let media_type = extension(&name).and_then(|extension| mime_guess::from_ext(&extension).first()).map(|mime| mime.essence_str().to_string());
            Some(TaskResource { reference: Some(format!("file:{id}")), name, media_type, bytes: None, source: "instruction_link" })
        })
        .collect()
}
/// The numeric file ID in `/files/<id>` or `/api/v1/files/<id>` style links.
fn file_id_from_link(link: &str) -> Option<String> {
    let path = link.split(['?', '#']).next().unwrap_or(link);
    let mut segments = path.split('/');
    segments.by_ref().find(|segment| *segment == "files")?;
    segments.next().filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())).map(str::to_string)
}
fn mode_for_extension(extension: String) -> RouteMode {
    match extension.as_str() {
        "pdf" => RouteMode::FillPdf,
        "doc" | "docx" | "odt" | "rtf" => RouteMode::FillDocx,
        "ppt" | "pptx" | "odp" => RouteMode::Slides,
        "xls" | "xlsx" | "ods" | "csv" => RouteMode::Sheet,
        _ => RouteMode::LocalDocument,
    }
}
fn extension(name: &str) -> Option<String> {
    name.rsplit_once('.').map(|(_, value)| value.to_ascii_lowercase()).filter(|value| !value.is_empty())
}
fn text(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::trim).filter(|value| !value.is_empty()).map(str::to_string)
}
fn strings(value: Option<&Value>) -> Vec<String> {
    value.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect()
}
fn owned(object: Option<&serde_json::Map<String, Value>>, key: &str) -> Option<String> {
    object.and_then(|object| object.get(key)).and_then(Value::as_str).map(str::to_string)
}
fn boolean(object: Option<&serde_json::Map<String, Value>>, submission: Option<&Value>, key: &str) -> Option<bool> {
    let top = object.and_then(|object| object.get(key)).and_then(Value::as_bool);
    let nested = submission.and_then(|value| value.get(key)).and_then(Value::as_bool);
    match (top, nested) {
        (Some(left), Some(right)) => Some(left || right),
        (value, None) | (None, value) => value,
    }
}
fn id(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string).or_else(|| value.as_u64().map(|value| value.to_string()))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graded_discussions_route_to_a_text_draft() {
        let resolved = EntityRef { kind: "assignment".into(), id: "6".into(), course_id: Some("1".into()), title: "Week 3 discussion".into(), endpoint: "/api/v1/courses/1/assignments/6".into() };
        let task = compile(&serde_json::json!({"id":"6","name":"Week 3 discussion","description":"Reply to two classmates.","submission_types":["discussion_topic"]}), &resolved, None);
        assert_eq!(task.route.mode, RouteMode::CanvasText);
    }
    #[test]
    fn files_linked_in_instructions_become_stable_resources() {
        let html = r#"<p>Fill in the <a href="/courses/1/files/77/download?verifier=secret" data-api-endpoint="/api/v1/courses/1/files/77">Lab worksheet.pdf</a> and read <a href="https://example.com/article">this</a>.</p>"#;
        let value = crate::render::normalize_value(serde_json::json!({"id":"5","name":"Lab","description":html,"submission_types":["online_upload"]}));
        assert!(!value.to_string().contains("verifier=secret"));
        let resolved = EntityRef { kind: "assignment".into(), id: "5".into(), course_id: Some("1".into()), title: "Lab".into(), endpoint: "/api/v1/courses/1/assignments/5".into() };
        let task = compile(&value, &resolved, None);
        assert_eq!(task.resources.len(), 1);
        assert_eq!(task.resources[0].reference.as_deref(), Some("file:77"));
        assert_eq!(task.resources[0].media_type.as_deref(), Some("application/pdf"));
        assert_eq!(task.route.mode, RouteMode::FillPdf, "a linked worksheet now drives the deliverable route");
    }
    use serde_json::json;
    fn target() -> EntityRef {
        EntityRef { kind: "assignment".into(), id: "2".into(), course_id: Some("1".into()), title: "fallback".into(), endpoint: "/api/v1/courses/1/assignments/2".into() }
    }
    #[test]
    fn external_tool_requires_browser_without_claiming_instructions() {
        let task = compile(&json!({"name":"Reflection","description":"","submission_types":["external_tool"],"submission":{"workflow_state":"unsubmitted"}}), &target(), Some(Vec::new()));
        assert_eq!(task.route.mode, RouteMode::ExternalTemplate);
        assert!(task.route.requires_browser);
        assert_eq!(task.coverage.instructions, EvidenceState::BrowserRequired);
        assert_eq!(task.route.missing_inputs, ["external_instructions"]);
    }
    #[test]
    fn attached_pdf_beats_generic_upload() {
        let task = compile(&json!({"name":"Worksheet","description":"Complete it.","submission_types":["online_upload"],"attachments":[{"id":"9","filename":"worksheet.pdf","size":12}],"submission":{"workflow_state":"unsubmitted"}}), &target(), Some(Vec::new()));
        assert_eq!(task.route.mode, RouteMode::FillPdf);
        assert_eq!(task.resources[0].reference.as_deref(), Some("file:9"));
        assert_eq!(task.route.recommended_format.as_deref(), Some("pdf"));
    }
    #[test]
    fn quiz_stops_at_study_help() {
        let task = compile(&json!({"name":"Quiz","description":"Review chapter 2.","submission_types":["online_quiz"],"submission":{}}), &target(), Some(Vec::new()));
        assert_eq!(task.integrity, IntegrityMode::StudyHelpOnly);
        assert_eq!(task.route.mode, RouteMode::AssessmentHelp);
        assert_eq!(task.state.submission_evidence, EvidenceState::Unavailable);
    }
    #[test]
    fn external_new_quiz_stops_at_study_help() {
        let task = compile(&json!({"name":"Unit test","submission_types":["external_tool"],"is_quiz_assignment":true,"submission":{}}), &target(), Some(Vec::new()));
        assert_eq!(task.integrity, IntegrityMode::StudyHelpOnly);
        assert_eq!(task.route.mode, RouteMode::AssessmentHelp);
    }
    #[test]
    fn upload_without_format_names_the_missing_input() {
        let task = compile(&json!({"name":"Report","description":"Write a report.","submission_types":["online_upload"],"submission":{"workflow_state":"unsubmitted"}}), &target(), Some(Vec::new()));
        assert_eq!(task.route.mode, RouteMode::LocalDocument);
        assert!(task.route.missing_inputs.contains(&"accepted_format".into()));
    }
    #[test]
    fn submission_truth_beats_a_false_assignment_summary() {
        let task = compile(&json!({"name":"Late work","missing":false,"submission_types":["online_text_entry"],"submission":{"missing":true,"workflow_state":"unsubmitted"}}), &target(), Some(Vec::new()));
        assert_eq!(task.state.missing, Some(true));
    }
    #[test]
    fn reference_pdf_does_not_override_text_entry() {
        let task = compile(&json!({"name":"Response","description":"Write in Canvas.","submission_types":["online_text_entry"],"attachments":[{"id":"9","filename":"reading.pdf"}],"submission":{"workflow_state":"unsubmitted"}}), &target(), None);
        assert_eq!(task.route.mode, RouteMode::CanvasText);
        assert_eq!(task.coverage.module_placement, EvidenceState::Unavailable);
    }
}
