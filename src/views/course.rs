//! `canvas course <course>`: overview, plus syllabus and module progress on request.
use super::{due_ts, fill_meta, resolve_course, work_row};
use crate::canvas::fetch::{id_text, truncate};
use crate::err::Result;
use crate::model::Ref;
use crate::out::{Cell, Row, View};
use crate::sync::{Ctx, Source, fmt_num};
use crate::util::now;
use serde_json::Value;

pub fn course(ctx: &mut Ctx, raw: &str, modules: bool, syllabus: bool) -> Result<View> {
    let sources = [Source::Courses, Source::Work];
    ctx.ensure(&sources)?;
    let course = resolve_course(ctx, raw)?.clone();
    let (now, tz) = (now(), ctx.tz());
    let mut view = View::new("course");
    fill_meta(&mut view, ctx, &sources);
    view.fields(
        "course",
        format!("{} · {}", course.label(), course.name),
        vec![
            ("ref", Cell::Text(format!("c{}", course.id))),
            ("code", Cell::Text(course.code.clone())),
            ("term", course.term.clone().into()),
            ("teachers", Cell::Text(course.teachers.join(", "))),
            ("score", if course.hide_totals { Cell::Text("hidden by teacher".into()) } else { course.score.map(|s| Cell::Text(format!("{}%{}", fmt_num(s), course.grade.as_deref().map(|g| format!(" {g}")).unwrap_or_default()))).unwrap_or(Cell::None) }),
        ],
    );
    let snap = &ctx.snap;
    let mut upcoming: Vec<_> = snap.work.iter().filter(|w| w.course == course.id && crate::state::state(w, now).unfinished()).collect();
    upcoming.sort_by_key(|w| due_ts(w));
    let more = upcoming.len().saturating_sub(8);
    view.table("todo", "STILL TO DO", upcoming.iter().take(8).map(|w| work_row(snap, w, now, &tz)).collect(), more);
    let id = course.id.clone();
    if syllabus || modules {
        let client = ctx.client()?;
        if syllabus {
            let raw: Value = client.get(&format!("/api/v1/courses/{id}"), &[("include[]", "syllabus_body".into())])?;
            let text = raw.get("syllabus_body").and_then(Value::as_str).map(|html| crate::redact::scrub_string(&crate::html::to_text(html).text)).unwrap_or_default();
            view.text("syllabus", "SYLLABUS", if text.is_empty() { "No syllabus text in Canvas (it may be a file; try `canvas find syllabus --kind file`).".into() } else { text }, true);
        }
        if modules {
            let (items, capped) = client.get_all::<Value>(&format!("/api/v1/courses/{id}/modules"), &[("include[]", "items".into()), ("per_page", "50".into())], 200)?;
            let mut rows = Vec::new();
            for module in &items {
                let name = module.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let state = module.get("state").and_then(Value::as_str).unwrap_or("").to_string();
                rows.push(Row::new().add("ref", format!("m{}", module.get("id").map(id_text).unwrap_or_default())).add("type", "MODULE").add("title", name).add("status", state));
                for item in module.get("items").and_then(Value::as_array).into_iter().flatten() {
                    let kind = item.get("type").and_then(Value::as_str).unwrap_or("");
                    let reference = item.get("html_url").and_then(Value::as_str).and_then(Ref::from_url).map(|r| r.to_string()).or_else(|| (kind == "File").then(|| format!("f{}", item.get("content_id").map(id_text).unwrap_or_default())));
                    let requirement = item.get("completion_requirement");
                    let status = requirement.map(|r| if r.get("completed").and_then(Value::as_bool) == Some(true) { "done".to_string() } else { format!("to do: {}", r.get("type").and_then(Value::as_str).unwrap_or("").replace('_', " ")) });
                    rows.push(Row::new().add("ref", reference).add("type", kind.to_lowercase()).add("title", format!("  {}", truncate(item.get("title").and_then(Value::as_str).unwrap_or(""), 70))).add("status", status));
                }
            }
            view.table("modules", "MODULES", rows, usize::from(capped));
        }
    } else {
        view.next.push(format!("canvas course c{} --modules", course.id));
        view.next.push(format!("canvas course c{} --syllabus", course.id));
    }
    Ok(view)
}
