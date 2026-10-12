//! `canvas show <ref>...`: one or more items in full, fetched on demand and never marking anything read.
use super::{course_label, fill_meta};
use crate::canvas::fetch::{id_text, truncate};
use crate::canvas::http::{Client, Job, parallel};
use crate::err::{Code, Error, Result};
use crate::model::{Ref, Snapshot};
use crate::out::{Cell, Row, View};
use crate::state::{state, weight};
use crate::sync::{Ctx, Source, fmt_num};
use crate::util::{now, parse_ts, short_when};
use serde_json::Value;

pub fn show(ctx: &mut Ctx, refs: &[String], full: bool) -> Result<View> {
    if refs.is_empty() {
        return Err(Error::usage("Name at least one ref, e.g. `canvas show a123`."));
    }
    let parsed: Vec<Ref> = refs.iter().map(|raw| Ref::parse(raw).or_else(|| Ref::from_url(raw)).ok_or_else(|| Error::usage(format!("\"{raw}\" is not a ref (a123, d7, n8, q5, f9, p45:slug, v3) or a Canvas link.")))).collect::<Result<_>>()?;
    if parsed.len() > 12 {
        return Err(Error::usage("Show at most 12 items per call."));
    }
    let sources = [Source::Courses, Source::Work, Source::Announcements];
    ctx.ensure(&sources)?;
    let mut view = View::new("show");
    fill_meta(&mut view, ctx, &sources);
    let snap = ctx.snap.clone();
    let tz = ctx.tz();
    let client = ctx.client()?;
    let jobs: Vec<Job<'_, Result<Item>>> = parsed
        .iter()
        .map(|r| {
            let r = r.clone();
            let snap = &snap;
            Box::new(move || fetch_item(client, snap, &r, full)) as Job<'_, _>
        })
        .collect();
    let results = parallel(client.concurrency(), jobs);
    let only_one = results.len() == 1;
    for (reference, result) in parsed.iter().zip(results) {
        match result {
            Ok(item) => item.render(&mut view, &snap, &tz, full),
            Err(error) if only_one => return Err(error),
            Err(error) => view.fields("error", format!("{reference}"), vec![("error", Cell::Text(format!("{} ({})", error.message, error.code.as_str())))]),
        }
    }
    Ok(view)
}

enum Item {
    Assignment { course: String, raw: Value, submission: Option<Value> },
    Discussion { course: String, raw: Value },
    Announcement { course: String, raw: Value },
    Page { course: String, raw: Value },
    File { raw: Value },
    Conversation { raw: Value },
    Course(String),
}

