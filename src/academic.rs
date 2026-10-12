use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
pub const IR_SCHEMA_VERSION: &str = "canvas.academic-ir.v1";
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Course {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub code: Option<String>,
    #[serde(default = "default_true")]
    pub active: bool,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum SubmissionState {
    Submitted,
    Unsubmitted,
    Graded,
    Late,
    #[serde(other)]
    Unknown,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct SubmissionEvidence {
    #[serde(default)]
    pub state: Option<SubmissionState>,
    #[serde(default)]
    pub submitted_at: Option<String>,
    #[serde(default)]
    pub grade: Option<String>,
    #[serde(default)]
    pub attempt: Option<u32>,
    #[serde(default)]
    pub source: Option<String>,
}
impl SubmissionEvidence {
    pub fn truth(&self) -> TruthValue {
        match self.state {
            Some(SubmissionState::Submitted | SubmissionState::Graded | SubmissionState::Late) => TruthValue::True,
            Some(SubmissionState::Unsubmitted) => TruthValue::False,
            Some(SubmissionState::Unknown) | None => TruthValue::Unknown,
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum TruthValue {
    True,
    False,
    Unknown,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum AvailabilityState {
    Available,
    NotYetAvailable,
    Closed,
    Unpublished,
    Unknown,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Assignment {
    pub id: String,
    pub course_id: String,
    pub name: String,
    #[serde(default)]
    pub due_at: Option<String>,
    #[serde(default)]
    pub available_from: Option<String>,
    #[serde(default)]
    pub available_until: Option<String>,
    #[serde(default)]
    pub published: Option<bool>,
    #[serde(default)]
    pub points: Option<u32>,
    #[serde(default)]
    pub submission: Option<SubmissionEvidence>,
    #[serde(default)]
    pub module_ids: Vec<String>,
    #[serde(default)]
    pub source: Option<String>,
}
impl Assignment {
    pub fn submission_truth(&self) -> TruthValue {
        self.submission.as_ref().map_or(TruthValue::Unknown, SubmissionEvidence::truth)
    }
    pub fn availability_at(&self, now: &str) -> AvailabilityState {
        if self.published == Some(false) {
            return AvailabilityState::Unpublished;
        }
        let Some(now) = parse_time(now) else {
            return AvailabilityState::Unknown;
        };
        if let Some(start) = self.available_from.as_deref().and_then(parse_time) {
            if now < start {
                return AvailabilityState::NotYetAvailable;
            }
        } else if self.available_from.is_some() {
            return AvailabilityState::Unknown;
        }
        if let Some(end) = self.available_until.as_deref().and_then(parse_time) {
            if now >= end {
                return AvailabilityState::Closed;
            }
        } else if self.available_until.is_some() {
            return AvailabilityState::Unknown;
        }
        if self.published.is_none() { AvailabilityState::Unknown } else { AvailabilityState::Available }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Module {
    pub id: String,
    pub course_id: String,
    pub name: String,
    #[serde(default)]
    pub position: Option<u32>,
    #[serde(default)]
    pub published: Option<bool>,
    #[serde(default)]
    pub source: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Resource {
    pub id: String,
    pub course_id: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub module_id: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Announcement {
    pub id: String,
    pub course_id: String,
    pub title: String,
    pub posted_at: String,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub source: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Feedback {
    pub id: String,
    pub assignment_id: String,
    pub kind: String,
    pub text: String,
    pub posted_at: String,
    #[serde(default)]
    pub source: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Grade {
    pub id: String,
    pub course_id: String,
    #[serde(default)]
    pub assignment_id: Option<String>,
    pub label: String,
    pub value: String,
    #[serde(default)]
    pub source: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Permission {
    pub subject: String,
    pub resource: String,
    pub action: String,
    pub allowed: TruthValue,
    #[serde(default)]
    pub source: Option<String>,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct DependencyEdge {
    pub from: String,
    pub to: String,
    pub relation: String,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Change {
    pub id: String,
    pub entity: String,
    pub operation: String,
    #[serde(default)]
    pub before: Option<Value>,
    #[serde(default)]
    pub after: Option<Value>,
    #[serde(default)]
    pub occurred_at: Option<String>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SourceCoverage {
    #[serde(default)]
    pub required: BTreeSet<String>,
    #[serde(default)]
    pub complete: BTreeSet<String>,
    #[serde(default)]
    pub partial: BTreeSet<String>,
    #[serde(default)]
    pub unavailable: BTreeSet<String>,
    #[serde(default)]
    pub pages: BTreeMap<String, u32>,
}
impl SourceCoverage {
    pub fn complete_for<I, S>(&self, scopes: I) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        scopes.into_iter().all(|scope| {
            let scope = scope.as_ref();
            self.complete.contains(scope) && !self.partial.contains(scope) && !self.unavailable.contains(scope)
        })
    }
    pub fn missing(&self) -> BTreeSet<String> {
        self.required.difference(&self.complete).cloned().chain(self.partial.iter().cloned()).chain(self.unavailable.iter().cloned()).collect()
    }
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct AcademicSnapshot {
    #[serde(default = "default_schema")]
    pub schema_version: String,
    #[serde(default)]
    pub captured_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refresh_sequence: Option<u64>,
    #[serde(default)]
    pub courses: Vec<Course>,
    #[serde(default)]
    pub assignments: Vec<Assignment>,
    #[serde(default)]
    pub modules: Vec<Module>,
    #[serde(default)]
    pub resources: Vec<Resource>,
    #[serde(default)]
    pub announcements: Vec<Announcement>,
    #[serde(default)]
    pub feedback: Vec<Feedback>,
    #[serde(default)]
    pub grades: Vec<Grade>,
    #[serde(default)]
    pub submissions: Vec<SubmissionEvidenceRecord>,
    #[serde(default)]
    pub permissions: Vec<Permission>,
    #[serde(default)]
    pub changes: Vec<Change>,
    #[serde(default)]
    pub dependency_edges: Vec<DependencyEdge>,
    #[serde(default)]
    pub source_coverage: SourceCoverage,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct SubmissionEvidenceRecord {
    pub assignment_id: String,
    pub evidence: SubmissionEvidence,
}
impl AcademicSnapshot {
    pub fn canonicalized(&self) -> Self {
        let mut copy = self.clone();
        copy.courses.sort_by(|a, b| a.id.cmp(&b.id));
        copy.assignments.sort_by(|a, b| a.id.cmp(&b.id));
        for assignment in &mut copy.assignments {
            assignment.module_ids.sort();
            assignment.module_ids.dedup();
        }
        copy.modules.sort_by(|a, b| a.id.cmp(&b.id));
        copy.resources.sort_by(|a, b| a.id.cmp(&b.id));
        copy.announcements.sort_by(|a, b| a.id.cmp(&b.id));
        copy.feedback.sort_by(|a, b| a.id.cmp(&b.id));
        copy.grades.sort_by(|a, b| a.id.cmp(&b.id));
        copy.submissions.sort_by(|a, b| a.assignment_id.cmp(&b.assignment_id));
        copy.permissions.sort_by(|a, b| (a.subject.as_str(), a.resource.as_str(), a.action.as_str()).cmp(&(b.subject.as_str(), b.resource.as_str(), b.action.as_str())));
        copy.changes.sort_by(|a, b| a.id.cmp(&b.id));
        copy.dependency_edges.sort_by(|a, b| (a.from.as_str(), a.to.as_str(), a.relation.as_str()).cmp(&(b.from.as_str(), b.to.as_str(), b.relation.as_str())));
        copy
    }
    pub fn fingerprint(&self) -> String {
        let mut canonical = self.canonicalized();
        canonical.captured_at = None;
        canonical.refresh_sequence = None;
        let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
        let digest = Sha256::digest(bytes);
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }
    pub fn assignment(&self, id: &str) -> Option<&Assignment> {
        self.assignments.iter().find(|item| item.id == id)
    }
    pub fn validate(&self) -> Result<(), String> {
        fn unique<I>(kind: &str, ids: I) -> Result<(), String>
        where
            I: IntoIterator<Item = String>,
        {
            let mut seen = BTreeSet::new();
            for id in ids {
                if !seen.insert(id.clone()) {
                    return Err(format!("duplicate {kind} ID {id}"));
                }
            }
            Ok(())
        }
        unique("course", self.courses.iter().map(|item| item.id.clone()))?;
        unique("assignment", self.assignments.iter().map(|item| item.id.clone()))?;
        unique("module", self.modules.iter().map(|item| item.id.clone()))?;
        unique("resource", self.resources.iter().map(|item| item.id.clone()))?;
        unique("announcement", self.announcements.iter().map(|item| item.id.clone()))?;
        unique("feedback", self.feedback.iter().map(|item| item.id.clone()))?;
        unique("grade", self.grades.iter().map(|item| item.id.clone()))?;
        unique("submission", self.submissions.iter().map(|item| item.assignment_id.clone()))?;
        let mut permissions = BTreeSet::new();
        for permission in &self.permissions {
            let key = format!("{}:{}:{}", permission.subject, permission.resource, permission.action);
            if !permissions.insert(key.clone()) {
                return Err(format!("duplicate permission ID {key}"));
            }
        }
        let mut edges = BTreeSet::new();
        for edge in &self.dependency_edges {
            let key = format!("{}:{}:{}", edge.from, edge.to, edge.relation);
            if !edges.insert(key.clone()) {
                return Err(format!("duplicate dependency edge {key}"));
            }
        }
        Ok(())
    }
    pub fn source_complete_for<I, S>(&self, scopes: I) -> bool
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        self.source_coverage.complete_for(scopes)
    }
}
#[derive(Clone, Debug)]
pub struct AcademicRuntime {
    pub snapshot: AcademicSnapshot,
    pub index: LexicalIndex,
    pub fingerprint: String,
    captured: DateTime<Utc>,
}
impl AcademicRuntime {
    pub fn from_canvas(courses: &[Value], items: &[Value], warnings: &[String]) -> Result<Self, String> {
        Self::from_canvas_observed_at(courses, items, warnings, Utc::now(), None)
    }
    pub fn from_canvas_observed_at(courses: &[Value], items: &[Value], warnings: &[String], observed_at: DateTime<Utc>, refresh_sequence: Option<u64>) -> Result<Self, String> {
        let snapshot = snapshot_from_canvas_at(courses, items, warnings, observed_at, refresh_sequence)?;
        let fingerprint = snapshot.fingerprint();
        let index = LexicalIndex::build(&snapshot);
        Ok(Self { snapshot, index, fingerprint, captured: observed_at })
    }
    pub fn from_snapshot(snapshot: AcademicSnapshot) -> Result<Self, String> {
        snapshot.validate()?;
        let captured = snapshot.captured_at.as_deref().and_then(parse_time).unwrap_or(DateTime::<Utc>::UNIX_EPOCH);
        let fingerprint = snapshot.fingerprint();
        let index = LexicalIndex::build(&snapshot);
        Ok(Self { snapshot, index, fingerprint, captured })
    }
    pub fn is_fresh(&self, max_age: Duration) -> bool {
        Utc::now().signed_duration_since(self.captured).to_std().is_ok_and(|age| age <= max_age)
    }
    pub fn diff(&self, newer: &Self) -> SnapshotDiff {
        diff_snapshots(&self.snapshot, &newer.snapshot)
    }
    pub fn search(&self, query: &str, limit: usize) -> Vec<IndexHit> {
        self.index.fuzzy_lookup(query, limit)
    }
}
pub fn snapshot_from_canvas(course_values: &[Value], item_values: &[Value], warnings: &[String]) -> Result<AcademicSnapshot, String> {
    snapshot_from_canvas_at(course_values, item_values, warnings, Utc::now(), None)
}
fn snapshot_from_canvas_at(course_values: &[Value], item_values: &[Value], warnings: &[String], observed_at: DateTime<Utc>, refresh_sequence: Option<u64>) -> Result<AcademicSnapshot, String> {
    let mut snapshot = AcademicSnapshot { schema_version: IR_SCHEMA_VERSION.to_string(), captured_at: Some(observed_at.to_rfc3339()), refresh_sequence, ..AcademicSnapshot::default() };
    for value in course_values {
        let Some(id) = value_id(value) else {
            continue;
        };
        snapshot.courses.push(Course { id, name: value.get("name").and_then(Value::as_str).unwrap_or("Untitled course").to_string(), code: value.get("course_code").and_then(Value::as_str).map(ToOwned::to_owned), active: value.get("workflow_state").and_then(Value::as_str).is_none_or(|state| state != "deleted" && state != "completed") });
    }
    for value in item_values {
        let kind = value.get("kind").and_then(Value::as_str).unwrap_or("");
        let Some(id) = value_id(value) else {
            continue;
        };
        let course_id = value.get("course_id").and_then(string_value).unwrap_or_default();
        let title = value.get("title").or_else(|| value.get("name")).and_then(Value::as_str).unwrap_or("Untitled Canvas item").to_string();
        let source = value.get("reference").and_then(Value::as_str).map(ToOwned::to_owned).or_else(|| Some(format!("canvas:{kind}:{id}")));
        match kind {
            "assignment" => {
                let evidence = submission_from_canvas(value, source.clone());
                if let Some(evidence) = evidence.clone() {
                    snapshot.submissions.push(SubmissionEvidenceRecord { assignment_id: id.clone(), evidence });
                }
                let module_ids = value.get("module_ids").and_then(Value::as_array).map(|values| values.iter().filter_map(string_value).collect()).unwrap_or_default();
                snapshot.assignments.push(Assignment {
                    id: id.clone(),
                    course_id: course_id.clone(),
                    name: title.clone(),
                    due_at: optional_string(value, "due").or_else(|| optional_string(value, "due_at")),
                    available_from: optional_string(value, "unlock_at"),
                    available_until: optional_string(value, "lock_at"),
                    published: value.get("published").and_then(Value::as_bool),
                    points: value.get("points").or_else(|| value.get("points_possible")).and_then(whole_number),
                    submission: evidence,
                    module_ids,
                    source: source.clone(),
                });
                if let Some(allowed) = value.get("can_submit").and_then(Value::as_bool) {
                    snapshot.permissions.push(Permission { subject: "current_student".to_string(), resource: format!("assignment:{id}"), action: "submit".to_string(), allowed: if allowed { TruthValue::True } else { TruthValue::False }, source: source.clone() });
                }
                if let Some(score) = value.get("score").filter(|score| !score.is_null()) {
                    snapshot.grades.push(Grade { id: format!("assignment:{id}:grade"), course_id: course_id.clone(), assignment_id: Some(id.clone()), label: title.clone(), value: string_value(score).unwrap_or_else(|| score.to_string()), source: source.clone() });
                }
                if let Some(feedback) = value.get("feedback").and_then(Value::as_array) {
                    for (index, comment) in feedback.iter().enumerate() {
                        let text = comment.get("comment").or_else(|| comment.get("message")).and_then(Value::as_str).unwrap_or_default();
                        if !text.is_empty() {
                            snapshot.feedback.push(Feedback { id: format!("assignment:{id}:feedback:{index}"), assignment_id: id.clone(), kind: "comment".to_string(), text: text.to_string(), posted_at: optional_string(comment, "created_at").unwrap_or_default(), source: source.clone() });
                        }
                    }
                }
            }
            "module" => snapshot.modules.push(Module { id, course_id, name: title, position: value.get("position").and_then(Value::as_u64).and_then(|position| u32::try_from(position).ok()), published: value.get("published").and_then(Value::as_bool), source }),
            "announcement" => snapshot.announcements.push(Announcement { id, course_id, title, posted_at: optional_string(value, "created_at").or_else(|| optional_string(value, "posted_at")).unwrap_or_default(), body: optional_string(value, "summary").or_else(|| optional_string(value, "body")), source }),
            "" | "activity" | "todo" => {}
            _ => {
                let resource_id = format!("{kind}:{id}");
                let module_id = value.get("module_id").and_then(string_value);
                if let Some(module_id) = module_id.as_ref() {
                    snapshot.dependency_edges.push(DependencyEdge { from: resource_id.clone(), to: format!("module:{module_id}"), relation: "contained_in".to_string() });
                }
                snapshot.resources.push(Resource { id: resource_id, course_id, kind: kind.to_string(), title, body: optional_string(value, "summary").or_else(|| optional_string(value, "body")), module_id, url: optional_string(value, "url"), source });
            }
        }
    }
    snapshot.source_coverage.required = ["courses", "catalog"].into_iter().map(str::to_string).collect();
    if course_values.len() < 100 {
        snapshot.source_coverage.complete.insert("courses".to_string());
    } else {
        snapshot.source_coverage.partial.insert("courses".to_string());
    }
    if warnings.is_empty() {
        snapshot.source_coverage.complete.insert("catalog".to_string());
    } else {
        snapshot.source_coverage.partial.insert("catalog".to_string());
    }
    snapshot.validate()?;
    Ok(snapshot.canonicalized())
}
fn optional_string(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(string_value)
}
fn value_id(value: &Value) -> Option<String> {
    value.get("id").and_then(string_value).or_else(|| value.get("reference").and_then(Value::as_str).and_then(|reference| reference.rsplit(':').next()).filter(|id| !id.is_empty()).map(ToOwned::to_owned))
}
fn string_value(value: &Value) -> Option<String> {
    // Canvas sends scores and points as floats (12.0, 8.5); f64 formatting prints 12.0 as "12".
    value.as_str().map(ToOwned::to_owned).or_else(|| value.as_i64().map(|number| number.to_string())).or_else(|| value.as_u64().map(|number| number.to_string())).or_else(|| value.as_f64().filter(|number| number.is_finite()).map(|number| number.to_string()))
}
/// A non-negative whole number sent as an integer or as an integral float (Canvas sends `10.0`).
/// Fractional values stay unknown rather than being silently rounded.
fn whole_number(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|number| u32::try_from(number).ok()).or_else(|| value.as_f64().filter(|number| number.is_finite() && *number >= 0.0 && number.fract() == 0.0 && *number <= f64::from(u32::MAX)).map(|number| number as u32))
}
fn submission_from_canvas(value: &Value, source: Option<String>) -> Option<SubmissionEvidence> {
    if value.get("submission_evidence").and_then(Value::as_str) == Some("unavailable") {
        return None;
    }
    let state = match value.get("workflow").or_else(|| value.get("status")).and_then(Value::as_str) {
        Some("submitted") => Some(SubmissionState::Submitted),
        Some("graded") => Some(SubmissionState::Graded),
        Some("late") => Some(SubmissionState::Late),
        Some("unsubmitted") => Some(SubmissionState::Unsubmitted),
        Some(_) => Some(SubmissionState::Unknown),
        None => None,
    };
    let attempt = value.get("attempt").and_then(whole_number);
    (state.is_some() || attempt.is_some()).then(|| SubmissionEvidence { state, submitted_at: optional_string(value, "submitted_at"), grade: value.get("score").and_then(string_value), attempt, source })
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct EntityChange {
    pub entity: String,
    pub id: String,
    pub kind: ChangeKind,
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Removed,
    Modified,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct SnapshotDiff {
    pub changes: Vec<EntityChange>,
    pub source_coverage_changed: bool,
}
pub fn diff_snapshots(before: &AcademicSnapshot, after: &AcademicSnapshot) -> SnapshotDiff {
    let mut diff = SnapshotDiff { source_coverage_changed: before.source_coverage != after.source_coverage, ..SnapshotDiff::default() };
    compare_records("course", before.courses.iter().map(|x| &x.id), after.courses.iter().map(|x| &x.id), before.courses.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.courses.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    compare_records("assignment", before.assignments.iter().map(|x| &x.id), after.assignments.iter().map(|x| &x.id), before.assignments.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.assignments.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    compare_records("module", before.modules.iter().map(|x| &x.id), after.modules.iter().map(|x| &x.id), before.modules.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.modules.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    compare_records("resource", before.resources.iter().map(|x| &x.id), after.resources.iter().map(|x| &x.id), before.resources.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.resources.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    compare_records("announcement", before.announcements.iter().map(|x| &x.id), after.announcements.iter().map(|x| &x.id), before.announcements.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.announcements.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    compare_records("feedback", before.feedback.iter().map(|x| &x.id), after.feedback.iter().map(|x| &x.id), before.feedback.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.feedback.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    compare_records("grade", before.grades.iter().map(|x| &x.id), after.grades.iter().map(|x| &x.id), before.grades.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.grades.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    compare_records("submission", before.submissions.iter().map(|x| &x.assignment_id), after.submissions.iter().map(|x| &x.assignment_id), before.submissions.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.submissions.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    let before_permission_keys: Vec<String> = before.permissions.iter().map(|x| format!("{}:{}:{}", x.subject, x.resource, x.action)).collect();
    let after_permission_keys: Vec<String> = after.permissions.iter().map(|x| format!("{}:{}:{}", x.subject, x.resource, x.action)).collect();
    compare_owned_records("permission", before_permission_keys, after_permission_keys, before.permissions.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.permissions.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    let before_edge_keys: Vec<String> = before.dependency_edges.iter().map(|x| format!("{}:{}:{}", x.from, x.to, x.relation)).collect();
    let after_edge_keys: Vec<String> = after.dependency_edges.iter().map(|x| format!("{}:{}:{}", x.from, x.to, x.relation)).collect();
    compare_owned_records("dependency_edge", before_edge_keys, after_edge_keys, before.dependency_edges.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.dependency_edges.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    compare_owned_records("change", before.changes.iter().map(|x| x.id.clone()).collect(), after.changes.iter().map(|x| x.id.clone()).collect(), before.changes.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), after.changes.iter().map(|x| serde_json::to_value(x).unwrap_or(Value::Null)), &mut diff);
    let after_is_complete = after.source_coverage.required.iter().all(|source| after.source_coverage.complete.contains(source)) && after.source_coverage.partial.is_empty();
    if !after_is_complete {
        diff.changes.retain(|change| change.kind != ChangeKind::Removed);
    }
    diff.changes.sort_by(|a, b| (&a.entity, &a.id).cmp(&(&b.entity, &b.id)));
    diff
}
fn compare_owned_records<K, L>(entity: &str, before: Vec<String>, after: Vec<String>, before_values: K, after_values: L, diff: &mut SnapshotDiff)
where
    K: Iterator<Item = Value>,
    L: Iterator<Item = Value>,
{
    compare_records(entity, before.iter(), after.iter(), before_values, after_values, diff);
}
fn compare_records<'a, 'b, I, J, K, L>(entity: &str, before: I, after: J, before_values: K, after_values: L, diff: &mut SnapshotDiff)
where
    I: Iterator<Item = &'a String>,
    J: Iterator<Item = &'b String>,
    K: Iterator<Item = Value>,
    L: Iterator<Item = Value>,
{
    let left: BTreeMap<&String, Value> = before.zip(before_values).collect();
    let right: BTreeMap<&String, Value> = after.zip(after_values).collect();
    let left_keys: BTreeSet<&String> = left.keys().copied().collect();
    let right_keys: BTreeSet<&String> = right.keys().copied().collect();
    for id in left_keys.difference(&right_keys) {
        diff.changes.push(EntityChange { entity: entity.to_string(), id: (*id).clone(), kind: ChangeKind::Removed });
    }
    for id in right_keys.difference(&left_keys) {
        diff.changes.push(EntityChange { entity: entity.to_string(), id: (*id).clone(), kind: ChangeKind::Added });
    }
    for (id, before_value) in &left {
        if let Some(after_value) = right.get(id)
            && before_value != after_value
        {
            diff.changes.push(EntityChange { entity: entity.to_string(), id: (*id).clone(), kind: ChangeKind::Modified });
        }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct IndexHit {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub score: f32,
    pub reference: String,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct LexicalIndex {
    documents: Vec<IndexDocument>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
struct IndexDocument {
    id: String,
    kind: String,
    title: String,
    text: String,
    /// Canonical, resolvable reference (e.g. `course:1/assignment:2`); empty in older stored snapshots.
    #[serde(default)]
    reference: String,
}
impl LexicalIndex {
    pub fn build(snapshot: &AcademicSnapshot) -> Self {
        let mut documents = Vec::new();
        let doc = |id: &str, kind: &str, title: String, text: String, reference: String| IndexDocument { id: id.to_string(), kind: kind.to_string(), title, text, reference };
        let assignment_course = snapshot.assignments.iter().map(|item| (item.id.as_str(), item.course_id.as_str())).collect::<BTreeMap<_, _>>();
        let assignment_reference = |id: &str| assignment_course.get(id).map_or_else(|| format!("assignment:{id}"), |course| format!("course:{course}/assignment:{id}"));
        documents.extend(snapshot.courses.iter().map(|item| doc(&item.id, "course", item.name.clone(), format!("{} {}", item.name, item.code.as_deref().unwrap_or_default()), format!("course:{}", item.id))));
        documents.extend(snapshot.assignments.iter().map(|item| doc(&item.id, "assignment", item.name.clone(), format!("{} {}", item.name, item.course_id), format!("course:{}/assignment:{}", item.course_id, item.id))));
        documents.extend(snapshot.modules.iter().map(|item| doc(&item.id, "module", item.name.clone(), format!("{} {}", item.name, item.course_id), format!("course:{}/module:{}", item.course_id, item.id))));
        documents.extend(snapshot.resources.iter().map(|item| doc(&item.id, &item.kind, item.title.clone(), format!("{} {} {}", item.title, item.body.as_deref().unwrap_or(""), item.course_id), format!("course:{}/{}:{}", item.course_id, item.kind, item.id))));
        documents.extend(snapshot.announcements.iter().map(|item| doc(&item.id, "announcement", item.title.clone(), format!("{} {}", item.title, item.body.as_deref().unwrap_or("")), format!("course:{}/discussion:{}", item.course_id, item.id))));
        documents.extend(snapshot.feedback.iter().map(|item| doc(&item.id, "feedback", format!("Feedback for {}", item.assignment_id), format!("{} {}", item.assignment_id, item.text), assignment_reference(&item.assignment_id))));
        documents.extend(snapshot.grades.iter().map(|item| doc(&item.id, "grade", item.label.clone(), format!("{} {} {}", item.label, item.value, item.course_id), item.assignment_id.as_deref().map_or_else(|| format!("course:{}", item.course_id), assignment_reference))));
        documents.sort_by(|a, b| a.id.cmp(&b.id));
        Self { documents }
    }
    pub fn len(&self) -> usize {
        self.documents.len()
    }
    pub fn is_empty(&self) -> bool {
        self.documents.is_empty()
    }
    pub fn fuzzy_lookup(&self, query: &str, limit: usize) -> Vec<IndexHit> {
        let terms = tokenize(query);
        if terms.is_empty() {
            return Vec::new();
        }
        let mut hits: Vec<IndexHit> = self
            .documents
            .iter()
            .filter_map(|doc| {
                let haystack = doc.text.to_lowercase();
                let title = doc.title.to_lowercase();
                let mut score = 0.0_f32;
                for term in &terms {
                    if title.contains(term) {
                        score += 2.0;
                    } else if haystack.contains(term) {
                        score += 1.0;
                    } else if haystack.split(|c: char| !c.is_alphanumeric()).any(|word| crate::render::is_typo_of(word, term)) {
                        score += 0.35;
                    }
                }
                let reference = if doc.reference.is_empty() { format!("{}:{}", doc.kind, doc.id) } else { doc.reference.clone() };
                (score > 0.0).then(|| IndexHit { id: doc.id.clone(), kind: doc.kind.clone(), title: doc.title.clone(), score, reference })
            })
            .collect();
        hits.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(Ordering::Equal).then_with(|| a.id.cmp(&b.id)));
        hits.truncate(limit);
        hits
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct ContextBudget {
    pub max_bytes: usize,
    pub max_items: usize,
}
impl Default for ContextBudget {
    fn default() -> Self {
        Self { max_bytes: 12 * 1024, max_items: 100 }
    }
}
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct PackedContext {
    pub payload: Value,
    pub bytes: usize,
    pub included_items: usize,
    pub omitted_items: usize,
    pub complete: bool,
}
pub fn pack_context(snapshot: &AcademicSnapshot, query: Option<&str>, budget: &ContextBudget) -> PackedContext {
    let index = LexicalIndex::build(snapshot);
    let selected_ids: BTreeSet<String> = query.map(|query| index.fuzzy_lookup(query, budget.max_items).into_iter().map(|hit| hit.id).collect()).unwrap_or_default();
    let mut assignments = snapshot.assignments.clone();
    if !selected_ids.is_empty() {
        assignments.retain(|item| selected_ids.contains(&item.id));
    }
    assignments.truncate(budget.max_items);
    let mut payload = serde_json::json!({
        "schema_version": IR_SCHEMA_VERSION,
        "assignments": assignments,
        "source_coverage": snapshot.source_coverage,
    });
    let mut bytes = serde_json::to_vec(&payload).map_or(0, |bytes| bytes.len());
    while bytes > budget.max_bytes && payload["assignments"].as_array().is_some_and(|items| !items.is_empty()) {
        payload["assignments"].as_array_mut().expect("array checked").pop();
        bytes = serde_json::to_vec(&payload).map_or(0, |bytes| bytes.len());
    }
    if bytes > budget.max_bytes {
        payload = serde_json::json!({"schema_version": IR_SCHEMA_VERSION, "truncated": true});
        bytes = serde_json::to_vec(&payload).map_or(0, |bytes| bytes.len());
    }
    if bytes > budget.max_bytes {
        payload = Value::Null;
        bytes = serde_json::to_vec(&payload).map_or(0, |bytes| bytes.len());
    }
    let included_items = payload["assignments"].as_array().map_or(0, Vec::len);
    let candidate_count = if selected_ids.is_empty() { snapshot.assignments.len() } else { selected_ids.len() };
    PackedContext { payload, bytes, included_items, omitted_items: candidate_count.saturating_sub(included_items), complete: candidate_count <= included_items }
}
fn parse_time(value: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(value).ok().map(|value| value.with_timezone(&Utc)).or_else(|| NaiveDate::parse_from_str(value, "%Y-%m-%d").ok().and_then(|date| date.and_hms_opt(0, 0, 0)).map(|value| value.and_utc()))
}
fn tokenize(text: &str) -> Vec<String> {
    // Count characters, not bytes, and keep numbers so "Lab 2" and "Lab 3" stay distinct.
    text.to_lowercase().split(|character: char| !character.is_alphanumeric()).filter(|term| term.chars().count() >= 2 || term.chars().all(|c| c.is_ascii_digit()) && !term.is_empty()).map(str::to_string).collect()
}
fn default_true() -> bool {
    true
}
fn default_schema() -> String {
    IR_SCHEMA_VERSION.to_string()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canvas_float_numbers_are_read() {
        assert_eq!(whole_number(&serde_json::json!(12.0)), Some(12));
        assert_eq!(whole_number(&serde_json::json!(12)), Some(12));
        assert_eq!(whole_number(&serde_json::json!(2.5)), None);
        assert_eq!(string_value(&serde_json::json!(8.5)).as_deref(), Some("8.5"));
        assert_eq!(string_value(&serde_json::json!(12.0)).as_deref(), Some("12"));
    }
    fn assignment() -> Assignment {
        Assignment { id: "a1".into(), course_id: "c1".into(), name: "Lab report".into(), due_at: None, available_from: None, available_until: None, published: Some(true), points: Some(10), submission: None, module_ids: vec![], source: None }
    }
    #[test]
    fn unknown_submission_is_not_false() {
        assert_eq!(assignment().submission_truth(), TruthValue::Unknown);
        let mut item = assignment();
        item.submission = Some(SubmissionEvidence { state: Some(SubmissionState::Unsubmitted), submitted_at: None, grade: None, attempt: None, source: Some("submissions".into()) });
        assert_eq!(item.submission_truth(), TruthValue::False);
    }
    #[test]
    fn effective_dates_are_inclusive_at_start_and_exclusive_at_end() {
        let mut item = assignment();
        item.available_from = Some("2026-08-26T09:00:00Z".into());
        item.available_until = Some("2026-08-26T10:00:00Z".into());
        assert_eq!(item.availability_at("2026-08-26T08:59:59Z"), AvailabilityState::NotYetAvailable);
        assert_eq!(item.availability_at("2026-08-26T09:00:00Z"), AvailabilityState::Available);
        assert_eq!(item.availability_at("2026-08-26T10:00:00Z"), AvailabilityState::Closed);
    }
    #[test]
    fn fingerprint_is_order_independent_and_diff_is_deterministic() {
        let mut left = AcademicSnapshot { captured_at: Some("2026-08-27T12:00:00Z".into()), refresh_sequence: Some(1), ..AcademicSnapshot::default() };
        left.assignments.push(assignment());
        let mut right = left.clone();
        right.captured_at = Some("2026-08-27T12:00:01Z".into());
        right.refresh_sequence = Some(2);
        right.assignments.reverse();
        assert_eq!(left.fingerprint(), right.fingerprint());
        right.assignments.push(Assignment { id: "a2".into(), ..assignment() });
        let diff = diff_snapshots(&left, &right);
        assert_eq!(diff.changes[0].kind, ChangeKind::Added);
    }
    #[test]
    fn partial_refresh_never_infers_removal() {
        let mut before = AcademicSnapshot::default();
        before.assignments.push(assignment());
        before.source_coverage.required.insert("catalog".into());
        before.source_coverage.complete.insert("catalog".into());
        let mut after = before.clone();
        after.assignments.clear();
        after.source_coverage.complete.clear();
        after.source_coverage.partial.insert("catalog".into());
        let diff = diff_snapshots(&before, &after);
        assert!(diff.changes.is_empty());
        assert!(diff.source_coverage_changed);
    }
    #[test]
    fn fuzzy_index_and_budget_are_bounded() {
        let mut snapshot = AcademicSnapshot::default();
        snapshot.assignments.push(assignment());
        let index = LexicalIndex::build(&snapshot);
        assert_eq!(index.fuzzy_lookup("lab rept", 1)[0].id, "a1");
        let packed = pack_context(&snapshot, Some("lab"), &ContextBudget { max_bytes: 80, max_items: 1 });
        assert!(packed.bytes <= 80);
    }
    #[test]
    fn source_coverage_distinguishes_partial() {
        let mut coverage = SourceCoverage::default();
        coverage.required.insert("assignments".into());
        coverage.partial.insert("assignments".into());
        assert!(!coverage.complete_for(["assignments"]));
        assert!(coverage.missing().contains("assignments"));
    }
    #[test]
    fn live_canvas_values_build_unknown_safe_searchable_snapshot() {
        let courses = vec![serde_json::json!({
            "id":"c1","name":"Biology","course_code":"BIO-1"
        })];
        let items = vec![
            serde_json::json!({
                "kind":"assignment","id":"a1","course_id":"c1","title":"Cell Lab Report",
                "due":"2026-09-01T17:00:00Z","submission_evidence":"unavailable",
                "reference":"course:c1/assignment:a1"
            }),
            serde_json::json!({
                "kind":"file","id":"a1","course_id":"c1","title":"Cell Lab Guide",
                "reference":"course:c1/file:a1"
            }),
        ];
        let runtime = AcademicRuntime::from_canvas(&courses, &items, &[]).unwrap();
        assert_eq!(runtime.snapshot.assignments.len(), 1);
        assert_eq!(runtime.snapshot.assignments[0].submission_truth(), TruthValue::Unknown);
        assert!(runtime.snapshot.submissions.is_empty());
        assert_eq!(runtime.snapshot.resources[0].id, "file:a1");
        let hits = runtime.search("cell lab repot", 5);
        assert!(hits.iter().any(|hit| hit.kind == "assignment"));
        assert!(runtime.snapshot.source_complete_for(["courses", "catalog"]));
    }
    #[test]
    fn live_snapshot_warnings_make_empty_answers_partial() {
        let runtime = AcademicRuntime::from_canvas(&[serde_json::json!({"id":"c1","name":"Biology"})], &[], &["files: could not be read".to_string()]).unwrap();
        assert!(!runtime.snapshot.source_complete_for(["catalog"]));
        assert!(runtime.snapshot.source_coverage.partial.contains("catalog"));
    }
    #[test]
    fn active_course_safety_cap_is_not_reported_complete() {
        let courses = (0..100)
            .map(|index| {
                serde_json::json!({
                    "id":format!("c{index}"),
                    "name":format!("Course {index}")
                })
            })
            .collect::<Vec<_>>();
        let runtime = AcademicRuntime::from_canvas(&courses, &[], &[]).unwrap();
        assert!(runtime.snapshot.source_coverage.partial.contains("courses"));
        assert!(!runtime.snapshot.source_coverage.complete.contains("courses"));
    }
}
