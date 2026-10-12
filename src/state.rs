//! The one place that decides what "missing", "overdue", "submitted", and "done" mean.
use crate::model::{Course, Work};
use crate::util::parse_ts;
use jiff::Timestamp;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    /// Canvas flagged it missing (past due, digital, nothing turned in).
    Missing,
    /// Past due, not submitted, but Canvas has not flagged it (e.g. within a late window).
    Overdue,
    /// Not yet due (or no due date) and not submitted.
    Open,
    /// Turned in, waiting for a grade (or grade hidden).
    Submitted,
    Graded,
    Excused,
    /// Marked done in the planner by the student.
    Done,
    /// Nothing to turn in online (on paper, no submission, external tool).
    Offline,
}

impl State {
    pub fn label(self) -> &'static str {
        match self {
            State::Missing => "missing",
            State::Overdue => "overdue",
            State::Open => "open",
            State::Submitted => "submitted",
            State::Graded => "graded",
            State::Excused => "excused",
            State::Done => "done",
            State::Offline => "offline",
        }
    }

    /// Still needs the student's attention.
    pub fn unfinished(self) -> bool {
        matches!(self, State::Missing | State::Overdue | State::Open)
    }
}

const OFFLINE_TYPES: &[&str] = &["none", "on_paper", "not_graded", "external_tool", "wiki_page"];

pub fn state(work: &Work, now: Timestamp) -> State {
    let sub = work.sub.as_ref();
    if sub.is_some_and(|s| s.excused) {
        return State::Excused;
    }
    if let Some(s) = sub {
        if s.state == "graded" && !s.hidden && (s.score.is_some() || s.grade.is_some()) {
            return State::Graded;
        }
        if s.submitted.is_some() || matches!(s.state.as_str(), "submitted" | "pending_review" | "graded") {
            return State::Submitted;
        }
    }
    if work.done {
        return State::Done;
    }
    if sub.is_some_and(|s| s.missing) {
        return State::Missing;
    }
    let offline = !work.types.is_empty() && work.types.iter().all(|t| OFFLINE_TYPES.contains(&t.as_str()));
    let past_due = work.due.as_deref().and_then(parse_ts).is_some_and(|due| due < now);
    match (offline, past_due) {
        (true, _) => State::Offline,
        (false, true) => State::Overdue,
        (false, false) => State::Open,
    }
}

/// This assignment's share of the final course grade, in percent (ignores drop rules).
pub fn weight(work: &Work, course: &Course, all: &[Work]) -> Option<f64> {
    let points = work.points.filter(|p| *p > 0.0)?;
    if work.omit_from_final {
        return Some(0.0);
    }
    let counts = |w: &&Work| w.course == work.course && !w.omit_from_final && w.points.is_some_and(|p| p > 0.0) && !w.sub.as_ref().is_some_and(|s| s.excused);
    if course.weighted {
        let group = course.groups.iter().find(|g| Some(&g.id) == work.group.as_ref())?;
        let total: f64 = all.iter().filter(counts).filter(|w| w.group == work.group).filter_map(|w| w.points).sum();
        let weights: f64 = course.groups.iter().map(|g| g.weight).sum();
        if total <= 0.0 || weights <= 0.0 {
            return None;
        }
        // Weights normally sum to 100; normalize when they don't.
        Some(group.weight / weights * 100.0 * points / total)
    } else {
        let total: f64 = all.iter().filter(counts).filter_map(|w| w.points).sum();
        (total > 0.0).then(|| points / total * 100.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Group, Sub};

    fn work(due: Option<&str>, sub: Option<Sub>) -> Work {
        Work { id: "1".into(), course: "c".into(), title: "t".into(), due: due.map(Into::into), points: Some(10.0), types: vec!["online_upload".into()], sub, ..Default::default() }
    }

    #[test]
    fn one_classifier_covers_every_state() {
        let now: Timestamp = "2026-10-12T12:00:00Z".parse().unwrap();
        let past = Some("2026-10-10T00:00:00Z");
        let future = Some("2026-10-20T00:00:00Z");
        let sub = |state: &str| Sub { state: state.into(), ..Default::default() };
        assert_eq!(state(&work(future, None), now), State::Open);
        assert_eq!(state(&work(past, Some(sub("unsubmitted"))), now), State::Overdue);
        assert_eq!(state(&work(past, Some(Sub { missing: true, ..sub("unsubmitted") })), now), State::Missing);
        assert_eq!(state(&work(past, Some(Sub { submitted: Some("x".into()), ..sub("submitted") })), now), State::Submitted);
        assert_eq!(state(&work(past, Some(Sub { score: Some(9.0), ..sub("graded") })), now), State::Graded);
        assert_eq!(state(&work(past, Some(Sub { score: Some(9.0), hidden: true, ..sub("graded") })), now), State::Submitted, "hidden grades are not shown as graded");
        assert_eq!(state(&work(past, Some(Sub { excused: true, missing: true, ..sub("unsubmitted") })), now), State::Excused);
        assert_eq!(state(&Work { types: vec!["on_paper".into()], ..work(past, None) }, now), State::Offline);
        assert_eq!(state(&Work { done: true, ..work(past, None) }, now), State::Done);
    }

    #[test]
    fn weights_follow_group_weighting() {
        let course = Course { id: "c".into(), weighted: true, groups: vec![Group { id: "g1".into(), weight: 40.0, ..Default::default() }, Group { id: "g2".into(), weight: 60.0, ..Default::default() }], ..Default::default() };
        let a = Work { group: Some("g1".into()), ..work(None, None) };
        let b = Work { id: "2".into(), group: Some("g1".into()), points: Some(30.0), ..work(None, None) };
        let all = vec![a.clone(), b];
        assert_eq!(weight(&a, &course, &all), Some(10.0), "10 of 40 points in a 40% group");
        let flat = Course { weighted: false, ..course };
        assert_eq!(weight(&a, &flat, &all), Some(25.0));
    }
}