fn course_of(snap: &Snapshot, r: &Ref) -> Option<String> {
    match r {
        Ref::Assignment(id) => snap.work.iter().find(|w| &w.id == id).map(|w| w.course.clone()),
        Ref::Quiz(id) => snap.work.iter().find(|w| w.quiz_id.as_ref() == Some(id)).map(|w| w.course.clone()),
        Ref::Discussion(id) => snap.work.iter().find(|w| w.topic_id.as_ref() == Some(id)).map(|w| w.course.clone()).or_else(|| snap.todos.iter().find(|t| t.r#ref == format!("d{id}")).and_then(|t| t.course.clone())),
        Ref::Announcement(id) => snap.announcements.iter().find(|a| &a.id == id).map(|a| a.course.clone()),
        Ref::Page { course, .. } => Some(course.clone()),
        _ => None,
    }
}

/// Topics and quizzes need their course; when the snapshot does not know it, ask each course.
fn find_in_courses(client: &Client, snap: &Snapshot, path_for: impl Fn(&str) -> String + Sync) -> Result<(String, Value)> {
    let jobs: Vec<Job<'_, Option<(String, Value)>>> = snap
        .courses
        .iter()
        .map(|c| {
            let id = c.id.clone();
            let path = path_for(&id);
            Box::new(move || client.get::<Value>(&path, &[]).ok().map(|v| (id, v))) as Job<'_, _>
        })
        .collect();
    parallel(client.concurrency(), jobs).into_iter().flatten().next().ok_or_else(|| Error::not_found("No current course has that item."))
}

fn fetch_item(client: &Client, snap: &Snapshot, r: &Ref, full: bool) -> Result<Item> {
    match r {
        Ref::Assignment(id) => {
            let course = course_of(snap, r).ok_or_else(|| Error::not_found(format!("Assignment a{id} is not in any current course.")))?;
            assignment(client, &course, id, full)
        }
        Ref::Quiz(id) => {
            if let Some(work) = snap.work.iter().find(|w| w.quiz_id.as_ref() == Some(id)) {
                return assignment(client, &work.course, &work.id, full);
            }
            let (course, raw) = match course_of(snap, r) {
                Some(course) => (course.clone(), client.get(&format!("/api/v1/courses/{course}/quizzes/{id}"), &[])?),
                None => find_in_courses(client, snap, |c| format!("/api/v1/courses/{c}/quizzes/{id}"))?,
            };
            Ok(Item::Discussion { course, raw: quiz_as_topic(raw) })
        }
        Ref::Discussion(id) => {
            if let Some(work) = snap.work.iter().find(|w| w.topic_id.as_ref() == Some(id)) {
                let raw = client.get(&format!("/api/v1/courses/{}/discussion_topics/{id}", work.course), &[])?;
                return Ok(Item::Discussion { course: work.course.clone(), raw });
            }
            let (course, raw) = match course_of(snap, r) {
                Some(course) => (course.clone(), client.get(&format!("/api/v1/courses/{course}/discussion_topics/{id}"), &[])?),
                None => find_in_courses(client, snap, |c| format!("/api/v1/courses/{c}/discussion_topics/{id}"))?,
            };
            Ok(Item::Discussion { course, raw })
        }
        Ref::Announcement(id) => {
            let (course, raw) = match course_of(snap, r) {
                Some(course) => (course.clone(), client.get(&format!("/api/v1/courses/{course}/discussion_topics/{id}"), &[])?),
                None => find_in_courses(client, snap, |c| format!("/api/v1/courses/{c}/discussion_topics/{id}"))?,
            };
            Ok(Item::Announcement { course, raw })
        }
        Ref::Page { course, slug } => {
            let raw = client.get(&format!("/api/v1/courses/{course}/pages/{}", url::form_urlencoded::byte_serialize(slug.as_bytes()).collect::<String>()), &[])?;
            Ok(Item::Page { course: course.clone(), raw })
        }
        Ref::File(id) => Ok(Item::File { raw: client.get(&format!("/api/v1/files/{id}"), &[])? }),
        Ref::Conversation(id) => Ok(Item::Conversation { raw: client.get(&format!("/api/v1/conversations/{id}"), &[("auto_mark_as_read", "false".into())])? }),
        Ref::Course(id) => Ok(Item::Course(id.clone())),
        Ref::Module(_) => Err(Error::new(Code::Usage, "Modules are shown with their course.").fix("Run `canvas course <course> --modules`.")),
    }
}

fn assignment(client: &Client, course: &str, id: &str, full: bool) -> Result<Item> {
    let path = format!("/api/v1/courses/{course}/assignments/{id}");
    if !full {
        return Ok(Item::Assignment { course: course.into(), raw: client.get(&path, &[])?, submission: None });
    }
    let sub_path = format!("/api/v1/courses/{course}/assignments/{id}/submissions/self");
    let (raw, submission) = std::thread::scope(|scope| {
        let sub = scope.spawn(|| client.get::<Value>(&sub_path, &[("include[]", "submission_comments".into()), ("include[]", "rubric_assessment".into())]));
        let raw = client.get::<Value>(&path, &[]);
        (raw, sub.join().ok().and_then(|r| r.ok()))
    });
    Ok(Item::Assignment { course: course.into(), raw: raw?, submission })
}

fn quiz_as_topic(raw: Value) -> Value {
    serde_json::json!({ "id": raw.get("id"), "title": raw.get("title"), "message": raw.get("description"), "due_at": raw.get("due_at"), "quiz": true, "time_limit": raw.get("time_limit"), "allowed_attempts": raw.get("allowed_attempts"), "question_count": raw.get("question_count") })
}

fn s(raw: &Value, key: &str) -> Option<String> {
    raw.get(key).and_then(|v| match v {
        Value::String(text) if !text.is_empty() => Some(crate::redact::scrub_string(text)),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    })
}

fn when(raw: &Value, key: &str, tz: &jiff::tz::TimeZone) -> Cell {
    s(raw, key).as_deref().and_then(parse_ts).map(|ts| Cell::Text(short_when(ts, tz))).unwrap_or(Cell::None)
}

fn body_text(raw: &Value, key: &str) -> (String, Vec<(String, String)>) {
    let html = raw.get(key).and_then(Value::as_str).unwrap_or("");
    let doc = crate::html::to_text(html);
    (crate::redact::scrub_string(&doc.text), doc.links)
}

fn link_rows(links: &[(String, String)]) -> Vec<Row> {
    links
        .iter()
        .map(|(label, href)| {
            let reference = Ref::from_url(href).map(|r| r.to_string());
            let target = if reference.is_some() { None } else { Some(crate::redact::scrub_string(href)) };
            Row::new().add("ref", reference).add("label", truncate(label, 60)).add("url", target)
        })
        .collect()
}

impl Item {
    fn render(self, view: &mut View, snap: &Snapshot, tz: &jiff::tz::TimeZone, full: bool) {
        let now = now();
        match self {
            Item::Assignment { course, raw, submission } => {
                let id = s(&raw, "id").unwrap_or_default();
                let title = s(&raw, "name").unwrap_or_default();
                let work = snap.work.iter().find(|w| w.id == id);
                let course_obj = snap.courses.iter().find(|c| c.id == course);
                let mut pairs = vec![
                    ("ref", Cell::Text(format!("a{id}"))),
                    ("course", Cell::Text(course_label(snap, &course))),
                    ("due", when(&raw, "due_at", tz)),
                    ("available", when(&raw, "unlock_at", tz)),
                    ("closes", when(&raw, "lock_at", tz)),
                    ("points", raw.get("points_possible").and_then(Value::as_f64).into()),
                    ("weight", work.zip(course_obj).and_then(|(w, c)| weight(w, c, &snap.work)).filter(|w| *w > 0.0).map(|w| format!("{w:.1}% of course grade")).into()),
                    ("state", work.map(|w| Cell::Text(state(w, now).label().to_string())).unwrap_or(Cell::None)),
                    ("submit_as", raw.get("submission_types").and_then(Value::as_array).map(|t| t.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).into()),
                    ("file_types", raw.get("allowed_extensions").and_then(Value::as_array).filter(|a| !a.is_empty()).map(|t| t.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", ")).into()),
                ];
                let allowed = raw.get("allowed_attempts").and_then(Value::as_i64).filter(|n| *n > 0);
                let used = submission.as_ref().and_then(|s| s.get("attempt")).and_then(Value::as_i64).unwrap_or(0);
                if let Some(allowed) = allowed {
                    pairs.push(("attempts", Cell::Text(format!("{used} of {allowed} used"))));
                }
                if let Some(sub) = &submission {
                    if let Some(score) = sub.get("score").and_then(Value::as_f64) {
                        pairs.push(("score", Cell::Text(format!("{}{}", fmt_num(score), raw.get("points_possible").and_then(Value::as_f64).map(|p| format!("/{}", fmt_num(p))).unwrap_or_default()))));
                    }
                    pairs.push(("submitted", when(sub, "submitted_at", tz)));
                    if sub.get("late").and_then(Value::as_bool) == Some(true) {
                        pairs.push(("late", Cell::Text("yes".into())));
                    }
                }
                if raw.get("locked_for_user").and_then(Value::as_bool) == Some(true) {
                    pairs.push(("locked", raw.get("lock_explanation").and_then(Value::as_str).map(|t| crate::html::to_text(t).text).into()));
                }
                view.fields("item", format!("ASSIGNMENT · {title}"), pairs);
                let (text, links) = body_text(&raw, "description");
                let text = if full { text } else { truncate(&text, 1200) };
                view.text("instructions", "INSTRUCTIONS", text, true);
                if full {
                    if let Some(rubric) = raw.get("rubric").and_then(Value::as_array) {
                        let assessed = submission.as_ref().and_then(|s| s.get("rubric_assessment")).cloned().unwrap_or(Value::Null);
                        let rows = rubric
                            .iter()
                            .map(|c| {
                                let cid = s(c, "id").unwrap_or_default();
                                let got = assessed.get(&cid).and_then(|a| a.get("points")).and_then(Value::as_f64);
                                Row::new().add("criterion", s(c, "description")).add("points", c.get("points").and_then(Value::as_f64)).add("earned", got).add("details", s(c, "long_description").map(|d| truncate(&crate::html::to_text(&d).text, 200)))
                            })
                            .collect();
                        view.table("rubric", "RUBRIC", rows, 0);
                    }
                    if let Some(comments) = submission.as_ref().and_then(|s| s.get("submission_comments")).and_then(Value::as_array).filter(|c| !c.is_empty()) {
                        let rows = comments.iter().map(|c| Row::new().add("from", s(c, "author_name")).add("when", when(c, "created_at", tz)).add("comment", s(c, "comment").map(|t| truncate(&t, 600)))).collect();
                        view.table("feedback", "FEEDBACK", rows, 0);
                    }
                    if !links.is_empty() {
                        view.table("links", "LINKED IN INSTRUCTIONS", link_rows(&links), 0);
                    }
                } else {
                    view.next.push(format!("canvas show a{id} --full"));
                }
            }
            Item::Discussion { course, raw } => {
                let id = s(&raw, "id").unwrap_or_default();
                let quiz = raw.get("quiz").is_some();
                let pairs = vec![
                    ("ref", Cell::Text(format!("{}{id}", if quiz { "q" } else { "d" }))),
                    ("course", Cell::Text(course_label(snap, &course))),
                    ("posted", when(&raw, "posted_at", tz)),
                    ("due", raw.get("assignment").map(|a| when(a, "due_at", tz)).unwrap_or_else(|| when(&raw, "due_at", tz))),
                    ("replies", raw.get("discussion_subentry_count").and_then(Value::as_f64).into()),
                    ("unread", raw.get("unread_count").and_then(Value::as_f64).into()),
                    ("time_limit", s(&raw, "time_limit").map(|t| format!("{t} min")).into()),
                    ("questions", s(&raw, "question_count").into()),
                    ("attempts", s(&raw, "allowed_attempts").into()),
                ];
                view.fields("item", format!("{} · {}", if quiz { "QUIZ" } else { "DISCUSSION" }, s(&raw, "title").unwrap_or_default()), pairs);
                let (text, links) = body_text(&raw, "message");
                view.text("body", "PROMPT", if full { text } else { truncate(&text, 1200) }, true);
                if full && !links.is_empty() {
                    view.table("links", "LINKED", link_rows(&links), 0);
                }
            }
            Item::Announcement { course, raw } => {
                view.fields("item", format!("ANNOUNCEMENT · {}", s(&raw, "title").unwrap_or_default()), vec![("ref", Cell::Text(format!("n{}", s(&raw, "id").unwrap_or_default()))), ("course", Cell::Text(course_label(snap, &course))), ("posted", when(&raw, "posted_at", tz)), ("from", raw.get("author").and_then(|a| s(a, "display_name")).into())]);
                let (text, links) = body_text(&raw, "message");
                view.text("body", "MESSAGE", text, true);
                if full && !links.is_empty() {
                    view.table("links", "LINKED", link_rows(&links), 0);
                }
            }
            Item::Page { course, raw } => {
                view.fields("item", format!("PAGE · {}", s(&raw, "title").unwrap_or_default()), vec![("ref", Cell::Text(format!("p{course}:{}", s(&raw, "url").unwrap_or_default()))), ("course", Cell::Text(course_label(snap, &course))), ("updated", when(&raw, "updated_at", tz))]);
                let (text, links) = body_text(&raw, "body");
                view.text("body", "CONTENT", if full { text } else { truncate(&text, 2000) }, true);
                if !links.is_empty() {
                    view.table("links", "LINKED", link_rows(&links), 0);
                }
            }
            Item::File { raw } => {
                let size = raw.get("size").and_then(Value::as_f64).map(|b| if b >= 1_048_576.0 { format!("{:.1} MB", b / 1_048_576.0) } else { format!("{} KB", (b / 1024.0).ceil()) });
                let id = s(&raw, "id").unwrap_or_default();
                view.fields("item", format!("FILE · {}", s(&raw, "display_name").unwrap_or_default()), vec![("ref", Cell::Text(format!("f{id}"))), ("type", s(&raw, "content-type").into()), ("size", size.into()), ("updated", when(&raw, "updated_at", tz)), ("locked", raw.get("locked_for_user").and_then(Value::as_bool).filter(|l| *l).map(|_| "yes".to_string()).into())]);
            }
            Item::Conversation { raw } => {
                view.fields("item", format!("MESSAGE THREAD · {}", s(&raw, "subject").unwrap_or_default()), vec![("ref", Cell::Text(format!("v{}", s(&raw, "id").unwrap_or_default()))), ("with", raw.get("participants").and_then(Value::as_array).map(|p| p.iter().filter_map(|x| s(x, "name")).collect::<Vec<_>>().join(", ")).into())]);
                let names: std::collections::BTreeMap<String, String> = raw.get("participants").and_then(Value::as_array).map(|p| p.iter().filter_map(|x| Some((id_text(x.get("id")?), s(x, "name")?))).collect()).unwrap_or_default();
                let rows = raw.get("messages").and_then(Value::as_array).map(|m| m.iter().take(20).map(|msg| Row::new().add("from", msg.get("author_id").map(id_text).and_then(|id| names.get(&id).cloned())).add("when", when(msg, "created_at", tz)).add("message", s(msg, "body").map(|b| truncate(&b, 800)))).collect()).unwrap_or_default();
                view.table("messages", "MESSAGES (newest first)", rows, 0);
            }
            Item::Course(id) => {
                view.fields("item", "COURSE", vec![("ref", Cell::Text(format!("c{id}"))), ("course", Cell::Text(course_label(snap, &id)))]);
                view.next.push(format!("canvas course c{id}"));
            }
        }
    }
}

/// `canvas get f9 f10 --to ./bio`: download files, never printing signed links.
pub fn get(ctx: &mut Ctx, refs: &[String], to: &std::path::Path) -> Result<View> {
    let ids: Vec<String> = refs
        .iter()
        .map(|raw| match Ref::parse(raw).or_else(|| Ref::from_url(raw)) {
            Some(Ref::File(id)) => Ok(id),
            _ => Err(Error::usage(format!("\"{raw}\" is not a file ref (f123) or Canvas file link."))),
        })
        .collect::<Result<_>>()?;
    if ids.len() > 20 {
        return Err(Error::usage("Download at most 20 files per call."));
    }
    // Downloads land only inside the working folder (or the temp folder), never in ~/.ssh and friends.
    std::fs::create_dir_all(to)?;
    let target = std::fs::canonicalize(to)?;
    let allowed = [std::env::current_dir().ok(), Some(std::env::temp_dir())].into_iter().flatten().filter_map(|d| std::fs::canonicalize(d).ok()).any(|root| target.starts_with(&root));
    let hidden = target.components().any(|c| matches!(c, std::path::Component::Normal(n) if n.to_string_lossy().starts_with('.')));
    if !allowed || hidden {
        return Err(Error::new(Code::PermissionDenied, format!("{} is outside the current folder; downloads go only into the working folder.", to.display())).fix("Use a folder inside the current directory, e.g. --to ./canvas-files"));
    }
    let to = target.as_path();
    let client = ctx.client()?;
    let mut rows = Vec::new();
    for id in ids {
        let meta: Value = client.get(&format!("/api/v1/files/{id}"), &[])?;
        if meta.get("locked_for_user").and_then(Value::as_bool) == Some(true) {
            rows.push(Row::new().add("ref", format!("f{id}")).add("status", "locked in Canvas").add("path", Cell::None));
            continue;
        }
        let name = safe_filename(meta.get("display_name").or_else(|| meta.get("filename")).and_then(Value::as_str).unwrap_or("download"));
        let dest = unique_path(&to.join(&name));
        let source = meta.get("url").and_then(Value::as_str).and_then(|u| url::Url::parse(u).ok()).unwrap_or(client.url(&format!("/api/v1/files/{id}/download"), &[])?);
        let bytes = client.download(&source, &dest)?;
        rows.push(Row::new().add("ref", format!("f{id}")).add("status", format!("{} KB", bytes.div_ceil(1024))).add("path", dest.display().to_string()));
    }
    let mut view = View::new("get");
    view.when = super::header_when(&ctx.tz());
    view.table("files", "DOWNLOADED", rows, 0);
    view.next.push("Read the files with your own file tools.".into());
    Ok(view)
}

fn safe_filename(raw: &str) -> String {
    let cleaned: String = raw.chars().map(|c| if c.is_alphanumeric() || " ._-()".contains(c) { c } else { '_' }).collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    if cleaned.is_empty() { "download".into() } else { cleaned.chars().take(120).collect() }
}

fn unique_path(path: &std::path::Path) -> std::path::PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("download");
    let ext = path.extension().and_then(|s| s.to_str()).map(|e| format!(".{e}")).unwrap_or_default();
    (2..1000).map(|n| path.with_file_name(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or_else(|| path.to_path_buf())
}
