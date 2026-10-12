//! brief · due · grades · changes: the questions students ask most, each answered in one call.
use super::{before_term, course_label, due_ts, fill_meta, parse_day, resolve_course, start_of, work_row};
use crate::err::Result;
use crate::model::Work;
use crate::out::{Cell, Row, View};
use crate::state::{State, state};
use crate::sync::{Ctx, Source, fmt_num};
use crate::util::{now, parse_ts, short_date, short_when};
use jiff::{SignedDuration, Timestamp};

const BRIEF_SOURCES: &[Source] = &[Source::Courses, Source::Work, Source::Announcements, Source::Planner, Source::Inbox];

pub struct BriefArgs {
    pub days: i64,
    pub course: Option<String>,
    pub consumer: String,
    pub peek: bool,
    pub quiet_unless_new: Option<String>,
}

fn in_course(work: &Work, course: Option<&str>) -> bool {
    course.is_none_or(|id| work.course == id)
}

pub fn brief(ctx: &mut Ctx, args: BriefArgs) -> Result<View> {
    ctx.ensure(BRIEF_SOURCES)?;
    let course = args.course.as_deref().map(|raw| resolve_course(ctx, raw).map(|c| c.id.clone())).transpose()?;
    let course = course.as_deref();
    let (changes, unshown) = ctx.take_changes(&args.consumer, 15, course, !args.peek);
    let (now, tz) = (now(), ctx.tz());
    let snap = &ctx.snap;
    let horizon = now.checked_add(SignedDuration::from_hours(24 * args.days)).unwrap_or(now);
    let mut view = View::new("brief");
    fill_meta(&mut view, ctx, BRIEF_SOURCES);

    let mut due: Vec<&Work> = snap.work.iter().filter(|w| in_course(w, course) && state(w, now) == State::Open && due_ts(w).is_some_and(|d| d >= now && d <= horizon)).collect();
    due.sort_by_key(|w| due_ts(w));
    let mut due_rows: Vec<Row> = due.iter().map(|w| work_row(snap, w, now, &tz)).collect();
    // Planner to-dos (pages, ungraded discussions, notes) are work; calendar events are not.
    let todo_row = |t: &crate::model::Todo| Row::new().add("ref", t.r#ref.clone()).add("course", t.course.as_deref().map(|id| course_label(snap, id))).add("title", t.title.clone()).add("due", t.due.as_deref().and_then(parse_ts).map(|d| short_when(d, &tz))).add("state", t.kind.clone());
    let upcoming: Vec<&crate::model::Todo> = snap.todos.iter().filter(|t| !t.done && course.is_none_or(|id| t.course.as_deref() == Some(id))).filter(|t| t.due.as_deref().and_then(parse_ts).is_some_and(|d| d >= now && d <= horizon)).collect();
    due_rows.extend(upcoming.iter().filter(|t| t.kind != "calendar event").map(|t| todo_row(t)));
    view.table("due", format!("DUE NEXT {} DAYS", args.days), due_rows, 0);
    let events: Vec<Row> = upcoming.iter().filter(|t| t.kind == "calendar event").take(8).map(|t| Row::new().add("when", t.due.as_deref().and_then(parse_ts).map(|d| short_when(d, &tz))).add("course", t.course.as_deref().map(|id| course_label(snap, id))).add("title", t.title.clone())).collect();
    if !events.is_empty() {
        view.table("events", "CALENDAR", events, 0);
    }

    let all_missing: Vec<&Work> = snap.work.iter().filter(|w| in_course(w, course) && matches!(state(w, now), State::Missing | State::Overdue)).collect();
    let residue = all_missing.iter().filter(|w| before_term(snap, w)).count();
    let mut missing: Vec<&Work> = all_missing.into_iter().filter(|w| !before_term(snap, w)).collect();
    missing.sort_by_key(|w| std::cmp::Reverse(due_ts(w)));
    let more = missing.len().saturating_sub(10);
    view.table("missing", "MISSING OR OVERDUE", missing.iter().take(10).map(|w| work_row(snap, w, now, &tz)).collect(), more);
    if residue > 0 {
        view.warnings.push(format!("{residue} missing item(s) due before their course's term began are hidden (copied-course leftovers); see `canvas due --missing --all`."));
    }

    let new_rows: Vec<Row> = changes.iter().map(|c| Row::new().add("ref", c.r#ref.clone()).add("course", course_label(snap, &c.course)).add("what", c.what.clone())).collect();
    let new_count = new_rows.len();
    view.table("new", "NEW SINCE LAST CHECK (oldest first)", new_rows, unshown);

    let week_ago = now.checked_sub(SignedDuration::from_hours(24 * 7)).unwrap_or(now);
    let mut graded: Vec<&Work> = snap.work.iter().filter(|w| in_course(w, course) && state(w, now) == State::Graded && w.sub.as_ref().and_then(|s| s.graded.as_deref()).and_then(parse_ts).is_some_and(|g| g >= week_ago)).collect();
    graded.sort_by_key(|w| std::cmp::Reverse(w.sub.as_ref().and_then(|s| s.graded.clone())));
    view.table("graded", "GRADED THIS WEEK", graded.iter().take(8).map(|w| work_row(snap, w, now, &tz)).collect(), graded.len().saturating_sub(8));

    let announcements: Vec<Row> =
        snap.announcements.iter().filter(|a| course.is_none_or(|id| a.course == id) && a.posted.as_deref().and_then(parse_ts).is_some_and(|p| p >= week_ago)).take(6).map(|a| Row::new().add("ref", format!("n{}", a.id)).add("course", course_label(snap, &a.course)).add("title", a.title.clone()).add("posted", a.posted.as_deref().and_then(parse_ts).map(|p| short_date(p, &tz)))).collect();
    view.table("announcements", "ANNOUNCEMENTS THIS WEEK", announcements, 0);

    let grades: Vec<String> = snap.courses.iter().filter(|c| course.is_none_or(|id| c.id == id)).filter(|c| !c.hide_totals).filter_map(|c| c.score.map(|s| format!("{} {}%{}", c.label(), fmt_num(s), c.grade.as_deref().map(|g| format!(" {g}")).unwrap_or_default()))).collect();
    let mut pairs = vec![("grades", Cell::Text(if grades.is_empty() { "not shown by Canvas".into() } else { grades.join(" · ") }))];
    if let Some(unread) = snap.inbox_unread.filter(|n| *n > 0) {
        pairs.push(("inbox", Cell::Text(format!("{unread} unread message{} (canvas inbox)", if unread == 1 { "" } else { "s" }))));
    }
    view.fields("summary", "", pairs);

    if let Some(first) = due.first() {
        view.next.push(format!("canvas show a{} --full", first.id));
    }
    if let Some(first) = missing.first() {
        view.next.push(format!("canvas show a{}", first.id));
    }
    if unshown > 0 {
        view.next.push("canvas changes (more new items)".into());
    }
    view.next.push("canvas due --days 14".into());
    if let Some(marker) = args.quiet_unless_new.filter(|_| new_count == 0) {
        view.empty_marker = Some(marker);
    }
    Ok(view)
}

pub struct DueArgs {
    pub days: Option<i64>,
    pub from: Option<String>,
    pub to: Option<String>,
    pub missing: bool,
    pub all: bool,
    pub by_day: bool,
    pub course: Option<String>,
    pub limit: usize,
}

pub fn due(ctx: &mut Ctx, args: DueArgs) -> Result<View> {
    let sources = [Source::Courses, Source::Work, Source::Planner];
    ctx.ensure(&sources)?;
    let (now, tz) = (now(), ctx.tz());
    let course = args.course.as_deref().map(|raw| resolve_course(ctx, raw).map(|c| c.id.clone())).transpose()?;
    let snap = &ctx.snap;
    let mut view = View::new("due");
    fill_meta(&mut view, ctx, &sources);
    let mut items: Vec<&Work> = if args.missing {
        snap.work.iter().filter(|w| course.as_deref().is_none_or(|id| w.course == id) && matches!(state(w, now), State::Missing | State::Overdue) && (args.all || !before_term(snap, w))).collect()
    } else {
        let start = match &args.from {
            Some(day) => start_of(parse_day(day, &tz)?, &tz),
            None => now,
        };
        let end = match (&args.to, args.days) {
            (Some(day), _) => start_of(parse_day(day, &tz)?.tomorrow().map_err(|_| crate::err::Error::usage("bad --to"))?, &tz),
            (None, days) => start.checked_add(SignedDuration::from_hours(24 * days.unwrap_or(7).clamp(1, 366))).unwrap_or(start),
        };
        snap.work.iter().filter(|w| course.as_deref().is_none_or(|id| w.course == id)).filter(|w| due_ts(w).is_some_and(|d| d >= start && d < end)).filter(|w| args.all || state(w, now).unfinished()).collect()
    };
    items.sort_by_key(|w| due_ts(w));
    let title = if args.missing { "MISSING OR OVERDUE".to_string() } else { "DUE".to_string() };
    if args.by_day && !args.missing {
        let mut current = String::new();
        let mut rows = Vec::new();
        for work in &items {
            let day = due_ts(work).map(|d| d.to_zoned(tz.clone()).strftime("%a %m/%d").to_string()).unwrap_or_default();
            if day != current {
                if !rows.is_empty() {
                    view.table("due", current.to_uppercase(), std::mem::take(&mut rows), 0);
                }
                current = day;
            }
            rows.push(work_row(snap, work, now, &tz));
        }
        if !rows.is_empty() {
            view.table("due", current.to_uppercase(), rows, 0);
        }
        if items.is_empty() {
            view.table("due", title, Vec::new(), 0);
        }
    } else {
        let more = items.len().saturating_sub(args.limit);
        view.table("due", title, items.iter().take(args.limit).map(|w| work_row(snap, w, now, &tz)).collect(), more);
    }
    if let Some(first) = items.first() {
        view.next.push(format!("canvas show a{} --full", first.id));
    }
    Ok(view)
}

pub fn grades(ctx: &mut Ctx, course: Option<String>) -> Result<View> {
    let sources = [Source::Courses, Source::Work];
    ctx.ensure(&sources)?;
    let (now, tz) = (now(), ctx.tz());
    let mut view = View::new("grades");
    fill_meta(&mut view, ctx, &sources);
    let Some(raw) = course else {
        let rows = ctx
            .snap
            .courses
            .iter()
            .map(|c| {
                let score = if c.hide_totals { "hidden by teacher".to_string() } else { c.score.map_or_else(|| "no grade yet".into(), |s| format!("{}%", fmt_num(s))) };
                Row::new().add("ref", format!("c{}", c.id)).add("course", c.label().to_string()).add("name", c.name.clone()).add("score", score).add("grade", c.grade.clone()).add("teacher", c.teachers.first().cloned())
            })
            .collect();
        view.table("courses", "COURSES", rows, 0);
        view.next.push("canvas grades <course>".into());
        return Ok(view);
    };
    let course = resolve_course(ctx, &raw)?.clone();
    let snap = &ctx.snap;
    view.fields(
        "course",
        format!("{} · {}", course.label(), course.name),
        vec![("score", if course.hide_totals { Cell::Text("hidden by teacher".into()) } else { course.score.map(|s| Cell::Text(format!("{}%", fmt_num(s)))).unwrap_or(Cell::None) }), ("grade", course.grade.clone().into()), ("weighting", Cell::Text(if course.weighted { "weighted by assignment group".into() } else { "total points".into() })), ("teacher", Cell::Text(course.teachers.join(", ")))],
    );
    let in_course: Vec<&Work> = snap.work.iter().filter(|w| w.course == course.id).collect();
    let group_rows: Vec<Row> = course
        .groups
        .iter()
        .map(|g| {
            let graded: Vec<&&Work> = in_course.iter().filter(|w| w.group.as_ref() == Some(&g.id) && state(w, now) == State::Graded && !w.omit_from_final).collect();
            let earned: f64 = graded.iter().filter_map(|w| w.sub.as_ref().and_then(|s| s.score)).sum();
            let possible: f64 = graded.iter().filter_map(|w| w.points).sum();
            let pct = (possible > 0.0).then(|| format!("{}%", fmt_num(earned / possible * 100.0)));
            let mut rules = Vec::new();
            if g.drop_lowest > 0 {
                rules.push(format!("drops lowest {}", g.drop_lowest));
            }
            if g.drop_highest > 0 {
                rules.push(format!("drops highest {}", g.drop_highest));
            }
            Row::new().add("group", g.name.clone()).add("weight", course.weighted.then(|| format!("{}%", fmt_num(g.weight)))).add("earned", format!("{}/{}", fmt_num(earned), fmt_num(possible))).add("percent", pct).add("rules", (!rules.is_empty()).then(|| rules.join(", ")))
        })
        .collect();
    view.table("groups", "ASSIGNMENT GROUPS (graded work so far)", group_rows, 0);
    let mut graded: Vec<&&Work> = in_course.iter().filter(|w| state(w, now) == State::Graded).collect();
    graded.sort_by_key(|w| std::cmp::Reverse(w.sub.as_ref().and_then(|s| s.graded.clone())));
    let more = graded.len().saturating_sub(15);
    view.table("graded", "RECENTLY GRADED", graded.iter().take(15).map(|w| work_row(snap, w, now, &tz)).collect(), more);
    let mut upcoming: Vec<&&Work> = in_course.iter().filter(|w| state(w, now).unfinished() && w.points.is_some_and(|p| p > 0.0)).collect();
    upcoming.sort_by_key(|w| due_ts(w));
    let more = upcoming.len().saturating_sub(10);
    view.table("remaining", "STILL TO DO (by due date)", upcoming.iter().take(10).map(|w| work_row(snap, w, now, &tz)).collect(), more);
    Ok(view)
}

pub fn changes(ctx: &mut Ctx, consumer: &str, peek: bool, course: Option<String>) -> Result<View> {
    let sources = [Source::Courses, Source::Work, Source::Announcements];
    ctx.ensure(&sources)?;
    let course = course.as_deref().map(|raw| resolve_course(ctx, raw).map(|c| c.id.clone())).transpose()?;
    let first_run = !ctx.snap.cursors.contains_key(consumer);
    let (changes, unshown) = ctx.take_changes(consumer, 40, course.as_deref(), !peek);
    let tz = ctx.tz();
    let mut view = View::new("changes");
    fill_meta(&mut view, ctx, &sources);
    let rows: Vec<Row> = changes.iter().map(|c| Row::new().add("ref", c.r#ref.clone()).add("course", course_label(&ctx.snap, &c.course)).add("what", c.what.clone()).add("seen", short_when(Timestamp::from_second(c.at).unwrap_or(now()), &tz))).collect();
    view.table("changes", "CHANGES (oldest first)", rows, unshown);
    if unshown > 0 {
        view.next.push("canvas changes (run again for the rest)".into());
    }
    if first_run && changes.is_empty() {
        view.warnings.push("Baseline saved now; later calls report what changed since this one.".into());
    }
    view.cursor = Some(format!("{consumer}:{}", ctx.snap.seq));
    Ok(view)
}
