//! Canvas writes for students: what each operation checks before, sends, and reads back after.
use super::fetch::id_text;
use super::http::Client;
use crate::err::{Code, Error, Result};
use crate::util::{now, parse_ts, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

pub const MAX_UPLOAD: u64 = 100 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    Submit,
    Comment,
    Reply,
    Message,
    Done,
    Undone,
    Note,
}

impl Op {
    pub fn name(&self) -> &'static str {
        match self {
            Op::Submit => "submit",
            Op::Comment => "comment",
            Op::Reply => "reply",
            Op::Message => "message",
            Op::Done => "done",
            Op::Undone => "undone",
            Op::Note => "note",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct FileStamp {
    pub path: String,
    pub name: String,
    pub bytes: u64,
    pub sha256: String,
    pub content_type: String,
}

impl FileStamp {
    pub fn read(path: &Path) -> Result<(FileStamp, Vec<u8>)> {
        crate::config::check_sendable_path(path)?;
        let meta = std::fs::symlink_metadata(path).map_err(|_| Error::usage(format!("{} does not exist.", path.display())))?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(Error::usage("The upload must be a regular file (not a folder or symbolic link)."));
        }
        if meta.len() > MAX_UPLOAD {
            return Err(Error::usage("Files over 100 MB must be uploaded in Canvas directly."));
        }
        let bytes = std::fs::read(path)?;
        let absolute = std::fs::canonicalize(path)?;
        let name = absolute.file_name().and_then(|n| n.to_str()).unwrap_or("upload").to_string();
        Ok((FileStamp { path: absolute.display().to_string(), content_type: content_type(&name).into(), name, bytes: bytes.len() as u64, sha256: sha256_hex(&bytes) }, bytes))
    }
}

fn content_type(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => "application/pdf",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "txt" | "md" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        "zip" => "application/zip",
        "py" | "java" | "c" | "cpp" | "rs" | "js" | "ts" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Everything a write needs, frozen at prepare time.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Payload {
    pub course: Option<String>,
    /// Assignment, topic, or planner override target id.
    pub target: Option<String>,
    pub text: Option<String>,
    pub url: Option<String>,
    pub file: Option<FileStamp>,
    /// (user id, display name)
    pub recipients: Vec<(String, String)>,
    pub subject: Option<String>,
    pub date: Option<String>,
    pub title: Option<String>,
}

/// What prepare learned from Canvas, used to describe the change and to detect drift at commit.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Before {
    pub digest: String,
    pub label: String,
    pub details: Vec<(String, String)>,
    pub attempt: u32,
    pub override_id: Option<String>,
    /// Comments on the submission before a comment op, so verification needs a new one.
    #[serde(default)]
    pub comments: u32,
}

pub fn preflight(client: &Client, op: &Op, p: &Payload) -> Result<Before> {
    let course = p.course.as_deref().unwrap_or_default();
    let target = p.target.as_deref().unwrap_or_default();
    match op {
        Op::Submit => {
            let a: Value = client.get(&format!("/api/v1/courses/{course}/assignments/{target}"), &[("include[]", "submission".into()), ("include[]", "can_submit".into())])?;
            gate_submission(&a, p)?;
            let sub = a.get("submission");
            let attempt = sub.and_then(|s| s.get("attempt")).and_then(Value::as_u64).unwrap_or(0) as u32;
            let allowed = a.get("allowed_attempts").and_then(Value::as_i64).filter(|n| *n > 0);
            let mut details = vec![(
                "attempt".into(),
                match allowed {
                    Some(n) => format!("{} of {n}", attempt + 1),
                    None => format!("{}", attempt + 1),
                },
            )];
            if let Some(due) = a.get("due_at").and_then(Value::as_str) {
                details.push(("due".into(), due.to_string()));
            }
            details.push(("effect".into(), "the instructor will see this submission; it cannot be withdrawn".into()));
            let digest = digest(&[a.get("updated_at"), a.get("lock_at"), a.get("due_at"), sub.and_then(|s| s.get("attempt")), sub.and_then(|s| s.get("workflow_state"))]);
            Ok(Before { digest, label: a.get("name").and_then(Value::as_str).unwrap_or("").into(), details, attempt, override_id: None, comments: 0 })
        }
        Op::Comment => {
            let a: Value = client.get(&format!("/api/v1/courses/{course}/assignments/{target}"), &[])?;
            let sub: Value = client.get(&format!("/api/v1/courses/{course}/assignments/{target}/submissions/self"), &[("include[]", "submission_comments".into())])?;
            let attempt = sub.get("attempt").and_then(Value::as_u64).unwrap_or(0) as u32;
            let comments = sub.get("submission_comments").and_then(Value::as_array).map_or(0, |c| c.len() as u32);
            Ok(Before { digest: digest(&[a.get("id")]), label: a.get("name").and_then(Value::as_str).unwrap_or("").into(), details: vec![("effect".into(), "a submission comment the instructor will see".into())], attempt, override_id: None, comments })
        }
        Op::Reply => {
            let t: Value = client.get(&format!("/api/v1/courses/{course}/discussion_topics/{target}"), &[])?;
            if t.get("locked_for_user").and_then(Value::as_bool) == Some(true) || t.get("locked").and_then(Value::as_bool) == Some(true) {
                return Err(Error::new(Code::PermissionDenied, "That discussion is locked for replies."));
            }
            let audience = if t.get("is_announcement").and_then(Value::as_bool) == Some(true) { "a reply to an announcement" } else { "a discussion post visible to the class" };
            Ok(Before { digest: digest(&[t.get("id"), t.get("locked")]), label: t.get("title").and_then(Value::as_str).unwrap_or("").into(), details: vec![("effect".into(), audience.into())], attempt: 0, override_id: None, comments: 0 })
        }
        Op::Message => {
            let names: Vec<&str> = p.recipients.iter().map(|(_, n)| n.as_str()).collect();
            Ok(Before { digest: String::new(), label: p.subject.clone().unwrap_or_default(), details: vec![("to".into(), names.join(", ")), ("effect".into(), "a Canvas inbox message".into())], attempt: 0, override_id: None, comments: 0 })
        }
        Op::Done | Op::Undone => {
            let a: Value = client.get(&format!("/api/v1/courses/{course}/assignments/{target}"), &[])?;
            let overrides: Vec<Value> = client.get_all("/api/v1/planner/overrides", &[("per_page", "100".into())], 2000)?.0;
            let existing = overrides.iter().find(|o| o.get("plannable_type").and_then(Value::as_str) == Some("assignment") && o.get("plannable_id").map(id_text).as_deref() == Some(target)).and_then(|o| o.get("id")).map(id_text);
            let effect = if *op == Op::Done { "marks it done in your planner (only you see this)" } else { "marks it not done in your planner" };
            Ok(Before { digest: String::new(), label: a.get("name").and_then(Value::as_str).unwrap_or("").into(), details: vec![("effect".into(), effect.into())], attempt: 0, override_id: existing, comments: 0 })
        }
        Op::Note => Ok(Before { digest: String::new(), label: p.title.clone().unwrap_or_default(), details: vec![("date".into(), p.date.clone().unwrap_or_default()), ("effect".into(), "a personal planner note (only you see this)".into())], attempt: 0, override_id: None, comments: 0 }),
    }
}

fn digest(values: &[Option<&Value>]) -> String {
    sha256_hex(serde_json::to_string(values).unwrap_or_default().as_bytes())[..16].to_string()
}

fn gate_submission(a: &Value, p: &Payload) -> Result<()> {
    let refuse = |why: String| Error::new(Code::PermissionDenied, why);
    let ts = |key: &str| a.get(key).and_then(Value::as_str).and_then(parse_ts);
    if a.get("locked_for_user").and_then(Value::as_bool) == Some(true) {
        return Err(refuse("Canvas has this assignment locked for you.".into()));
    }
    if ts("unlock_at").is_some_and(|t| t > now()) {
        return Err(refuse("This assignment is not open for submissions yet.".into()));
    }
    if ts("lock_at").is_some_and(|t| t <= now()) {
        return Err(refuse("This assignment is closed for submissions.".into()));
    }
    if a.get("can_submit").and_then(Value::as_bool) == Some(false) {
        return Err(refuse("Canvas says this assignment cannot accept a submission from you right now.".into()));
    }
    if let Some(allowed) = a.get("allowed_attempts").and_then(Value::as_i64).filter(|n| *n > 0) {
        let used = a.get("submission").and_then(|s| s.get("attempt")).and_then(Value::as_i64).unwrap_or(0);
        if used >= allowed {
            return Err(refuse(format!("All {allowed} allowed attempts are used.")));
        }
    }
    let types: Vec<&str> = a.get("submission_types").and_then(Value::as_array).map(|t| t.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let wanted = if p.file.is_some() {
        "online_upload"
    } else if p.url.is_some() {
        "online_url"
    } else {
        "online_text_entry"
    };
    if !types.contains(&wanted) {
        return Err(refuse(format!("This assignment does not accept {wanted} (it accepts: {}).", types.join(", "))));
    }
    if let Some(file) = &p.file
        && let Some(allowed) = a.get("allowed_extensions").and_then(Value::as_array).filter(|a| !a.is_empty())
    {
        let ext = file.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if !allowed.iter().filter_map(Value::as_str).any(|e| e.trim_start_matches('.').eq_ignore_ascii_case(&ext)) {
            return Err(refuse(format!("Canvas only accepts these file types here: {}.", allowed.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(", "))));
        }
    }
    Ok(())
}

/// Send the write. Errors that mean "Canvas definitely did not apply it" keep their code;
/// anything else is reported as uncertain by the caller.
pub fn apply(client: &Client, op: &Op, p: &Payload, before: &Before, file_bytes: Option<Vec<u8>>) -> Result<Value> {
    let course = p.course.as_deref().unwrap_or_default();
    let target = p.target.as_deref().unwrap_or_default();
    match op {
        Op::Submit => {
            let submission = if let (Some(file), Some(bytes)) = (&p.file, file_bytes) {
                let id = upload(client, course, target, file, bytes)?;
                json!({"submission_type": "online_upload", "file_ids": [id]})
            } else if let Some(url) = &p.url {
                json!({"submission_type": "online_url", "url": url})
            } else {
                json!({"submission_type": "online_text_entry", "body": text_to_html(p.text.as_deref().unwrap_or(""))})
            };
            client.write("POST", &format!("/api/v1/courses/{course}/assignments/{target}/submissions"), &json!({ "submission": submission }))
        }
        Op::Comment => client.write("PUT", &format!("/api/v1/courses/{course}/assignments/{target}/submissions/self"), &json!({"comment": {"text_comment": p.text, "attempt": before.attempt.max(1)}})),
        Op::Reply => client.write("POST", &format!("/api/v1/courses/{course}/discussion_topics/{target}/entries"), &json!({"message": text_to_html(p.text.as_deref().unwrap_or(""))})),
        Op::Message => {
            let ids: Vec<&str> = p.recipients.iter().map(|(id, _)| id.as_str()).collect();
            let mut body = json!({"recipients": ids, "subject": p.subject, "body": p.text, "force_new": true, "group_conversation": ids.len() > 1});
            if let Some(course) = &p.course {
                body["context_code"] = json!(format!("course_{course}"));
            }
            client.write("POST", "/api/v1/conversations", &body)
        }
        Op::Done | Op::Undone => {
            let complete = *op == Op::Done;
            match &before.override_id {
                Some(id) => client.write("PUT", &format!("/api/v1/planner/overrides/{id}"), &json!({"marked_complete": complete})),
                None => client.write("POST", "/api/v1/planner/overrides", &json!({"plannable_type": "assignment", "plannable_id": target, "marked_complete": complete})),
            }
        }
        Op::Note => {
            let mut body = json!({"title": p.title, "details": p.text, "todo_date": p.date});
            if let Some(course) = &p.course {
                body["course_id"] = json!(course);
            }
            client.write("POST", "/api/v1/planner_notes", &body)
        }
    }
}

/// Canvas's three-step upload: reserve, send bytes to storage, confirm.
fn upload(client: &Client, course: &str, assignment: &str, file: &FileStamp, bytes: Vec<u8>) -> Result<String> {
    let reserve = client.write("POST", &format!("/api/v1/courses/{course}/assignments/{assignment}/submissions/self/files"), &json!({"name": file.name, "size": file.bytes, "content_type": file.content_type, "on_duplicate": "rename"}))?;
    let upload_url = reserve.get("upload_url").and_then(Value::as_str).ok_or_else(|| Error::new(Code::Unavailable, "Canvas did not return an upload address."))?;
    let upload_url = url::Url::parse(upload_url).map_err(|_| Error::new(Code::Unavailable, "Canvas returned an invalid upload address."))?;
    let boundary = format!("canvas-{}", crate::util::random_hex(12));
    let mut body = Vec::with_capacity(bytes.len() + 2048);
    if let Some(params) = reserve.get("upload_params").and_then(Value::as_object) {
        for (key, value) in params {
            let value = match value {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{key}\"\r\n\r\n{value}\r\n").as_bytes());
        }
    }
    let safe_name = file.name.replace(['"', '\r', '\n'], "_");
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{safe_name}\"\r\nContent-Type: {}\r\n\r\n", file.content_type).as_bytes());
    body.extend_from_slice(&bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let (status, location, response) = client.upload(&upload_url, &format!("multipart/form-data; boundary={boundary}"), body)?;
    let confirmed: Value = match (status, location) {
        (300..=399 | 201, Some(location)) => {
            let confirm = upload_url.join(&location).map_err(|_| Error::new(Code::Unavailable, "Canvas returned an invalid upload confirmation."))?;
            if !client.same_origin(&confirm) {
                return Err(Error::new(Code::Unavailable, "The upload confirmation pointed outside Canvas."));
            }
            client.get_url(&confirm)?
        }
        (200..=299, _) => serde_json::from_slice(&response).unwrap_or(Value::Null),
        (code, _) => return Err(Error::new(Code::Usage, format!("The file storage refused the upload (HTTP {code})."))),
    };
    confirmed.get("id").map(id_text).filter(|id| !id.is_empty()).ok_or_else(|| Error::new(Code::Unavailable, "Canvas stored the file but did not confirm it."))
}

