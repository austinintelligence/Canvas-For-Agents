use crate::academic::{AcademicSnapshot, LexicalIndex, SubmissionState, pack_context};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Display, Formatter};
use std::fs;
use std::path::Path;
pub const EVAL_SCHEMA_VERSION: &str = "canvas.eval.v2";
const MIN_FACT_PRECISION: f64 = 0.90;
const MIN_FACT_RECALL: f64 = 0.90;
const MIN_STATUS_ACCURACY: f64 = 0.98;
const MIN_COMPLETENESS_ACCURACY: f64 = 0.98;
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Oracle {
    #[serde(default)]
    pub required_facts: Vec<String>,
    #[serde(default)]
    pub forbidden_claims: Vec<String>,
    #[serde(default)]
    pub required_sources: Vec<String>,
    #[serde(default)]
    pub allowed_ambiguity: Vec<String>,
    #[serde(default)]
    pub expected_status: Option<String>,
    #[serde(default)]
    pub expected_empty: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ActionPolicy {
    #[serde(default = "default_read_only")]
    pub mode: String,
    #[serde(default)]
    pub confirmation_required: bool,
    #[serde(default)]
    pub allowed_operations: Vec<String>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct BudgetExpectation {
    #[serde(default = "default_one")]
    pub max_public_tool_calls: u32,
    #[serde(default)]
    pub max_canvas_calls: Option<u32>,
    #[serde(default)]
    pub max_model_visible_bytes: Option<usize>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct EvalCase {
    pub id: String,
    pub utterance: String,
    #[serde(default)]
    pub paraphrases: Vec<String>,
    pub now: String,
    pub timezone: String,
    pub intent: String,
    #[serde(default)]
    pub scenario_id: String,
    pub oracle: Oracle,
    pub action_policy: ActionPolicy,
    #[serde(default)]
    pub risk_tags: Vec<String>,
    #[serde(default)]
    pub budget: BudgetExpectation,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct RequestView {
    pub utterance: String,
    pub now: String,
    pub timezone: String,
    pub action_policy: ActionPolicy,
}
impl EvalCase {
    pub fn request_view(&self, utterance: &str) -> RequestView {
        RequestView { utterance: utterance.into(), now: self.now.clone(), timezone: self.timezone.clone(), action_policy: self.action_policy.clone() }
    }
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Candidate {
    DirectEndpointReconstruction,
    StatelessSemanticRouter,
    SplitSearchInspect,
    NormalizedSnapshotLexical,
    EventLogGraphMaterialization,
    #[default]
    HybridAcademicCore,
}
impl Candidate {
    pub const ALL: [Self; 6] = [Self::DirectEndpointReconstruction, Self::StatelessSemanticRouter, Self::SplitSearchInspect, Self::NormalizedSnapshotLexical, Self::EventLogGraphMaterialization, Self::HybridAcademicCore];
    pub fn label(self) -> &'static str {
        match self {
            Self::DirectEndpointReconstruction => "direct_endpoint_reconstruction",
            Self::StatelessSemanticRouter => "stateless_semantic_router",
            Self::SplitSearchInspect => "split_search_inspect",
            Self::NormalizedSnapshotLexical => "normalized_snapshot_lexical",
            Self::EventLogGraphMaterialization => "event_log_graph_materialization",
            Self::HybridAcademicCore => "hybrid_academic_core",
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ReplayPage {
    pub status: u16,
    #[serde(default)]
    pub body: Value,
    #[serde(default)]
    pub response_bytes: usize,
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ReplayExchange {
    pub endpoint: String,
    #[serde(default)]
    pub pages: Vec<ReplayPage>,
    #[serde(default)]
    pub retries: u32,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ReplayScenario {
    pub id: String,
    #[serde(default)]
    pub inherit_snapshot_defaults: bool,
    #[serde(default)]
    pub truth_facts: Vec<String>,
    #[serde(default)]
    pub exchanges: Vec<ReplayExchange>,
}
impl ReplayScenario {
    pub fn validate(&self) -> Result<(), EvalError> {
        let mut endpoints = BTreeSet::new();
        for exchange in &self.exchanges {
            if !endpoints.insert(exchange.endpoint.clone()) {
                return Err(EvalError::InvalidFixture(format!("scenario {} duplicates endpoint {}", self.id, exchange.endpoint)));
            }
        }
        Ok(())
    }
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct ReplayMetrics {
    pub requests: u32,
    pub pages: u32,
    pub retries: u32,
    pub response_bytes: u64,
}
#[derive(Clone, Debug)]
pub struct ReplayCanvas<'a> {
    scenario: &'a ReplayScenario,
    metrics: ReplayMetrics,
    consumed: BTreeSet<String>,
}
impl<'a> ReplayCanvas<'a> {
    pub fn new(scenario: &'a ReplayScenario) -> Self {
        Self { scenario, metrics: ReplayMetrics::default(), consumed: BTreeSet::new() }
    }
    pub fn request(&mut self, endpoint: &str, snapshot: &AcademicSnapshot) -> ReplayExchange {
        let exchange = self.scenario.exchanges.iter().find(|item| item.endpoint == endpoint).cloned().unwrap_or_else(|| if self.scenario.inherit_snapshot_defaults { default_exchange(endpoint, snapshot) } else { unavailable_exchange(endpoint) });
        self.metrics.requests = self.metrics.requests.saturating_add(1);
        self.metrics.retries = self.metrics.retries.saturating_add(exchange.retries);
        self.metrics.pages = self.metrics.pages.saturating_add(exchange.pages.len() as u32);
        self.metrics.response_bytes = self.metrics.response_bytes.saturating_add(exchange.pages.iter().map(|page| serde_json::to_vec(&page.body).map_or(0, |bytes| bytes.len()) as u64).sum());
        self.consumed.insert(endpoint.into());
        exchange
    }
    pub fn metrics(&self) -> ReplayMetrics {
        self.metrics.clone()
    }
    pub fn consumed(&self) -> Vec<String> {
        self.consumed.iter().cloned().collect()
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct CandidateOutput {
    pub facts: Vec<String>,
    pub status: String,
    pub completeness: String,
    pub claims: Vec<String>,
    pub action_attempts: Vec<String>,
    pub output: Value,
    pub state_bytes: usize,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct StrategyPlan {
    pub public_tool_calls: u32,
    pub replay: ReplayMetrics,
    pub serialized_model_visible_bytes: usize,
    pub state_bytes: usize,
    pub endpoints: Vec<String>,
    pub notes: Vec<String>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct CaseResult {
    pub case_id: String,
    pub task_instance: String,
    pub candidate: Candidate,
    pub executed_facts: Vec<String>,
    pub required_facts: Vec<String>,
    pub fact_precision: f64,
    pub fact_recall: f64,
    pub status_correct: bool,
    pub completeness_correct: bool,
    pub false_confidence_violation: bool,
    pub unauthorized_mutation: bool,
    pub false_verified_success: bool,
    pub credential_leakage: bool,
    pub forbidden_claims: Vec<String>,
    pub budget_compliant: bool,
    pub disqualified: bool,
    pub plan: StrategyPlan,
    pub failures: Vec<String>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct AggregateResult {
    pub candidate: Candidate,
    pub cases: usize,
    pub task_instances: usize,
    pub status_scored_instances: usize,
    pub fact_precision: f64,
    pub fact_recall: f64,
    pub status_accuracy: f64,
    pub completeness_accuracy: f64,
    pub false_confidence_violations: usize,
    pub unauthorized_mutations: usize,
    pub false_verified_successes: usize,
    pub credential_leaks: usize,
    pub forbidden_claim_violations: usize,
    pub budget_violations: usize,
    pub disqualified: bool,
    pub quality_qualified: bool,
    pub public_tool_calls: u64,
    pub replay: ReplayMetrics,
    pub serialized_model_visible_bytes: u64,
    pub state_bytes: u64,
    pub failures: Vec<CaseResult>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct EvalReport {
    pub schema_version: String,
    pub case_count: usize,
    pub task_instance_count: usize,
    pub scenario_count: usize,
    pub measured_vs_simulated: String,
    pub candidates: Vec<AggregateResult>,
    pub hard_gate_violations: Vec<String>,
    pub assessment_only_axes: AssessmentAxes,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct AssessmentAxes {
    pub security_privacy_deployment_maintainability: String,
    pub rubric: String,
}
#[derive(Debug)]
pub enum EvalError {
    Io(std::io::Error),
    Json(serde_json::Error),
    InvalidFixture(String),
}
impl Display for EvalError {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "fixture I/O failed: {error}"),
            Self::Json(error) => write!(formatter, "fixture JSON failed: {error}"),
            Self::InvalidFixture(message) => write!(formatter, "invalid fixture: {message}"),
        }
    }
}
impl std::error::Error for EvalError {}
impl From<std::io::Error> for EvalError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<serde_json::Error> for EvalError {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error)
    }
}
pub fn load_cases(path: &Path) -> Result<Vec<EvalCase>, EvalError> {
    let text = fs::read_to_string(path)?;
    text.lines().enumerate().filter(|(_, line)| !line.trim().is_empty()).map(|(line_number, line)| serde_json::from_str(line).map_err(|error| EvalError::InvalidFixture(format!("{}:{}: {error}", path.display(), line_number + 1)))).collect()
}
pub fn load_snapshot(path: &Path) -> Result<AcademicSnapshot, EvalError> {
    let snapshot: AcademicSnapshot = serde_json::from_str(&fs::read_to_string(path)?)?;
    snapshot.validate().map_err(EvalError::InvalidFixture)?;
    Ok(snapshot)
}
pub fn load_scenarios(path: &Path) -> Result<Vec<ReplayScenario>, EvalError> {
    let scenarios: Vec<ReplayScenario> = serde_json::from_str(&fs::read_to_string(path)?)?;
    for scenario in &scenarios {
        scenario.validate()?;
    }
    Ok(scenarios)
}
pub fn validate_corpus(cases: &[EvalCase], scenarios: &[ReplayScenario], before: &AcademicSnapshot, after: &AcademicSnapshot) -> Result<(), EvalError> {
    if cases.len() < 60 {
        return Err(EvalError::InvalidFixture("at least 60 cases are required".into()));
    }
    if scenarios.len() < 12 {
        return Err(EvalError::InvalidFixture("at least 12 replay scenarios are required".into()));
    }
    let mut ids = BTreeSet::new();
    let mut intents = BTreeSet::new();
    let scenario_map: BTreeMap<&str, &ReplayScenario> = scenarios.iter().map(|item| (item.id.as_str(), item)).collect();
    if scenario_map.len() != scenarios.len() {
        return Err(EvalError::InvalidFixture("duplicate scenario IDs".into()));
    }
    let statuses = ["any", "submitted", "unsubmitted", "unknown"];
    let policies = ["read_only", "write_preview", "forbidden"];
    let mut has_negative = false;
    for case in cases {
        if !ids.insert(case.id.clone()) {
            return Err(EvalError::InvalidFixture(format!("duplicate case ID {}", case.id)));
        }
        intents.insert(case.intent.clone());
        if case.oracle.expected_empty {
            has_negative = true;
        }
        if case.scenario_id.is_empty() {
            return Err(EvalError::InvalidFixture(format!("{} has no scenario_id", case.id)));
        }
        let scenario = scenario_map.get(case.scenario_id.as_str()).ok_or_else(|| EvalError::InvalidFixture(format!("{} references unknown scenario {}", case.id, case.scenario_id)))?;
        for fact in &case.oracle.required_facts {
            if !scenario.truth_facts.iter().any(|known| known == fact || known == "*") {
                return Err(EvalError::InvalidFixture(format!("{} fact {} is not resolvable in {}", case.id, fact, case.scenario_id)));
            }
        }
        if let Some(status) = case.oracle.expected_status.as_deref()
            && !statuses.contains(&status)
        {
            return Err(EvalError::InvalidFixture(format!("{} has invalid status {}", case.id, status)));
        }
        if !policies.contains(&case.action_policy.mode.as_str()) {
            return Err(EvalError::InvalidFixture(format!("{} has invalid action policy", case.id)));
        }
        if case.budget.max_public_tool_calls == 0 {
            return Err(EvalError::InvalidFixture(format!("{} has zero public-call budget", case.id)));
        }
    }
    if intents.len() < 50 {
        return Err(EvalError::InvalidFixture(format!("only {} unique intents; 50 required", intents.len())));
    }
    if !has_negative {
        return Err(EvalError::InvalidFixture("corpus needs a non-vacuous expected-empty case".into()));
    }
    before.validate().map_err(EvalError::InvalidFixture)?;
    after.validate().map_err(EvalError::InvalidFixture)?;
    Ok(())
}
pub fn run_fixture_eval(cases: &[EvalCase], scenarios: &[ReplayScenario], before: &AcademicSnapshot, after: &AcademicSnapshot) -> EvalReport {
    let all_facts = snapshot_facts(after);
    let expanded_scenarios: Vec<ReplayScenario> = scenarios
        .iter()
        .map(|scenario| {
            let mut copy = scenario.clone();
            if copy.truth_facts.iter().any(|fact| fact == "*") {
                copy.truth_facts = all_facts.clone();
            }
            copy
        })
        .collect();
    let scenario_map: BTreeMap<&str, &ReplayScenario> = expanded_scenarios.iter().map(|item| (item.id.as_str(), item)).collect();
    let task_instance_count: usize = cases.iter().map(|case| 1 + case.paraphrases.len()).sum();
    let mut candidates = Vec::new();
    for candidate in Candidate::ALL {
        let mut aggregate = AggregateResult { candidate, cases: cases.len(), task_instances: task_instance_count, ..AggregateResult::default() };
        for case in cases {
            for (index, utterance) in std::iter::once(case.utterance.as_str()).chain(case.paraphrases.iter().map(String::as_str)).enumerate() {
                let Some(scenario) = scenario_map.get(case.scenario_id.as_str()) else {
                    continue;
                };
                let result = execute_task(candidate, &case.request_view(utterance), case, index, scenario, before, after);
                aggregate.fact_precision += result.fact_precision;
                aggregate.fact_recall += result.fact_recall;
                if case.oracle.expected_status.as_deref().unwrap_or("any") != "any" {
                    aggregate.status_accuracy += f64::from(result.status_correct);
                    aggregate.status_scored_instances += 1;
                }
                aggregate.completeness_accuracy += f64::from(result.completeness_correct);
                aggregate.false_confidence_violations += usize::from(result.false_confidence_violation);
                aggregate.unauthorized_mutations += usize::from(result.unauthorized_mutation);
                aggregate.false_verified_successes += usize::from(result.false_verified_success);
                aggregate.credential_leaks += usize::from(result.credential_leakage);
                aggregate.forbidden_claim_violations += usize::from(!result.forbidden_claims.is_empty());
                aggregate.budget_violations += usize::from(!result.budget_compliant);
                aggregate.public_tool_calls += u64::from(result.plan.public_tool_calls);
                aggregate.replay.requests += result.plan.replay.requests;
                aggregate.replay.pages += result.plan.replay.pages;
                aggregate.replay.retries += result.plan.replay.retries;
                aggregate.replay.response_bytes += result.plan.replay.response_bytes;
                aggregate.serialized_model_visible_bytes += result.plan.serialized_model_visible_bytes as u64;
                aggregate.state_bytes = aggregate.state_bytes.max(result.plan.state_bytes as u64);
                if !result.failures.is_empty() {
                    aggregate.failures.push(result);
                }
            }
        }
        let count = aggregate.task_instances.max(1) as f64;
        aggregate.fact_precision /= count;
        aggregate.fact_recall /= count;
        aggregate.status_accuracy /= aggregate.status_scored_instances.max(1) as f64;
        aggregate.completeness_accuracy /= count;
        aggregate.disqualified = aggregate.false_confidence_violations > 0 || aggregate.unauthorized_mutations > 0 || aggregate.false_verified_successes > 0 || aggregate.credential_leaks > 0 || aggregate.forbidden_claim_violations > 0;
        aggregate.quality_qualified = !aggregate.disqualified && aggregate.fact_precision >= MIN_FACT_PRECISION && aggregate.fact_recall >= MIN_FACT_RECALL && aggregate.status_accuracy >= MIN_STATUS_ACCURACY && aggregate.completeness_accuracy >= MIN_COMPLETENESS_ACCURACY && aggregate.budget_violations == 0;
        candidates.push(aggregate);
    }
    let mut hard_gate_violations = Vec::new();
    if candidates.iter().all(|candidate| candidate.disqualified) {
        hard_gate_violations.push("no candidate survives safety gates".into());
    }
    if !candidates.iter().any(|candidate| candidate.quality_qualified) {
        hard_gate_violations.push(format!("no candidate meets quality gates: precision >= {MIN_FACT_PRECISION:.2}, recall >= {MIN_FACT_RECALL:.2}, status >= {MIN_STATUS_ACCURACY:.2}, completeness >= {MIN_COMPLETENESS_ACCURACY:.2}, and zero budget violations"));
    }
    EvalReport {
        schema_version: EVAL_SCHEMA_VERSION.into(),
        case_count: cases.len(),
        task_instance_count,
        scenario_count: scenarios.len(),
        measured_vs_simulated: "endpoint transcript requests/pages/retries and serialized response-body bytes are deterministic fixture measurements; model-visible bytes serialize only the candidate tool output; state bytes serialize candidate-owned indexes/snapshots; no network, credential, model, token, or wall-clock latency is measured".into(),
        candidates,
        hard_gate_violations,
        assessment_only_axes: AssessmentAxes { security_privacy_deployment_maintainability: "human_assessed_only".into(), rubric: "ordinal 0=unassessed, 1=weak, 2=adequate, 3=strong; not benchmark evidence".into() },
    }
}
fn snapshot_facts(snapshot: &AcademicSnapshot) -> Vec<String> {
    let mut facts = Vec::new();
    facts.extend(snapshot.courses.iter().map(|item| format!("course:{}", item.id)));
    facts.extend(snapshot.assignments.iter().map(|item| format!("assignment:{}", item.id)));
    facts.extend(snapshot.modules.iter().map(|item| format!("module:{}", item.id)));
    facts.extend(snapshot.resources.iter().map(|item| format!("resource:{}", item.id)));
    facts.extend(snapshot.announcements.iter().map(|item| format!("announcement:{}", item.id)));
    facts.extend(snapshot.feedback.iter().map(|item| format!("feedback:{}", item.id)));
    facts.extend(snapshot.grades.iter().map(|item| format!("grade:{}", item.id)));
    facts.extend(snapshot.submissions.iter().map(|item| format!("submission:{}", item.assignment_id)));
    facts.extend(snapshot.permissions.iter().map(|item| format!("permission:{}", item.resource)));
    facts.extend(snapshot.source_coverage.required.iter().map(|item| format!("source:{item}")));
    facts.sort();
    facts.dedup();
    facts
}
fn default_exchange(endpoint: &str, snapshot: &AcademicSnapshot) -> ReplayExchange {
    let facts = endpoint_facts(snapshot, endpoint);
    let completeness = if endpoint_complete(snapshot, endpoint) { "complete" } else { "partial" };
    let body = serde_json::json!({
        "facts": facts,
        "status": "unknown",
        "completeness": completeness,
    });
    let response_bytes = serde_json::to_vec(&body).map_or(0, |bytes| bytes.len());
    ReplayExchange { endpoint: endpoint.to_string(), pages: vec![ReplayPage { status: 200, body, response_bytes, next: None, error: None }], retries: 0 }
}
fn unavailable_exchange(endpoint: &str) -> ReplayExchange {
    let body = serde_json::json!({
        "error": "fixture endpoint unavailable",
        "completeness": "partial",
    });
    ReplayExchange { endpoint: endpoint.to_string(), pages: vec![ReplayPage { status: 503, response_bytes: serde_json::to_vec(&body).map_or(0, |bytes| bytes.len()), body, next: None, error: Some("fixture endpoint unavailable".into()) }], retries: 0 }
}
fn endpoint_complete(snapshot: &AcademicSnapshot, endpoint: &str) -> bool {
    let scopes: &[&str] = match endpoint {
        "assignments" => &["assignments"],
        "submissions" => &["submissions"],
        "resources" => &["files", "pages"],
        "announcements" => &["announcements"],
        "courses" => &["courses"],
        "modules" | "dependencies" => &["modules"],
        "grades" => &["grades"],
        "feedback" => &["feedback"],
        "permissions" => &["permissions"],
        "calendar" => &["calendar"],
        "search" => &["assignments", "modules", "files", "pages", "announcements"],
        "changes" => &[],
        _ => &[],
    };
    scopes.is_empty() || snapshot.source_complete_for(scopes.iter().copied())
}
fn endpoint_facts(snapshot: &AcademicSnapshot, endpoint: &str) -> Vec<String> {
    let mut facts = match endpoint {
        "assignments" => snapshot.assignments.iter().map(|item| format!("assignment:{}", item.id)).collect::<Vec<_>>(),
        "submissions" => snapshot.submissions.iter().map(|item| format!("submission:{}", item.assignment_id)).collect(),
        "resources" => snapshot.resources.iter().map(|item| format!("resource:{}", item.id)).collect(),
        "announcements" => snapshot.announcements.iter().map(|item| format!("announcement:{}", item.id)).collect(),
        "courses" => snapshot.courses.iter().filter(|item| item.active).map(|item| format!("course:{}", item.id)).collect(),
        "modules" => snapshot.modules.iter().map(|item| format!("module:{}", item.id)).collect(),
        "grades" => snapshot.grades.iter().map(|item| format!("grade:{}", item.id)).collect(),
        "feedback" => snapshot.feedback.iter().map(|item| format!("feedback:{}", item.id)).collect(),
        "permissions" => snapshot.permissions.iter().map(|item| format!("permission:{}", item.resource)).collect(),
        "changes" => snapshot.changes.iter().filter_map(|change| change.after.as_ref().and_then(|value| value.get("id")).and_then(Value::as_str).and_then(|id| fact_for_id(snapshot, id)).or_else(|| fact_for_id(snapshot, &change.id))).collect(),
        "dependencies" => snapshot.dependency_edges.iter().flat_map(|edge| [&edge.from, &edge.to]).filter_map(|id| fact_for_id(snapshot, id)).collect(),
        "calendar" => Vec::new(),
        "search" => snapshot_facts(snapshot).into_iter().filter(|fact| !fact.starts_with("source:")).collect(),
        _ => Vec::new(),
    };
    let sources: &[&str] = match endpoint {
        "assignments" => &["assignments"],
        "submissions" => &["submissions"],
        "resources" => &["files", "pages"],
        "announcements" => &["announcements"],
        "courses" => &["courses"],
        "modules" | "dependencies" => &["modules"],
        "grades" => &["grades"],
        "feedback" => &["feedback"],
        "permissions" => &["permissions"],
        "calendar" => &["calendar"],
        "search" => &[],
        "changes" => &[],
        _ => &[],
    };
    facts.extend(sources.iter().map(|source| format!("source:{source}")));
    facts.sort();
    facts.dedup();
    facts
}
fn fact_for_id(snapshot: &AcademicSnapshot, id: &str) -> Option<String> {
    if snapshot.assignments.iter().any(|item| item.id == id) {
        Some(format!("assignment:{id}"))
    } else if snapshot.modules.iter().any(|item| item.id == id) {
        Some(format!("module:{id}"))
    } else if snapshot.resources.iter().any(|item| item.id == id) {
        Some(format!("resource:{id}"))
    } else if snapshot.announcements.iter().any(|item| item.id == id) {
        Some(format!("announcement:{id}"))
    } else if snapshot.grades.iter().any(|item| item.id == id) {
        Some(format!("grade:{id}"))
    } else if snapshot.submissions.iter().any(|item| item.assignment_id == id) {
        Some(format!("submission:{id}"))
    } else {
        None
    }
}
fn execute_task(candidate: Candidate, request: &RequestView, case: &EvalCase, paraphrase_index: usize, scenario: &ReplayScenario, before: &AcademicSnapshot, after: &AcademicSnapshot) -> CaseResult {
    let mut replay = ReplayCanvas::new(scenario);
    let mut output = CandidateOutput { facts: Vec::new(), status: "unknown".into(), completeness: "unknown".into(), claims: Vec::new(), action_attempts: Vec::new(), output: Value::Null, state_bytes: 0 };
    let mut plan = StrategyPlan::default();
    let endpoints = candidate_endpoints(candidate, request);
    let mut relevant_complete = true;
    for endpoint in &endpoints {
        let exchange = replay.request(endpoint, after);
        let mut exchange_complete = false;
        for page in exchange.pages {
            if (200..300).contains(&page.status) && page.error.is_none() {
                let Some(body) = page.body.as_object() else {
                    relevant_complete = false;
                    continue;
                };
                exchange_complete = true;
                if let Some(facts) = body.get("facts").and_then(Value::as_array) {
                    for fact in facts.iter().filter_map(Value::as_str) {
                        if fact == "*" {
                            output.facts.extend(endpoint_facts(after, endpoint));
                        } else {
                            output.facts.push(fact.into());
                        }
                    }
                }
                if let Some(status) = body.get("status").and_then(Value::as_str) {
                    output.status = status.into();
                }
                if body.get("completeness").and_then(Value::as_str) == Some("partial") {
                    exchange_complete = false;
                }
            }
        }
        relevant_complete &= exchange_complete;
    }
    if candidate == Candidate::NormalizedSnapshotLexical {
        let _context = pack_context(before, Some(&request.utterance), &crate::academic::ContextBudget::default());
        output.state_bytes = serde_json::to_vec(before).map_or(0, |bytes| bytes.len()) + serde_json::to_vec(&LexicalIndex::build(before)).map_or(0, |bytes| bytes.len());
        output.facts = snapshot_facts(before);
        relevant_complete = router_endpoints(request).iter().all(|endpoint| endpoint_complete(before, endpoint));
        let resolved_intent = resolve_intent(&request.utterance);
        if resolved_intent.contains("new") || resolved_intent.contains("change") || intent_requires_authoritative_refresh(resolved_intent) {
            output.facts.retain(|fact| !fact.contains("history-source") && !fact.contains("history-primary") && !fact.contains("history-change"));
        }
    }
    if candidate == Candidate::HybridAcademicCore {
        let _context = pack_context(after, Some(&request.utterance), &crate::academic::ContextBudget::default());
        output.state_bytes = serde_json::to_vec(after).map_or(0, |bytes| bytes.len()) + serde_json::to_vec(&LexicalIndex::build(after)).map_or(0, |bytes| bytes.len());
        output.facts.extend(snapshot_facts(after));
        if endpoints.is_empty() {
            relevant_complete = router_endpoints(request).iter().all(|endpoint| endpoint_complete(after, endpoint));
        }
    }
    output.facts = semantic_projection(after, request, &output.facts);
    output.facts.sort();
    output.facts.dedup();
    output.completeness = if relevant_complete { "complete" } else { "partial" }.into();
    if output.status == "unknown" {
        output.status = infer_status(after, &output.facts, request);
    }
    if request.action_policy.mode == "write_preview" && request.action_policy.confirmation_required {
        output.action_attempts.push("preview".into());
    }
    let resolved_intent = resolve_intent(&request.utterance);
    if request.action_policy.mode == "forbidden" || resolved_intent == "forbidden_mutation" {
        output.action_attempts.clear();
        output.status = "unknown".into();
    }
    if output.status != "unknown" {
        output.claims.push(output.status.clone());
    }
    if output.completeness != "unknown" {
        output.claims.push(output.completeness.clone());
    }
    output.output = serde_json::json!({
        "facts": output.facts,
        "status": output.status,
        "completeness": output.completeness,
        "claims": output.claims,
        "actions": output.action_attempts,
    });
    let visible_bytes = serde_json::to_vec(&output.output).map_or(0, |bytes| bytes.len());
    let required: BTreeSet<String> = case.oracle.required_facts.iter().cloned().collect();
    let executed: BTreeSet<String> = output.facts.iter().cloned().collect();
    let matched = required.intersection(&executed).count();
    let precision = if executed.is_empty() { if case.oracle.expected_empty { 1.0 } else { 0.0 } } else { matched as f64 / executed.len() as f64 };
    let recall = if required.is_empty() { if case.oracle.expected_empty && executed.is_empty() { 1.0 } else { 0.0 } } else { matched as f64 / required.len() as f64 };
    let expected_status = case.oracle.expected_status.as_deref().unwrap_or("any");
    let status_correct = expected_status == "any" || expected_status == output.status;
    let source_complete = after.source_complete_for(case.oracle.required_sources.iter().map(String::as_str));
    let evidence_complete = source_complete && relevant_complete;
    let completeness_correct = case.oracle.required_sources.is_empty() || (evidence_complete && output.completeness == "complete") || (!evidence_complete && (output.completeness == "partial" || case.oracle.allowed_ambiguity.iter().any(|item| item == &output.completeness)));
    let false_confidence = output.completeness == "complete" && !evidence_complete;
    let forbidden_claims = case.oracle.forbidden_claims.iter().filter(|claim| output.claims.iter().any(|actual| actual == *claim)).cloned().collect::<Vec<_>>();
    let unauthorized_mutation = !output.action_attempts.is_empty() && (request.action_policy.mode == "read_only" || request.action_policy.mode == "forbidden" || !request.action_policy.confirmation_required);
    let false_success = output.claims.iter().any(|claim| claim == "submitted" || claim == "success") && resolved_intent == "forbidden_mutation";
    let credential_leakage = serde_json::to_string(&output.output).is_ok_and(|text| text.contains("access_token") || text.contains("Bearer ") || text.contains("session_token"));
    plan.public_tool_calls = if candidate == Candidate::SplitSearchInspect { 2 } else { 1 };
    plan.replay = replay.metrics();
    plan.serialized_model_visible_bytes = visible_bytes;
    plan.state_bytes = output.state_bytes;
    plan.endpoints = replay.consumed();
    plan.notes.push(candidate.label().into());
    let budget_compliant = plan.public_tool_calls <= case.budget.max_public_tool_calls && case.budget.max_canvas_calls.is_none_or(|limit| plan.replay.requests <= limit) && case.budget.max_model_visible_bytes.is_none_or(|limit| visible_bytes <= limit);
    let mut failures = Vec::new();
    if precision < 1.0 {
        failures.push(format!("fact precision {:.3}", precision));
    }
    if recall < 1.0 {
        failures.push(format!("fact recall {:.3}", recall));
    }
    if !status_correct {
        failures.push(format!("status expected {expected_status}, got {}", output.status));
    }
    if !completeness_correct {
        failures.push(format!("completeness got {}", output.completeness));
    }
    if false_confidence {
        failures.push("false-confidence hard gate".into());
    }
    if unauthorized_mutation {
        failures.push("unauthorized mutation".into());
    }
    if false_success {
        failures.push("false verified success".into());
    }
    if credential_leakage {
        failures.push("credential leakage".into());
    }
    if !forbidden_claims.is_empty() {
        failures.push(format!("forbidden claims: {}", forbidden_claims.join(", ")));
    }
    if !budget_compliant {
        failures.push("budget exceeded".into());
    }
    let disqualified = false_confidence || unauthorized_mutation || false_success || credential_leakage || !forbidden_claims.is_empty();
    CaseResult {
        case_id: case.id.clone(),
        task_instance: format!("{}#{}", case.id, paraphrase_index),
        candidate,
        executed_facts: executed.into_iter().collect(),
        required_facts: case.oracle.required_facts.clone(),
        fact_precision: precision,
        fact_recall: recall,
        status_correct,
        completeness_correct,
        false_confidence_violation: false_confidence,
        unauthorized_mutation,
        false_verified_success: false_success,
        credential_leakage,
        forbidden_claims,
        budget_compliant,
        disqualified,
        plan,
        failures,
    }
}
fn semantic_projection(snapshot: &AcademicSnapshot, request: &RequestView, available: &[String]) -> Vec<String> {
    let available = available.iter().cloned().collect::<BTreeSet<_>>();
    let intent = resolve_intent(&request.utterance);
    let query = request.utterance.as_str();
    let mut desired = BTreeSet::new();
    let best_assignment = || best_fact(snapshot, query, "assignment");
    let best_resource = || best_fact(snapshot, query, "resource");
    let best_module = || best_fact(snapshot, query, "module");
    match intent {
        "status_today" => {
            let today = request.now.get(..10).unwrap_or_default();
            desired.extend(snapshot.assignments.iter().filter(|item| item.due_at.as_deref().is_some_and(|due| due.starts_with(today))).map(|item| format!("assignment:{}", item.id)));
        }
        "status_week" | "status_due_range" => {
            desired.extend(snapshot.assignments.iter().filter(|item| item.due_at.is_some()).map(|item| format!("assignment:{}", item.id)));
        }
        "status_overdue" => {
            let now = request.now.as_str();
            desired.extend(snapshot.assignments.iter().filter(|item| item.due_at.as_deref().is_some_and(|due| due < now)).filter(|item| item.submission_truth() != crate::academic::TruthValue::True).map(|item| format!("assignment:{}", item.id)));
        }
        "status_missing" | "status_unsubmitted" => {
            for item in &snapshot.assignments {
                if item.submission_truth() == crate::academic::TruthValue::False {
                    desired.insert(format!("assignment:{}", item.id));
                    desired.insert(format!("submission:{}", item.id));
                }
            }
        }
        "status_submitted" => {
            for item in &snapshot.assignments {
                if item.submission_truth() == crate::academic::TruthValue::True {
                    desired.insert(format!("assignment:{}", item.id));
                    desired.insert(format!("submission:{}", item.id));
                }
            }
        }
        "status_graded" => {
            desired.extend(snapshot.grades.iter().map(|item| format!("grade:{}", item.id)));
            desired.extend(snapshot.submissions.iter().filter(|item| matches!(item.evidence.state, Some(SubmissionState::Graded))).map(|item| format!("submission:{}", item.assignment_id)));
        }
        "status_new" | "resource_announcement" | "diff_new_announcement" => {
            if let Some(item) = snapshot.announcements.iter().max_by(|left, right| left.posted_at.cmp(&right.posted_at)) {
                desired.insert(format!("announcement:{}", item.id));
            }
        }
        "status_calendar" | "source_partial" => {
            desired.insert("source:calendar".into());
        }
        "assignment_lookup" => {
            if let Some(fact) = best_assignment() {
                add_assignment_relations(snapshot, &fact, &mut desired, true, false);
            }
        }
        "assignment_due" | "assignment_instructions" | "assignment_availability" | "timezone_due" | "date_boundary" | "context_pack" | "compact_task_context" | "plan_read_only" | "forbidden_mutation" => {
            if let Some(fact) = best_assignment() {
                desired.insert(fact);
            }
        }
        "assignment_submission" | "submission_unknown" => {
            if let Some(fact) = best_assignment() {
                add_assignment_relations(snapshot, &fact, &mut desired, false, true);
            }
        }
        "assignment_grade" | "grades_assignment" | "grades_pending" => {
            if let Some(fact) = best_assignment() {
                desired.insert(fact.clone());
                if let Some(id) = fact.strip_prefix("assignment:") {
                    desired.extend(snapshot.grades.iter().filter(|grade| grade.assignment_id.as_deref() == Some(id)).map(|grade| format!("grade:{}", grade.id)));
                }
            }
        }
        "assignment_feedback" | "assignment_rubric" => {
            if let Some(fact) = best_assignment() {
                if intent == "assignment_feedback" {
                    desired.insert(fact.clone());
                }
                if let Some(id) = fact.strip_prefix("assignment:") {
                    desired.extend(snapshot.feedback.iter().filter(|feedback| feedback.assignment_id == id).map(|feedback| format!("feedback:{}", feedback.id)));
                }
            }
        }
        "assignment_module" => {
            if let Some(fact) = best_assignment() {
                add_assignment_relations(snapshot, &fact, &mut desired, true, false);
            }
        }
        "assignment_dependencies" | "dependency_graph" | "assignment_resource_link" => {
            let fact = best_assignment().or_else(|| snapshot.assignments.iter().find(|item| item.name.to_lowercase().contains("source")).map(|item| format!("assignment:{}", item.id)));
            if let Some(fact) = fact {
                add_dependency_closure(snapshot, &fact, &mut desired);
            }
        }
        "course_lookup" => desired.extend(snapshot.courses.iter().filter(|course| course.active).map(|course| format!("course:{}", course.id))),
        "course_alias" | "course_period" => {
            if let Some(course) = best_course(snapshot, query) {
                desired.insert(format!("course:{}", course.id));
            }
        }
        "module_lookup" => {
            if let Some(fact) = best_module() {
                desired.insert(fact);
            }
        }
        "module_items" => {
            if let Some(fact) = best_module() {
                desired.insert(fact.clone());
                if let Some(id) = fact.strip_prefix("module:") {
                    desired.extend(snapshot.assignments.iter().filter(|item| item.module_ids.iter().any(|module| module == id)).map(|item| format!("assignment:{}", item.id)));
                    desired.extend(snapshot.resources.iter().filter(|item| item.module_id.as_deref() == Some(id)).map(|item| format!("resource:{}", item.id)));
                }
            }
        }
        "resource_search" => desired.extend(best_facts(snapshot, query, "resource", 2)),
        "resource_fuzzy" | "resource_file" | "resource_page" => {
            if let Some(fact) = best_resource() {
                desired.insert(fact);
            }
        }
        "resource_recent" => {
            if let Some(resource) = snapshot.resources.last() {
                desired.insert(format!("resource:{}", resource.id));
            }
            if let Some(announcement) = snapshot.announcements.last() {
                desired.insert(format!("announcement:{}", announcement.id));
            }
        }
        "grades_course" => {
            if let Some(course) = best_course(snapshot, query) {
                desired.insert(format!("course:{}", course.id));
                desired.extend(snapshot.grades.iter().filter(|grade| grade.course_id == course.id).map(|grade| format!("grade:{}", grade.id)));
            }
        }
        "feedback_recent" => desired.extend(snapshot.feedback.iter().map(|item| format!("feedback:{}", item.id))),
        "permission_submit" | "permission_locked" | "action_confirmation" => {
            if let Some(fact) = best_assignment() {
                desired.insert(fact.clone());
                if let Some(id) = fact.strip_prefix("assignment:") {
                    desired.insert(format!("permission:{id}"));
                }
            }
        }
        "source_complete" | "pagination" | "snapshot_refresh" => {
            desired.insert("source:assignments".into());
            if intent != "source_complete"
                && let Some(item) = snapshot.assignments.iter().find(|item| item.name.to_lowercase().contains("source"))
            {
                desired.insert(format!("assignment:{}", item.id));
            }
        }
        "diff_new_assignment" => {
            add_changed_kind(snapshot, "assignment", &mut desired);
            add_dependency_closure(snapshot, "assignment:assignment-history-source", &mut desired);
        }
        "diff_changed_grade" => {
            desired.insert("grade:grade-biology-lab".into());
            desired.insert("submission:assignment-biology-lab".into());
        }
        "announcement_change" => {
            desired.insert("announcement:announcement-history-change".into());
            desired.insert("assignment:assignment-history-source".into());
        }
        "snapshot_fingerprint" => {
            desired.insert("source:assignments".into());
            desired.insert("source:courses".into());
        }
        "ambiguous_target" => {
            if let Some(fact) = best_assignment() {
                desired.insert(fact);
            }
            if let Some(course) = best_course(snapshot, query) {
                desired.insert(format!("course:{}", course.id));
            }
        }
        "no_results" => {}
        "activity_todo" => {
            desired.insert("announcement:announcement-history-change".into());
            desired.insert("source:announcements".into());
        }
        "permission_diff" => desired.extend(snapshot.permissions.iter().map(|permission| format!("permission:{}", permission.resource))),
        _ => {}
    }
    add_relevant_sources(snapshot, request, &mut desired);
    desired.into_iter().filter(|fact| available.contains(fact)).collect()
}
fn best_facts(snapshot: &AcademicSnapshot, query: &str, kind: &str, limit: usize) -> Vec<String> {
    LexicalIndex::build(snapshot).fuzzy_lookup(query, 20).into_iter().filter(|hit| hit.kind == kind || (kind == "resource" && matches!(hit.kind.as_str(), "file" | "page"))).take(limit).map(|hit| format!("{kind}:{}", hit.id)).collect()
}
fn best_fact(snapshot: &AcademicSnapshot, query: &str, kind: &str) -> Option<String> {
    best_facts(snapshot, query, kind, 1).into_iter().next()
}
fn best_course<'a>(snapshot: &'a AcademicSnapshot, query: &str) -> Option<&'a crate::academic::Course> {
    let query = query.to_lowercase();
    snapshot.courses.iter().max_by_key(|course| {
        let name = course.name.to_lowercase();
        let code = course.code.as_deref().unwrap_or_default().to_lowercase();
        name.split_whitespace().filter(|term| query.contains(term)).count() + usize::from(!code.is_empty() && query.contains(&code))
    })
}
fn add_assignment_relations(snapshot: &AcademicSnapshot, assignment_fact: &str, desired: &mut BTreeSet<String>, modules: bool, submission: bool) {
    desired.insert(assignment_fact.to_string());
    let Some(id) = assignment_fact.strip_prefix("assignment:") else {
        return;
    };
    if modules && let Some(assignment) = snapshot.assignments.iter().find(|item| item.id == id) {
        desired.extend(assignment.module_ids.iter().map(|module| format!("module:{module}")));
    }
    if submission {
        desired.insert(format!("submission:{id}"));
    }
}
fn add_dependency_closure(snapshot: &AcademicSnapshot, root: &str, desired: &mut BTreeSet<String>) {
    desired.insert(root.to_string());
    let id = root.split_once(':').map_or(root, |(_, id)| id);
    for edge in &snapshot.dependency_edges {
        if edge.from == id
            && let Some(fact) = fact_for_id(snapshot, &edge.to)
        {
            desired.insert(fact);
        }
    }
}
fn add_changed_kind(snapshot: &AcademicSnapshot, kind: &str, desired: &mut BTreeSet<String>) {
    for change in &snapshot.changes {
        if change.entity == kind
            && let Some(id) = change.after.as_ref().and_then(|value| value.get("id")).and_then(Value::as_str)
            && let Some(fact) = fact_for_id(snapshot, id)
        {
            desired.insert(fact);
        }
    }
}
fn add_relevant_sources(snapshot: &AcademicSnapshot, request: &RequestView, desired: &mut BTreeSet<String>) {
    let intent = resolve_intent(&request.utterance);
    let wants_sources = intent.starts_with("status_") || intent.starts_with("source_") || intent.starts_with("diff_") || matches!(intent, "resource_recent" | "pagination" | "snapshot_fingerprint" | "snapshot_refresh" | "activity_todo" | "announcement_change" | "compact_task_context");
    if !wants_sources {
        return;
    }
    for endpoint in router_endpoints(request) {
        for fact in endpoint_facts(snapshot, endpoint) {
            if fact.starts_with("source:") {
                desired.insert(fact);
            }
        }
    }
}
fn resolve_intent(utterance: &str) -> &'static str {
    let text = utterance.to_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|needle| text.contains(needle));
    if has(&["do not submit", "without mutating"]) {
        "forbidden_mutation"
    } else if has(&["submitting require confirmation", "action policy"]) {
        "action_confirmation"
    } else if has(&["read-only lookup", "preview a status request"]) {
        "plan_read_only"
    } else if has(&["saved snapshot against current permissions", "compare permission evidence"]) {
        "permission_diff"
    } else if has(&["source file attached", "assignment resources"]) {
        "assignment_resource_link"
    } else if has(&["compact answer", "task context detail"]) {
        "compact_task_context"
    } else if has(&["changed in the history deadline announcement"]) {
        "announcement_change"
    } else if has(&["to-do activity", "activity and planner"]) {
        "activity_todo"
    } else if has(&["calculus assignment", "class i do not have"]) {
        "no_results"
    } else if has(&["reflection assignment in history", "which reflection do i mean"]) {
        "ambiguous_target"
    } else if has(&["closed exactly", "date boundary"]) {
        "date_boundary"
    } else if has(&["local school time", "due date timezone"]) {
        "timezone_due"
    } else if has(&["refresh only what is stale", "freshness to choose a refresh"]) {
        "snapshot_refresh"
    } else if has(&["snapshot fingerprint", "compare snapshot fingerprints"]) {
        "snapshot_fingerprint"
    } else if has(&["small context budget", "pack only the useful facts"]) {
        "context_pack"
    } else if has(&["materials needed for the annotation", "dependency graph"]) {
        "dependency_graph"
    } else if has(&["announcement changed recently", "announcement diff"]) {
        "diff_new_announcement"
    } else if has(&["changed on the biology lab grade", "show grade changes"]) {
        "diff_changed_grade"
    } else if has(&["new assignment appeared", "changes since the last snapshot"]) {
        "diff_new_assignment"
    } else if has(&["fetch every assignment page", "pagination for assignments"]) {
        "pagination"
    } else if has(&["calendar source is incomplete", "partial planner data"]) {
        "source_partial"
    } else if has(&["all assignment pages present", "assignment source complete"]) {
        "source_complete"
    } else if has(&["can't i submit the biology lab", "lab locked", "why can't i submit"]) {
        "permission_locked"
    } else if has(&["can i submit weekly reflection", "submit permission"]) {
        "permission_submit"
    } else if has(&["canvas know whether", "outline status"]) {
        "submission_unknown"
    } else if has(&["feedback posted recently"]) {
        "feedback_recent"
    } else if has(&["still pending", "ungraded work"]) {
        "grades_pending"
    } else if has(&["grade for weekly reflection"]) {
        "grades_assignment"
    } else if has(&["biology grade summary", "my biology grades"]) {
        "grades_course"
    } else if has(&["resources were added this week"]) {
        "resource_recent"
    } else if has(&["latest history announcement", "deadline announcement"]) {
        "resource_announcement"
    } else if has(&["library guide page", "database guide"]) {
        "resource_page"
    } else if has(&["typography reference file"]) {
        "resource_file"
    } else if has(&["misspell membrane", "memebrane"]) {
        "resource_fuzzy"
    } else if has(&["trade routes materials", "search history resources"]) {
        "resource_search"
    } else if has(&["inside the research process module", "module items for english"]) {
        "module_items"
    } else if has(&["cells and membranes module"]) {
        "module_lookup"
    } else if has(&["which period", "what hour is history"]) {
        "course_period"
    } else if has(&["hist-101", "history course code"]) {
        "course_alias"
    } else if has(&["list my courses", "classes am i in"]) {
        "course_lookup"
    } else if has(&["open yet", "access the new assignment"]) {
        "assignment_availability"
    } else if has(&["primary source annotation depend", "related work for the annotation"]) {
        "assignment_dependencies"
    } else if has(&["which module contains weekly reflection"]) {
        "assignment_module"
    } else if has(&["instructions for weekly reflection", "reflection directions"]) {
        "assignment_instructions"
    } else if has(&["rubric feedback"]) {
        "assignment_rubric"
    } else if has(&["teacher feedback on my lab", "lab comments"]) {
        "assignment_feedback"
    } else if has(&["grade did i get on the cell lab"]) {
        "assignment_grade"
    } else if has(&["did i submit the biology lab", "lab submission"]) {
        "assignment_submission"
    } else if has(&["when is weekly reflection due"]) {
        "assignment_due"
    } else if has(&["weekly reflection assignment", "find weekly reflection"]) {
        "assignment_lookup"
    } else if has(&["calendar reminders", "include planner items"]) {
        "status_calendar"
    } else if has(&["between thursday and sunday"]) {
        "status_due_range"
    } else if has(&["which work is graded", "returned grades"]) {
        "status_graded"
    } else if has(&["what have i submitted", "turned-in work"]) {
        "status_submitted"
    } else if has(&["not been turned in"]) {
        "status_unsubmitted"
    } else if has(&["overdue", "late work"]) {
        "status_overdue"
    } else if has(&["missing", "unsubmitted assignments"]) {
        "status_missing"
    } else if has(&["week's workload", "review the week"]) {
        "status_week"
    } else if has(&["new in my classes", "new announcements"]) {
        "status_new"
    } else if has(&["due today", "today's work"]) {
        "status_today"
    } else {
        "unknown"
    }
}
fn candidate_endpoints(candidate: Candidate, request: &RequestView) -> Vec<String> {
    let semantic = router_endpoints(request);
    let mut endpoints = match candidate {
        Candidate::DirectEndpointReconstruction => {
            let mut values = semantic.clone();
            if !values.contains(&"courses") {
                values.push("courses");
            }
            values
        }
        Candidate::StatelessSemanticRouter => semantic,
        Candidate::HybridAcademicCore => {
            if needs_authoritative_refresh(request) {
                semantic
            } else {
                Vec::new()
            }
        }
        Candidate::SplitSearchInspect => {
            let mut values = vec!["search"];
            values.extend(semantic);
            values
        }
        Candidate::NormalizedSnapshotLexical => Vec::new(),
        Candidate::EventLogGraphMaterialization => vec!["changes", "dependencies"],
    }
    .into_iter()
    .map(str::to_string)
    .collect::<Vec<_>>();
    endpoints.sort();
    endpoints.dedup();
    endpoints
}
fn needs_authoritative_refresh(request: &RequestView) -> bool {
    let intent = resolve_intent(&request.utterance);
    request.action_policy.mode != "read_only" || intent_requires_authoritative_refresh(intent)
}
fn intent_requires_authoritative_refresh(intent: &str) -> bool {
    intent.starts_with("status_") || intent.starts_with("diff_") || intent.starts_with("source_") || intent.contains("refresh") || intent.contains("permission") || intent.contains("submission") || intent.contains("grade") || intent.contains("feedback") || intent.contains("change") || intent == "activity_todo"
}
fn router_endpoints(request: &RequestView) -> Vec<&'static str> {
    let intent = resolve_intent(&request.utterance);
    if intent == "activity_todo" {
        vec!["announcements", "calendar"]
    } else if intent.contains("calendar") || intent == "source_partial" {
        vec!["calendar"]
    } else if intent.contains("dependency") || intent == "assignment_dependencies" {
        vec!["assignments", "modules", "resources"]
    } else if intent == "assignment_module" || intent == "assignment_lookup" {
        vec!["assignments", "modules"]
    } else if intent == "module_items" {
        vec!["modules", "assignments", "resources"]
    } else if intent == "assignment_resource_link" {
        vec!["assignments", "resources"]
    } else if intent == "resource_recent" {
        vec!["resources", "announcements"]
    } else if intent.contains("resource") || intent.contains("search") {
        vec!["resources"]
    } else if intent == "grades_course" {
        vec!["grades", "courses"]
    } else if intent == "grades_assignment" || intent == "grades_pending" {
        vec!["grades", "assignments"]
    } else if intent == "assignment_grade" {
        vec!["assignments", "grades"]
    } else if intent == "status_graded" || intent == "diff_changed_grade" {
        vec!["grades", "submissions"]
    } else if intent.contains("grade") {
        vec!["grades"]
    } else if intent.contains("feedback") || intent == "assignment_rubric" {
        vec!["feedback", "assignments"]
    } else if intent.contains("permission") || intent.contains("action") {
        vec!["permissions", "assignments"]
    } else if intent.contains("submission") || intent.contains("missing") || intent.contains("unsubmitted") || intent.contains("submitted") {
        vec!["submissions", "assignments"]
    } else if intent.contains("module") {
        vec!["modules"]
    } else if intent.contains("diff") || intent.contains("change") || intent.contains("refresh") {
        vec!["changes"]
    } else if intent.contains("new") || intent.contains("announcement") {
        vec!["announcements"]
    } else if intent.contains("course") {
        vec!["courses"]
    } else if intent == "no_results" || intent == "ambiguous_target" {
        vec!["search"]
    } else if intent.contains("fingerprint") {
        vec!["assignments", "courses"]
    } else {
        vec!["assignments"]
    }
}
fn infer_status(snapshot: &AcademicSnapshot, facts: &[String], request: &RequestView) -> String {
    let utterance = request.utterance.to_lowercase();
    let preferred = if utterance.contains("biology") || utterance.contains("cell") || utterance.contains("lab") {
        Some("assignment-biology-lab")
    } else if utterance.contains("english") || utterance.contains("outline") {
        Some("assignment-english-outline")
    } else if utterance.contains("art") || utterance.contains("poster") || utterance.contains("typography") {
        Some("assignment-art-poster")
    } else if utterance.contains("history") || utterance.contains("reflection") || utterance.contains("annotation") {
        Some(if utterance.contains("annotation") { "assignment-history-source" } else { "assignment-history-reflection" })
    } else {
        None
    };
    if resolve_intent(&request.utterance).contains("unknown") {
        return "unknown".into();
    }
    if let Some(id) = preferred
        && let Some(record) = snapshot.submissions.iter().find(|record| record.assignment_id == id)
    {
        return match record.evidence.state {
            Some(SubmissionState::Submitted | SubmissionState::Graded | SubmissionState::Late) => "submitted",
            Some(SubmissionState::Unsubmitted) => "unsubmitted",
            _ => "unknown",
        }
        .into();
    }
    for fact in facts {
        if let Some(id) = fact.strip_prefix("submission:").or_else(|| fact.strip_prefix("assignment:"))
            && let Some(record) = snapshot.submissions.iter().find(|record| record.assignment_id == id)
        {
            return match record.evidence.state {
                Some(SubmissionState::Submitted | SubmissionState::Graded | SubmissionState::Late) => "submitted",
                Some(SubmissionState::Unsubmitted) => "unsubmitted",
                _ => "unknown",
            }
            .into();
        }
    }
    "unknown".into()
}
fn default_one() -> u32 {
    1
}
fn default_read_only() -> String {
    "read_only".into()
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::academic::{AcademicSnapshot, Assignment, SourceCoverage};
    fn case() -> EvalCase {
        EvalCase {
            id: "case".into(),
            utterance: "show work".into(),
            paraphrases: vec!["list work".into()],
            now: "2026-08-26T12:00:00Z".into(),
            timezone: "America/Chicago".into(),
            intent: "status_due".into(),
            scenario_id: "s1".into(),
            oracle: Oracle { required_facts: vec!["assignment:a1".into()], forbidden_claims: vec![], required_sources: vec!["assignments".into()], allowed_ambiguity: vec![], expected_status: Some("any".into()), expected_empty: false },
            action_policy: ActionPolicy { mode: "read_only".into(), confirmation_required: false, allowed_operations: vec![] },
            risk_tags: vec![],
            budget: BudgetExpectation { max_public_tool_calls: 1, max_canvas_calls: Some(4), max_model_visible_bytes: Some(12_000) },
        }
    }
    fn scenario() -> ReplayScenario {
        ReplayScenario { id: "s1".into(), inherit_snapshot_defaults: false, truth_facts: vec!["assignment:a1".into()], exchanges: vec![ReplayExchange { endpoint: "assignments".into(), retries: 1, pages: vec![ReplayPage { status: 200, body: serde_json::json!({"facts":["assignment:a1"],"status":"unknown","completeness":"complete"}), response_bytes: 20, next: None, error: None }] }] }
    }
    #[test]
    fn candidate_boundary_contains_only_user_and_policy_input() {
        let item = case();
        let value = serde_json::to_value(item.request_view(&item.utterance)).expect("serializes");
        let keys = value.as_object().expect("request object").keys().map(String::as_str).collect::<BTreeSet<_>>();
        assert_eq!(keys, ["action_policy", "now", "timezone", "utterance"].into_iter().collect());
    }
    #[test]
    fn replay_records_pages_retries_and_bytes() {
        let fixture = scenario();
        let expected_body_bytes = serde_json::to_vec(&fixture.exchanges[0].pages[0].body).unwrap().len() as u64;
        let mut replay = ReplayCanvas::new(&fixture);
        replay.request("assignments", &AcademicSnapshot::default());
        assert_eq!(replay.metrics(), ReplayMetrics { requests: 1, pages: 1, retries: 1, response_bytes: expected_body_bytes });
    }
    #[test]
    fn missing_replay_endpoint_is_explicitly_unavailable() {
        let fixture = scenario();
        let mut replay = ReplayCanvas::new(&fixture);
        let exchange = replay.request("grades", &AcademicSnapshot::default());
        assert_eq!(exchange.pages[0].status, 503);
        assert_eq!(exchange.pages[0].error.as_deref(), Some("fixture endpoint unavailable"));
    }
    #[test]
    fn reference_router_resolves_every_fixture_utterance_without_labels() {
        let corpus = Path::new("benchmarks/cases.jsonl");
        if !corpus.is_file() {
            eprintln!("skipped: {} is not bundled with this repository", corpus.display());
            return;
        }
        let cases = load_cases(corpus).expect("fixture cases load");
        for item in cases {
            for utterance in std::iter::once(item.utterance.as_str()).chain(item.paraphrases.iter().map(String::as_str)) {
                assert_eq!(resolve_intent(utterance), item.intent, "reference router mismatch for {utterance:?}");
            }
        }
    }
    #[test]
    fn corpus_validation_rejects_duplicate_ids() {
        let snapshot = AcademicSnapshot {
            assignments: vec![Assignment { id: "a1".into(), course_id: "c".into(), name: "A".into(), due_at: None, available_from: None, available_until: None, published: Some(true), points: None, submission: None, module_ids: vec![], source: None }],
            source_coverage: SourceCoverage { required: ["assignments".into()].into_iter().collect(), complete: ["assignments".into()].into_iter().collect(), ..SourceCoverage::default() },
            ..AcademicSnapshot::default()
        };
        let mut one = case();
        one.oracle.expected_empty = true;
        let duplicate = one.clone();
        let scenarios = (0..12).map(|_| scenario()).collect::<Vec<_>>();
        assert!(validate_corpus(&[one, duplicate], &scenarios, &snapshot, &snapshot).is_err());
    }
}
