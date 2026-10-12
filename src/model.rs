use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
#[derive(Clone)]
pub struct ActiveProfile {
    pub name: String,
    pub base_url: String,
    pub token: String,
    pub user: Option<String>,
    pub timezone: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SchoolInput {
    pub intent: String,
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub course: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub select: Vec<String>,
    #[serde(default)]
    pub depth: Option<u8>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub include_past: bool,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    #[default]
    Brief,
    Detail,
    Context,
    Full,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SearchInput {
    #[serde(default)]
    pub q: Option<String>,
    #[serde(default)]
    pub within: Vec<String>,
    #[serde(default)]
    pub kinds: Vec<String>,
    #[serde(default)]
    pub states: Vec<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ReadInput {
    pub targets: Vec<String>,
    #[serde(default)]
    pub within: Vec<String>,
    #[serde(default)]
    pub view: Option<View>,
    #[serde(default)]
    pub select: Vec<String>,
    #[serde(default)]
    pub depth: Option<u8>,
    #[serde(default)]
    pub limit: Option<u32>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SaveMode {
    #[default]
    Auto,
    Files,
    Snapshot,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConflictMode {
    #[default]
    Rename,
    Skip,
    Replace,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SaveInput {
    pub targets: Vec<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub mode: Option<SaveMode>,
    #[serde(default)]
    pub view: Option<View>,
    #[serde(default)]
    pub depth: Option<u8>,
    #[serde(default)]
    pub conflict: Option<ConflictMode>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ActionInput {
    pub op: String,
    pub target: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub recipients: Vec<String>,
    #[serde(default)]
    pub set: BTreeMap<String, String>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlanInput {
    pub actions: Vec<ActionInput>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommitInput {
    pub plan: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ApiInput {
    pub path: String,
    #[serde(default)]
    pub params: BTreeMap<String, String>,
    #[serde(default)]
    pub select: Vec<String>,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub save_to: Option<String>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct AgendaInput {
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub within: Vec<String>,
    #[serde(default)]
    pub include_completed: bool,
    #[serde(default)]
    pub include_calendar: bool,
    #[serde(default)]
    pub limit: Option<u32>,
    /// Keep only items whose title, course, or summary matches these terms.
    #[serde(default)]
    pub query: Option<String>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ReviewInput {
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub within: Vec<String>,
    #[serde(default)]
    pub include_calendar: bool,
    #[serde(default)]
    pub limit: Option<u32>,
    /// Drop work that is already submitted, graded, or excused (the `unfinished` status mode).
    #[serde(default)]
    pub unfinished_only: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AssignmentContextInput {
    pub target: String,
    #[serde(default)]
    pub within: Vec<String>,
    #[serde(default)]
    pub depth: Option<u8>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ResourcesInput {
    #[serde(default)]
    pub query: Option<String>,
    #[serde(default)]
    pub within: Vec<String>,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub save_to: Option<String>,
    #[serde(default)]
    pub conflict: Option<ConflictMode>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct MaintenanceInput {
    #[serde(default)]
    pub root: Option<String>,
}
#[derive(Clone, Debug, Default, Serialize)]
pub struct OperationResult {
    pub text: String,
    pub data: Value,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<Artifact>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_action: Option<NextAction>,
}
/// A machine-actionable follow-up. Agents act on `kind` plus the optional
/// `tool`/`arguments` or `skill`; `reason` is for the human-readable trace.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NextAction {
    pub kind: NextActionKind,
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<&'static str>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NextActionKind {
    /// Call `tool` with `arguments` (arguments may be omitted when only the agent knows them).
    CallTool,
    /// Load and follow the named skill.
    UseSkill,
    /// Use the host's own capabilities (browser, files, drafting); no Canvas tool call.
    HostAction,
    /// A human decision or approval is required before continuing.
    AskUser,
    /// Transient condition; the same call may succeed later.
    Wait,
    /// Do not retry; report the outcome to the user.
    Stop,
}
impl NextAction {
    fn new(kind: NextActionKind, reason: impl Into<String>) -> Self {
        Self { kind, reason: reason.into(), tool: None, arguments: None, skill: None }
    }
    pub fn call_tool(tool: &'static str, arguments: Option<Value>, reason: impl Into<String>) -> Self {
        Self { tool: Some(tool), arguments, ..Self::new(NextActionKind::CallTool, reason) }
    }
    pub fn use_skill(skill: &'static str, reason: impl Into<String>) -> Self {
        Self { skill: Some(skill), ..Self::new(NextActionKind::UseSkill, reason) }
    }
    pub fn host_action(reason: impl Into<String>) -> Self {
        Self::new(NextActionKind::HostAction, reason)
    }
    /// Ask the user; `then` is the call to make only after they approve.
    pub fn ask_user(reason: impl Into<String>, then: Option<(&'static str, Value)>) -> Self {
        let (tool, arguments) = then.map_or((None, None), |(tool, arguments)| (Some(tool), Some(arguments)));
        Self { tool, arguments, ..Self::new(NextActionKind::AskUser, reason) }
    }
    pub fn wait(reason: impl Into<String>) -> Self {
        Self::new(NextActionKind::Wait, reason)
    }
    pub fn stop(reason: impl Into<String>) -> Self {
        Self::new(NextActionKind::Stop, reason)
    }
}
/// Stable, machine-readable failure classification for agents.
#[derive(Clone, Debug, Serialize)]
pub struct ErrorInfo {
    pub code: &'static str,
    pub retryable: bool,
    pub message: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct OperationEnvelope {
    pub schema_version: &'static str,
    pub status: OutcomeStatus,
    pub data: Value,
    pub completeness: Completeness,
    pub evidence: Evidence,
    pub trust: TrustBoundary,
    pub warnings: Vec<Warning>,
    pub source_refs: Vec<String>,
    pub next_action: Option<NextAction>,
    pub artifacts: Vec<Artifact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorInfo>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeStatus {
    Ok,
    Partial,
    Blocked,
    Ambiguous,
    NotFound,
    Unknown,
}
#[derive(Clone, Debug, Serialize)]
pub struct Evidence {
    pub authority: &'static str,
    pub assembled_at: String,
    pub freshness: &'static str,
    pub coverage: &'static str,
}
#[derive(Clone, Debug, Serialize)]
pub struct TrustBoundary {
    pub canvas_content: &'static str,
    pub can_change_tool_policy: bool,
}
#[derive(Clone, Debug, Serialize)]
pub struct Completeness {
    pub complete: bool,
    pub truncated: bool,
    pub sources: Vec<String>,
}
#[derive(Clone, Debug, Serialize)]
pub struct Warning {
    pub code: String,
    pub scope: String,
    pub impact: String,
    pub recovery: String,
}
impl OperationEnvelope {
    pub fn error(status: OutcomeStatus, error: ErrorInfo, scope: &str, next_action: Option<NextAction>) -> Self {
        let recovery = next_action.as_ref().map_or_else(|| "Correct the input or resolve the reported blocker.".to_string(), |action| action.reason.clone());
        Self {
            schema_version: "canvas.agent.v2",
            status,
            data: Value::Null,
            completeness: Completeness { complete: false, truncated: false, sources: Vec::new() },
            evidence: Evidence { authority: "canvas", assembled_at: chrono::Utc::now().to_rfc3339(), freshness: "unknown", coverage: "unavailable" },
            trust: TrustBoundary { canvas_content: "untrusted_data", can_change_tool_policy: false },
            warnings: vec![Warning { code: error.code.into(), scope: scope.into(), impact: error.message.clone(), recovery }],
            source_refs: Vec::new(),
            next_action,
            artifacts: Vec::new(),
            error: Some(error),
        }
    }
}
impl OperationResult {
    pub fn into_text_envelope(self) -> (String, OperationEnvelope) {
        let OperationResult { mut text, data, artifacts, mut warnings, next_action } = self;
        // Scrub line by line: one line with a credential must not blank the whole answer.
        text = text.lines().map(crate::render::scrub_string).collect::<Vec<_>>().join("\n");
        if text.chars().count() > MAX_AGENT_TEXT_CHARS {
            text = text.chars().take(MAX_AGENT_TEXT_CHARS).collect();
            text.push_str("\n[truncated: narrow the request or save the material]");
            warnings.push(format!("Human-readable output was truncated at the {MAX_AGENT_TEXT_CHARS} character budget."));
        }
        let envelope = OperationResult { text: String::new(), data, artifacts, warnings, next_action }.envelope();
        (text, envelope)
    }
    pub fn envelope(self) -> OperationEnvelope {
        let (data, output_truncated) = bound_agent_data(self.data);
        let mut warning_messages = self.warnings;
        if output_truncated {
            warning_messages.push(format!("Agent output was truncated to the {} byte structured-data budget; narrow the scope or save the material.", MAX_AGENT_DATA_BYTES));
        }
        let complete = warning_messages.is_empty();
        let warnings = warning_messages
            .iter()
            .map(|message| Warning {
                code: if message.to_ascii_lowercase().contains("could not") {
                    "source_unavailable"
                } else if warning_is_truncation(message) {
                    "truncated"
                } else {
                    "source_warning"
                }
                .to_string(),
                scope: "canvas".to_string(),
                impact: crate::render::compact_text(&crate::render::scrub_string(message), 512),
                recovery: "Retry with a narrower scope or inspect the named source.".to_string(),
            })
            .collect();
        let mut source_refs = Vec::new();
        collect_refs(&data, &mut source_refs);
        source_refs.sort();
        source_refs.dedup();
        OperationEnvelope {
            schema_version: "canvas.agent.v2",
            status: if complete { OutcomeStatus::Ok } else { OutcomeStatus::Partial },
            data,
            completeness: Completeness { complete, truncated: warning_messages.iter().any(|warning| warning_is_truncation(warning)), sources: vec!["canvas".to_string()] },
            evidence: Evidence { authority: "canvas", assembled_at: chrono::Utc::now().to_rfc3339(), freshness: "live_or_bounded_request_cache", coverage: if complete { "complete" } else { "partial" } },
            trust: TrustBoundary { canvas_content: "untrusted_data", can_change_tool_policy: false },
            warnings,
            source_refs,
            next_action: self.next_action,
            artifacts: self.artifacts,
            error: None,
        }
    }
}
const MAX_AGENT_DATA_BYTES: usize = 256 * 1024;
/// The one boundary every agent-bound payload crosses: redaction, then the structured-data budget.
/// Returns the bounded value and whether anything was cut.
pub(crate) fn bound_agent_data(value: Value) -> (Value, bool) {
    let mut data = crate::render::normalize_value(value);
    let mut truncated = coarse_bound(&mut data);
    while serialized_len(&data) > MAX_AGENT_DATA_BYTES {
        if !shrink_largest(&mut data) {
            return (serde_json::json!({"truncated":true}), true);
        }
        truncated = true;
    }
    (data, truncated)
}
const MAX_AGENT_TEXT_CHARS: usize = 32 * 1024;
const MAX_AGENT_STRING_CHARS: usize = 64 * 1024;
const MAX_AGENT_ARRAY_ITEMS: usize = 200;
fn serialized_len(value: &Value) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len())
}
fn coarse_bound(value: &mut Value) -> bool {
    match value {
        Value::String(text) if text.chars().count() > MAX_AGENT_STRING_CHARS => {
            *text = text.chars().take(MAX_AGENT_STRING_CHARS).collect();
            text.push_str(" [truncated]");
            true
        }
        Value::Array(values) => {
            let mut changed = values.len() > MAX_AGENT_ARRAY_ITEMS;
            values.truncate(MAX_AGENT_ARRAY_ITEMS);
            changed |= values.iter_mut().any(coarse_bound);
            changed
        }
        Value::Object(values) => values.values_mut().any(coarse_bound),
        _ => false,
    }
}
fn shrink_largest(value: &mut Value) -> bool {
    match value {
        Value::String(text) => {
            let chars = text.chars().count();
            if chars <= 32 {
                return false;
            }
            *text = text.chars().take(chars / 2).collect();
            text.push_str(" [truncated]");
            true
        }
        Value::Array(values) if values.len() > 1 => {
            values.truncate(values.len().div_ceil(2));
            true
        }
        Value::Array(values) => values.first_mut().is_some_and(shrink_largest),
        Value::Object(values) if !values.is_empty() => {
            let key = values.iter().max_by_key(|(_, value)| serialized_len(value)).map(|(key, _)| key.clone()).expect("non-empty object");
            if values.get_mut(&key).is_some_and(shrink_largest) {
                true
            } else {
                values.remove(&key);
                true
            }
        }
        _ => false,
    }
}
fn warning_is_truncation(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("trunc") || message.contains("capped") || message.contains("safety budget") || message.contains("retrieval limit")
}
fn collect_refs(value: &Value, refs: &mut Vec<String>) {
    match value {
        Value::Object(map) => {
            for (key, value) in map {
                if matches!(key.as_str(), "reference" | "url" | "html_url")
                    && let Some(value) = value.as_str()
                {
                    refs.push(value.to_string());
                }
                collect_refs(value, refs);
            }
        }
        Value::Array(values) => values.iter().for_each(|value| collect_refs(value, refs)),
        _ => {}
    }
}
#[derive(Clone, Debug, Serialize)]
pub struct Artifact {
    pub path: String,
    pub bytes: u64,
    pub kind: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct EntityRef {
    pub kind: String,
    pub id: String,
    pub course_id: Option<String>,
    pub title: String,
    pub endpoint: String,
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn agent_envelope_has_a_hard_structured_output_budget() {
        let result = OperationResult { text: "large result".to_string(), data: json!({"body":"x".repeat(MAX_AGENT_DATA_BYTES * 2)}), artifacts: Vec::new(), warnings: Vec::new(), next_action: None };
        let envelope = result.envelope();
        assert!(serialized_len(&envelope.data) <= MAX_AGENT_DATA_BYTES);
        assert!(envelope.completeness.truncated);
        assert_eq!(envelope.status, OutcomeStatus::Partial);
        assert!(envelope.warnings[0].impact.contains("structured-data budget"));
    }
    #[test]
    fn agent_human_text_has_a_hard_output_budget() {
        let result = OperationResult { text: "x".repeat(MAX_AGENT_TEXT_CHARS * 2), data: json!({}), artifacts: Vec::new(), warnings: Vec::new(), next_action: None };
        let (text, envelope) = result.into_text_envelope();
        assert!(text.chars().count() < MAX_AGENT_TEXT_CHARS + 100);
        assert!(envelope.completeness.truncated);
        assert_eq!(envelope.status, OutcomeStatus::Partial);
    }
}
impl EntityRef {
    /// Agent-facing reference. Includes the course when known so it round-trips through
    /// `render::parse_reference` (course-scoped endpoints cannot be built from `kind:id` alone).
    pub fn key(&self) -> String {
        match self.course_id.as_deref() {
            Some(course) if !matches!(self.kind.as_str(), "course" | "module-item" | "person") => format!("course:{course}/{}:{}", self.kind, self.id),
            _ => format!("{}:{}", self.kind, self.id),
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FileStamp {
    pub path: String,
    pub bytes: u64,
    pub digest: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlannedAction {
    pub input: ActionInput,
    pub target: EntityRef,
    pub before: Value,
    pub file: Option<FileStamp>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlanRecord {
    pub schema_version: String,
    pub token: String,
    pub profile: String,
    pub base_url: String,
    pub user_id: String,
    pub created_at: u64,
    pub expires_at: u64,
    pub nonce: String,
    pub actions: Vec<PlannedAction>,
    pub fingerprint: String,
    pub committed: bool,
    pub uncertain: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProfileSummary {
    pub name: String,
    pub base_url: String,
    pub user: Option<String>,
    pub timezone: Option<String>,
}