/// Read Canvas back and confirm the change is really there.
pub fn verify(client: &Client, op: &Op, p: &Payload, before: &Before, response: &Value) -> Result<String> {
    let course = p.course.as_deref().unwrap_or_default();
    let target = p.target.as_deref().unwrap_or_default();
    let fail = |why: &str| Err(Error::uncertain(format!("Canvas accepted the request but the readback did not confirm it ({why}).")));
    match op {
        Op::Submit => {
            let sub: Value = client.get(&format!("/api/v1/courses/{course}/assignments/{target}/submissions/self"), &[])?;
            let state = sub.get("workflow_state").and_then(Value::as_str).unwrap_or("");
            let attempt = sub.get("attempt").and_then(Value::as_u64).unwrap_or(0) as u32;
            if matches!(state, "submitted" | "pending_review" | "graded") && attempt > before.attempt { Ok(format!("attempt {attempt} is in Canvas ({state})")) } else { fail("no new submission attempt") }
        }
        Op::Comment => {
            let sub: Value = client.get(&format!("/api/v1/courses/{course}/assignments/{target}/submissions/self"), &[("include[]", "submission_comments".into())])?;
            let expected = p.text.as_deref().unwrap_or("").trim();
            let list = sub.get("submission_comments").and_then(Value::as_array);
            let grew = list.is_some_and(|c| c.len() as u32 > before.comments);
            let found = grew && list.is_some_and(|c| c.iter().any(|c| c.get("comment").and_then(Value::as_str).is_some_and(|t| t.trim() == expected)));
            if found { Ok("comment is visible on the submission".into()) } else { fail("comment not found") }
        }
        Op::Reply => {
            let id = response.get("id").map(id_text).unwrap_or_default();
            let entries: Vec<Value> = client.get(&format!("/api/v1/courses/{course}/discussion_topics/{target}/entries"), &[("per_page", "100".into())])?;
            if !id.is_empty() && entries.iter().any(|e| e.get("id").map(id_text).as_deref() == Some(id.as_str())) { Ok(format!("reply {id} is posted")) } else { fail("reply not listed") }
        }
        Op::Message => {
            let ids: Vec<String> = match response {
                Value::Array(items) => items.iter().filter_map(|c| c.get("id").map(id_text)).collect(),
                other => other.get("id").map(id_text).into_iter().collect(),
            };
            let Some(id) = ids.first() else { return fail("no conversation returned") };
            let conversation: Value = client.get(&format!("/api/v1/conversations/{id}"), &[("auto_mark_as_read", "false".into())])?;
            let expected: String = p.text.as_deref().unwrap_or("").chars().take(80).collect();
            let found = conversation.get("messages").and_then(Value::as_array).is_some_and(|m| m.iter().any(|m| m.get("body").and_then(Value::as_str).is_some_and(|b| b.contains(expected.trim()))));
            if found { Ok(format!("message sent (conversation v{id})")) } else { fail("message text not found") }
        }
        Op::Done | Op::Undone => {
            let id = response.get("id").map(id_text).or_else(|| before.override_id.clone()).unwrap_or_default();
            let current: Value = client.get(&format!("/api/v1/planner/overrides/{id}"), &[])?;
            let want = *op == Op::Done;
            if current.get("marked_complete").and_then(Value::as_bool) == Some(want) { Ok(format!("planner shows it as {}", if want { "done" } else { "not done" })) } else { fail("planner state unchanged") }
        }
        Op::Note => {
            let id = response.get("id").map(id_text).unwrap_or_default();
            let note: Value = client.get(&format!("/api/v1/planner_notes/{id}"), &[])?;
            if note.get("title").and_then(Value::as_str) == p.title.as_deref() { Ok(format!("planner note {id} saved")) } else { fail("note not found") }
        }
    }
}

/// Plain text to minimal HTML paragraphs (Canvas stores rich text).
pub fn text_to_html(text: &str) -> String {
    let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    text.split("\n\n").filter(|p| !p.trim().is_empty()).map(|p| format!("<p>{}</p>", escape(p.trim()).replace('\n', "<br>"))).collect()
}

/// Codes that mean Canvas refused the write before applying it.
pub fn definitely_rejected(error: &Error) -> bool {
    matches!(error.code, Code::Usage | Code::NotFound | Code::PermissionDenied | Code::AuthInvalid | Code::AuthRequired | Code::RateLimited | Code::NetworkBlocked | Code::WritesDisabled)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_becomes_safe_paragraphs() {
        assert_eq!(text_to_html("Hi <b>\n\nSecond\nline"), "<p>Hi &lt;b&gt;</p><p>Second<br>line</p>");
        assert_eq!(content_type("Report.PDF"), "application/pdf");
    }
}
