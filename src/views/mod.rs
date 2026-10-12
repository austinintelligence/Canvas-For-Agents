//! Task-shaped views. Each is a function from the snapshot (plus a few on-demand Canvas reads)
//! to a `View`; none prints or formats text itself.
pub mod academic;
pub mod course;
pub mod find;
pub mod show;

use crate::err::{Code, Error, Result};
use crate::model::{Course, Snapshot, Work};
use crate::out::Row;
use crate::state::{State, state, weight};
use crate::sync::Ctx;
use crate::util::{parse_ts, short_when};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;

/// Resolve a course argument: `c123`, an id, a nickname alias, a course code, or part of the name.
pub fn resolve_course<'a>(ctx: &'a Ctx, raw: &str) -> Result<&'a Course> {
    let courses = &ctx.snap.courses;
    let needle = raw.trim();
    let alias = ctx.active.profile.aliases.iter().find(|(name, _)| name.eq_ignore_ascii_case(needle)).map(|(_, target)| target.as_str());
    let needle = alias.unwrap_or(needle);
    let id = needle.strip_prefix('c').filter(|rest| rest.bytes().all(|b| b.is_ascii_digit())).unwrap_or(needle);
    if let Some(course) = courses.iter().find(|c| c.id == id) {
        return Ok(course);
    }
    let lower = needle.to_lowercase();
    let exact: Vec<&Course> = courses.iter().filter(|c| c.code.to_lowercase() == lower || c.nickname.as_deref().is_some_and(|n| n.to_lowercase() == lower) || c.name.to_lowercase() == lower).collect();
    if exact.len() == 1 {
        return Ok(exact[0]);
    }
    let partial: Vec<&Course> = courses.iter().filter(|c| [c.code.as_str(), c.name.as_str(), c.nickname.as_deref().unwrap_or("")].iter().any(|field| field.to_lowercase().contains(&lower))).collect();
    match partial.len() {
        1 => Ok(partial[0]),
        0 => Err(Error::not_found(format!("No current course matches \"{raw}\".")).fix("Run `canvas grades` to list courses, or set a nickname with `canvas config alias <name> <course>`.")),
        _ => {
            let mut error = Error::new(Code::Ambiguous, format!("\"{raw}\" matches {} courses; use one of these refs.", partial.len()));
            error.candidates = partial.iter().map(|c| format!("c{}  {}  {}", c.id, c.code, c.name)).collect();
            Err(error)
        }
    }
}

pub fn course_label(snap: &Snapshot, id: &str) -> String {
    snap.courses.iter().find(|c| c.id == id).map_or_else(|| id.to_string(), |c| c.label().to_string())
}

/// Work due before its course's term began: leftovers from a copied course, not current work.
pub fn before_term(snap: &Snapshot, work: &Work) -> bool {
    let start = snap.courses.iter().find(|c| c.id == work.course).and_then(|c| c.start.as_deref()).and_then(parse_ts);
    matches!((start, due_ts(work)), (Some(start), Some(due)) if due < start)
}

pub fn due_ts(work: &Work) -> Option<Timestamp> {
    work.due.as_deref().and_then(parse_ts)
}

/// The standard row for a piece of work.
pub fn work_row(snap: &Snapshot, work: &Work, now: Timestamp, tz: &TimeZone) -> Row {
    let st = state(work, now);
    let course = snap.courses.iter().find(|c| c.id == work.course);
    let weight = course.and_then(|c| weight(work, c, &snap.work)).filter(|w| *w > 0.0);
    let detail = match st {
        State::Graded => work.sub.as_ref().and_then(|s| s.score).map(|score| format!("{}{}", crate::sync::fmt_num(score), work.points.map(|p| format!("/{}", crate::sync::fmt_num(p))).unwrap_or_default())),
        _ => work.points.filter(|p| *p > 0.0).map(|p| format!("{} pts", crate::sync::fmt_num(p))),
    };
    let comments = work.sub.as_ref().map_or(0, |s| s.unread_comments);
    let mut row = Row::new().add("ref", format!("a{}", work.id)).add("course", course.map_or_else(|| work.course.clone(), |c| c.label().to_string())).add("title", work.title.clone()).add("due", due_ts(work).map(|ts| short_when(ts, tz)).unwrap_or_else(|| "no due date".into())).add("state", st.label()).add("points", detail).add("weight", weight.map(|w| format!("{w:.1}%")));
    if comments > 0 {
        row = row.add("comments", format!("{comments} unread comment{}", if comments == 1 { "" } else { "s" }));
    }
    row
}

/// `today`, `tomorrow`, `yesterday`, `YYYY-MM-DD`, or `YYYY-M-D`.
pub fn parse_day(raw: &str, tz: &TimeZone) -> Result<Date> {
    let today = crate::util::now().to_zoned(tz.clone()).date();
    let raw = raw.trim().to_lowercase();
    let day = match raw.as_str() {
        "today" => Some(today),
        "tomorrow" => today.tomorrow().ok(),
        "yesterday" => today.yesterday().ok(),
        _ => {
            let parts: Vec<&str> = raw.split('-').collect();
            match parts.as_slice() {
                [y, m, d] => match (y.parse::<i16>(), m.parse::<i8>(), d.parse::<i8>()) {
                    (Ok(y), Ok(m), Ok(d)) => Date::new(y, m, d).ok(),
                    _ => None,
                },
                _ => None,
            }
        }
    };
    day.ok_or_else(|| Error::usage(format!("\"{raw}\" is not a date; use YYYY-MM-DD, today, or tomorrow.")))
}

pub fn start_of(day: Date, tz: &TimeZone) -> Timestamp {
    day.to_zoned(tz.clone()).map(|z| z.timestamp()).unwrap_or_else(|_| crate::util::now())
}

pub fn header_when(tz: &TimeZone) -> String {
    crate::util::now().to_zoned(tz.clone()).strftime("%a %m/%d %H:%M %Z").to_string()
}

pub fn fill_meta(view: &mut crate::out::View, ctx: &Ctx, sources: &[crate::sync::Source]) {
    view.when = header_when(&ctx.tz());
    view.ages = ctx.ages(sources);
    view.gaps = ctx.gaps(sources);
    view.warnings.extend(ctx.warnings.iter().cloned());
}
