//! Two-phase writes. `prepare` checks Canvas and saves a single-use plan; `commit` replays exactly
//! that plan after the person approves it. The commit line names what it does, so the host's own
//! approval prompt (Claude Code, Codex, OpenClaw) shows the action, not an opaque token.
use crate::canvas::write::{self, Before, FileStamp, Op, Payload};
use crate::err::{Code, Error, Result};
use crate::model::Ref;
use crate::out::{Cell, Row, View};
use crate::sync::{Ctx, Source};
use crate::util::{now_s, random_hex, sha256_hex};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

const SCHEMA: u32 = 2;
const TTL_SECONDS: i64 = 15 * 60;
const CLAIM_STALE_SECONDS: u64 = 30 * 60;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Plan {
    pub schema: u32,
    pub token: String,
    pub summary: String,
    pub op: Op,
    pub profile: String,
    pub base_url: String,
    pub user_id: String,
    pub created: i64,
    pub expires: i64,
    pub nonce: String,
    pub payload: Payload,
    pub before: Before,
    /// pending → uncertain (write sent) → done; or rejected.
    pub state: String,
}

impl Plan {
    fn fingerprint(&self) -> String {
        let mut copy = self.clone();
        copy.token.clear();
        copy.state.clear();
        sha256_hex(serde_json::to_string(&copy).unwrap_or_default().as_bytes())
    }
}

pub struct Request {
    pub op: Op,
    pub target: Option<String>,
    pub text: Option<String>,
    pub text_file: Option<PathBuf>,
    pub url: Option<String>,
    pub file: Option<PathBuf>,
    pub to: Vec<String>,
    pub subject: Option<String>,
    pub date: Option<String>,
    pub title: Option<String>,
    pub course: Option<String>,
}

fn read_text(text: Option<String>, file: Option<PathBuf>) -> Result<Option<String>> {
    let text = match (text, file) {
        (Some(_), Some(_)) => return Err(Error::usage("Use --text or --text-file, not both.")),
        (Some(text), None) => Some(text),
        (None, Some(path)) if path.as_os_str() == "-" => {
            let mut buffer = String::new();
            std::io::Read::read_to_string(&mut std::io::stdin(), &mut buffer)?;
            Some(buffer)
        }
        (None, Some(path)) => {
            let path = crate::config::check_sendable_path(&path)?;
            Some(std::fs::read_to_string(&path).map_err(|_| Error::usage(format!("Could not read {} as text.", path.display())))?)
        }
        (None, None) => None,
    };
    let text = text.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    if text.as_ref().is_some_and(|t| t.len() > 64 * 1024) {
        return Err(Error::usage("Text is over 64 KB; attach it as a file instead."));
    }
    Ok(text)
}

/// Words that describe the change in the commit line: shell-safe, short, human-readable.
fn commit_summary(op: &Op, target: Option<&str>, p: &Payload) -> String {
    let words = |t: &Option<String>| t.as_deref().map_or(0, |t| t.split_whitespace().count());
    let detail = match op {
        Op::Submit => match (&p.file, &p.url) {
            (Some(f), _) => format!("file {} {}KB", f.name, f.bytes.div_ceil(1024)),
            (None, Some(_)) => "link".to_string(),
            _ => format!("text {} words", words(&p.text)),
        },
        Op::Comment | Op::Reply => format!("{} words", words(&p.text)),
        Op::Message => format!("to {} {} words", p.recipients.iter().map(|(_, n)| n.split_whitespace().next().unwrap_or("")).collect::<Vec<_>>().join(","), words(&p.text)),
        Op::Note => format!("{} {}", p.date.as_deref().unwrap_or(""), p.title.as_deref().unwrap_or("")),
        Op::Done | Op::Undone => String::new(),
    };
    let raw = format!("{} {} {}", op.name(), target.unwrap_or(""), detail);
    let safe: String = raw.chars().map(|c| if c.is_alphanumeric() || " ._:,/-".contains(c) { c } else { '_' }).collect();
    safe.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect()
}

fn plans_dir(ctx: &Ctx) -> Result<PathBuf> {
    let dir = ctx.store.writable_dir()?.join("plans");
    std::fs::create_dir_all(&dir)?;
    crate::config::restrict(&dir, 0o700);
    Ok(dir)
}

fn find_plan(ctx: &Ctx, token: &str) -> Result<(PathBuf, Plan)> {
    let candidates = [crate::config::state_dir(&ctx.active.profile.name), Some(crate::config::fallback_state_dir(&ctx.active.profile.name))];
    for dir in candidates.into_iter().flatten() {
        let path = dir.join("plans").join(format!("{token}.json"));
        if let Ok(bytes) = std::fs::read(&path) {
            let plan: Plan = serde_json::from_slice(&bytes).map_err(|_| Error::new(Code::PlanInvalid, "That plan file is damaged.").fix("Run `canvas prepare …` again."))?;
            return Ok((path, plan));
        }
    }
    Err(Error::new(Code::PlanInvalid, "No plan with that token (it may have expired or belong to another profile).").fix("Run `canvas prepare …` again and get fresh approval."))
}

fn save(path: &Path, plan: &Plan) -> Result<()> {
    crate::config::write_owner_only(path, &serde_json::to_vec_pretty(plan)?)
}

fn resolve_target(ctx: &mut Ctx, op: &Op, raw: Option<&str>) -> Result<(Option<String>, Option<String>, Option<String>)> {
    let needs_target = !matches!(op, Op::Message | Op::Note);
    let Some(raw) = raw else {
        return if needs_target { Err(Error::usage(format!("`canvas prepare {}` needs a target ref.", op.name()))) } else { Ok((None, None, None)) };
    };
    let reference = Ref::parse(raw).or_else(|| Ref::from_url(raw)).ok_or_else(|| Error::usage(format!("\"{raw}\" is not a ref.")))?;
    ctx.ensure(&[Source::Courses, Source::Work])?;
    let snap = &ctx.snap;
    match (op, &reference) {
        (Op::Submit | Op::Comment | Op::Done | Op::Undone, Ref::Assignment(id)) => {
            let work = snap.work.iter().find(|w| &w.id == id).ok_or_else(|| Error::not_found(format!("a{id} is not in a current course.")))?;
            Ok((Some(work.course.clone()), Some(id.clone()), Some(reference.to_string())))
        }
        (Op::Submit | Op::Comment | Op::Done | Op::Undone, Ref::Quiz(_)) => Err(Error::usage("Quizzes are taken in Canvas itself; this tool never submits quizzes or tests.")),
        (Op::Reply, Ref::Discussion(id) | Ref::Announcement(id)) => {
            let course = snap.work.iter().find(|w| w.topic_id.as_ref() == Some(id)).map(|w| w.course.clone()).or_else(|| snap.announcements.iter().find(|a| &a.id == id).map(|a| a.course.clone())).or_else(|| snap.todos.iter().find(|t| t.r#ref == format!("d{id}")).and_then(|t| t.course.clone()));
            let course = course.ok_or_else(|| Error::not_found(format!("d{id} is not a discussion this tool has seen; open it with `canvas show d{id}` first.")))?;
            Ok((Some(course), Some(id.clone()), Some(reference.to_string())))
        }
        (Op::Reply, Ref::Assignment(id)) => {
            let work = snap.work.iter().find(|w| &w.id == id && w.topic_id.is_some()).ok_or_else(|| Error::usage(format!("a{id} is not a graded discussion; reply needs a d-ref.")))?;
            Ok((Some(work.course.clone()), work.topic_id.clone(), Some(format!("d{}", work.topic_id.clone().unwrap_or_default()))))
        }
        _ => Err(Error::usage(format!("`{}` does not work on {reference}.", op.name()))),
    }
}

/// (user id, display name) pairs, plus the course they came from.
type Recipients = (Vec<(String, String)>, Option<String>);

fn resolve_recipients(ctx: &mut Ctx, to: &[String]) -> Result<Recipients> {
    let mut out = Vec::new();
    let mut course_ctx = None;
    for raw in to {
        if let Some(course) = raw.strip_prefix("teachers:") {
            ctx.ensure(&[Source::Courses])?;
            let course = crate::views::resolve_course(ctx, course)?.id.clone();
            let client = ctx.client()?;
            let people: Vec<serde_json::Value> = client.get(&format!("/api/v1/courses/{course}/users"), &[("enrollment_type[]", "teacher".into()), ("per_page", "20".into())])?;
            for person in people {
                out.push((crate::canvas::fetch::id_text(&person["id"]), person.get("name").and_then(|n| n.as_str()).unwrap_or("teacher").to_string()));
            }
            course_ctx = Some(course);
        } else if raw.bytes().all(|b| b.is_ascii_digit()) && !raw.is_empty() {
            out.push((raw.clone(), format!("user {raw}")));
        } else {
            return Err(Error::usage(format!("--to {raw}: use teachers:<course> or a Canvas user id.")));
        }
    }
    if out.is_empty() {
        return Err(Error::usage("A message needs at least one recipient (--to teachers:BIO)."));
    }
    if out.len() > 20 {
        return Err(Error::usage("Messages are limited to 20 recipients."));
    }
    Ok((out, course_ctx))
}

pub fn prepare(ctx: &mut Ctx, request: Request) -> Result<View> {
    let op = request.op.clone();
    let text = read_text(request.text, request.text_file)?;
    let (course, target, display) = resolve_target(ctx, &op, request.target.as_deref())?;
    let mut payload = Payload { course, target, text, url: request.url, subject: request.subject, date: request.date, title: request.title, ..Default::default() };
    match op {
        Op::Submit => {
            let given = [payload.text.is_some(), payload.url.is_some(), request.file.is_some()].iter().filter(|x| **x).count();
            if given != 1 {
                return Err(Error::usage("submit needs exactly one of --text/--text-file, --url, or --file."));
            }
            if let Some(url) = &payload.url
                && !(url.starts_with("https://") || url.starts_with("http://"))
            {
                return Err(Error::usage("--url must be an http(s) link."));
            }
            if let Some(path) = &request.file {
                payload.file = Some(FileStamp::read(path)?.0);
            }
        }
        Op::Comment | Op::Reply if payload.text.is_none() => return Err(Error::usage(format!("{} needs --text or --text-file.", op.name()))),
        Op::Message => {
            if payload.text.is_none() || payload.subject.as_deref().is_none_or(|s| s.trim().is_empty()) {
                return Err(Error::usage("message needs --subject and --text (or --text-file)."));
            }
            let (recipients, course) = resolve_recipients(ctx, &request.to)?;
            payload.recipients = recipients;
            payload.course = request.course.as_deref().map(|c| crate::views::resolve_course(ctx, c).map(|c| c.id.clone())).transpose()?.or(course);
        }
        Op::Note => {
            let tz = ctx.tz();
            let day = crate::views::parse_day(payload.date.as_deref().ok_or_else(|| Error::usage("note needs --date"))?, &tz)?;
            payload.date = Some(crate::views::start_of(day, &tz).to_string());
            if payload.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
                return Err(Error::usage("note needs --title."));
            }
            payload.course = request.course.as_deref().map(|c| crate::views::resolve_course(ctx, c).map(|c| c.id.clone())).transpose()?;
        }
        _ => {}
    }
    let profile = ctx.active.profile.clone();
    let client = ctx.client()?;
    let user = crate::canvas::fetch::user(client)?;
    let before = write::preflight(client, &op, &payload)?;
    let created = now_s();
    let mut plan = Plan { schema: SCHEMA, token: String::new(), summary: commit_summary(&op, display.as_deref(), &payload), op: op.clone(), profile: profile.name.clone(), base_url: profile.base_url.clone(), user_id: user.id, created, expires: created + TTL_SECONDS, nonce: random_hex(16), payload, before, state: "pending".into() };
    plan.token = format!("p_{}", &plan.fingerprint()[..20]);
    save(&plans_dir(ctx)?.join(format!("{}.json", plan.token)), &plan)?;
    let tz = ctx.tz();
    let mut view = View::new("prepare");
    view.when = crate::views::header_when(&tz);
    let course_label = plan.payload.course.as_deref().map(|c| crate::views::course_label(&ctx.snap, c));
    let mut pairs = vec![("action", Cell::Text(plan.summary.clone())), ("target", Cell::Text(format!("{}{}", course_label.map(|c| format!("{c} · ")).unwrap_or_default(), plan.before.label)))];
    for (key, value) in &plan.before.details {
        let value = if key == "due" { value.parse().ok().map(|ts| crate::util::short_when(ts, &tz)).unwrap_or_else(|| value.clone()) } else { value.clone() };
        pairs.push((static_key(key), Cell::Text(value)));
    }
    if let Some(file) = &plan.payload.file {
        pairs.push(("file", Cell::Text(format!("{} · {} KB · {} · sha256 {}", file.path, file.bytes.div_ceil(1024), file.content_type, &file.sha256[..12]))));
    }
    if let Some(url) = &plan.payload.url {
        pairs.push(("url", Cell::Text(url.clone())));
    }
    if let Some(subject) = &plan.payload.subject {
        pairs.push(("subject", Cell::Text(subject.clone())));
    }
    pairs.push(("expires", Cell::Text(crate::util::short_when(jiff::Timestamp::from_second(plan.expires).unwrap_or(crate::util::now()), &tz))));
    view.fields("preview", "PREVIEW (nothing has changed in Canvas)", pairs);
    if let Some(text) = &plan.payload.text {
        pairs_text_note(&mut view, text);
        view.text("text", "TEXT TO SEND (complete)", crate::redact::scrub_string(text), false);
    }
    if !ctx.active.writes_allowed() {
        view.warnings.push("Canvas writes are OFF for this profile. The user must run `canvas config writes on` in their own terminal before this can be committed.".into());
    }
    let commit = format!("canvas commit {} '{}'", plan.token, plan.summary);
    view.next.push(format!("Show this preview to the user. Only after they approve this exact preview, run: {commit}"));
    view.cursor = None;
    view.blocks.push(crate::out::Block::Fields { name: "commit", title: String::new(), pairs: vec![("token", Cell::Text(plan.token.clone())), ("command", Cell::Text(commit))] });
    Ok(view)
}

fn pairs_text_note(view: &mut View, text: &str) {
    let redacted = crate::redact::scrub_string(text);
    if redacted != text {
        view.warnings.push("The text contains something that looks like a credential or signed link (shown redacted). Remove it before sending.".into());
    }
    view.fields("text_info", "", vec![("text_size", Cell::Text(format!("{} words · {} bytes · sha256 {}", text.split_whitespace().count(), text.len(), &sha256_hex(text.as_bytes())[..12])))]);
}

fn static_key(key: &str) -> &'static str {
    match key {
        "attempt" => "attempt",
        "due" => "due",
        "effect" => "effect",
        "to" => "to",
        "date" => "date",
        _ => "detail",
    }
}

pub fn commit(ctx: &mut Ctx, token: &str, summary: &str) -> Result<View> {
    if !(token.len() == 22 && token.starts_with("p_") && token[2..].bytes().all(|b| b.is_ascii_hexdigit())) {
        return Err(Error::new(Code::PlanInvalid, "That is not a plan token.").fix("Copy the exact commit line printed by `canvas prepare`."));
    }
    let (path, mut plan) = find_plan(ctx, token)?;
    if plan.summary != summary.trim() {
        return Err(Error::new(Code::PlanInvalid, format!("The summary does not match this plan (expected '{}').", plan.summary)).fix("Run the exact commit line printed by `canvas prepare`, after the user approves that preview."));
    }
    match plan.state.as_str() {
        "pending" => {}
        "done" => return Err(Error::new(Code::PlanInvalid, "This plan was already committed.").fix("Plans are single use. Check the result with `canvas history`.")),
        "uncertain" => return Err(Error::uncertain("An earlier commit of this plan may have reached Canvas.")),
        _ => return Err(Error::new(Code::PlanInvalid, "This plan was rejected by Canvas earlier.").fix("Prepare again.")),
    }
    if plan.expires <= now_s() {
        return Err(Error::new(Code::PlanInvalid, "This plan expired (plans last 15 minutes).").fix("Run `canvas prepare …` again and get fresh approval."));
    }
    if plan.schema != SCHEMA || plan.profile != ctx.active.profile.name || plan.base_url != ctx.active.profile.base_url || format!("p_{}", &plan.fingerprint()[..20]) != plan.token {
        return Err(Error::new(Code::PlanInvalid, "This plan does not belong to the active profile or was modified.").fix("Prepare again."));
    }
    if !ctx.active.writes_allowed() {
        return Err(Error::new(Code::WritesDisabled, "Canvas writes are OFF for this profile; nothing was changed.").fix("Ask the user to run `canvas config writes on` in their own terminal, then commit again."));
    }
    let _claim = Claim::take(&path)?;
    // Another process may have committed between our first read and the claim.
    let (_, fresh) = find_plan(ctx, token)?;
    if fresh.state != "pending" {
        return Err(Error::new(Code::PlanInvalid, "This plan was already used by another commit.").fix("Check `canvas history`; never commit it again."));
    }
    let file_bytes = match &plan.payload.file {
        Some(stamp) => {
            let (now, bytes) = FileStamp::read(Path::new(&stamp.path))?;
            if now.sha256 != stamp.sha256 {
                return Err(Error::new(Code::PlanInvalid, "The file changed after the preview; nothing was sent.").fix("Prepare again so the user approves the new file."));
            }
            Some(bytes)
        }
        None => None,
    };
    let client = ctx.client()?;
    let user = crate::canvas::fetch::user(client)?;
    if user.id != plan.user_id {
        return Err(Error::new(Code::PlanInvalid, "The signed-in Canvas user changed since the preview; nothing was sent."));
    }
    let current = write::preflight(client, &plan.op, &plan.payload)?;
    if current.digest != plan.before.digest {
        return Err(Error::new(Code::PlanInvalid, "Canvas changed since the preview (deadline, lock, or attempt); nothing was sent.").fix("Prepare again and show the user the new preview."));
    }
    // Durable marker first: if anything below dies, this plan can never be replayed blindly.
    plan.state = "uncertain".into();
    save(&path, &plan)?;
    let response = match write::apply(client, &plan.op, &plan.payload, &plan.before, file_bytes) {
        Ok(response) => response,
        Err(error) if write::definitely_rejected(&error) => {
            plan.state = "rejected".into();
            let _ = save(&path, &plan);
            audit(ctx, &plan, "rejected", &error.message);
            return Err(Error { message: format!("Canvas refused the change; nothing was changed: {}", error.message), ..error });
        }
        Err(error) => {
            audit(ctx, &plan, "uncertain", &error.message);
            return Err(Error::uncertain(format!("Canvas may have applied this change, but it could not be confirmed ({}).", error.message)));
        }
    };
    let client = ctx.client()?;
    let verified = match write::verify(client, &plan.op, &plan.payload, &plan.before, &response) {
        Ok(verified) => verified,
        Err(error) => {
            audit(ctx, &plan, "uncertain", &error.message);
            return Err(if error.code == Code::StateUncertain { error } else { Error::uncertain(format!("Canvas accepted the change but the readback failed ({}).", error.message)) });
        }
    };
    plan.state = "done".into();
    let mut view = View::new("commit");
    view.when = crate::views::header_when(&ctx.tz());
    if save(&path, &plan).is_err() {
        view.warnings.push("The change is done and verified, but the plan file could not be marked used. Never commit this plan again.".into());
    }
    audit(ctx, &plan, "done", &verified);
    // Refresh soon: the next read should see the change.
    ctx.invalidate(&["work", "planner"]);
    view.fields("result", "DONE", vec![("action", Cell::Text(plan.summary.clone())), ("verified", Cell::Text(verified))]);
    if let Some(target) = plan.payload.target.as_ref().filter(|_| matches!(plan.op, Op::Submit | Op::Comment)) {
        view.next.push(format!("canvas show a{target}"));
    }
    Ok(view)
}

/// A claim file so two processes can never commit the same plan at once.
struct Claim(PathBuf);

impl Claim {
    fn take(plan: &Path) -> Result<Claim> {
        let path = plan.with_extension("claim");
        for _ in 0..2 {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Ok(Claim(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let stale = std::fs::metadata(&path).ok().and_then(|m| m.modified().ok()).and_then(|m| m.elapsed().ok()).is_some_and(|age| age.as_secs() > CLAIM_STALE_SECONDS);
                    if !(stale && std::fs::remove_file(&path).is_ok()) {
                        return Err(Error::new(Code::PlanInvalid, "Another commit of this plan is in progress.").fix("Wait for it, then check `canvas history`."));
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
        Err(Error::new(Code::PlanInvalid, "Could not claim the plan."))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn audit(ctx: &Ctx, plan: &Plan, outcome: &str, detail: &str) {
    use std::io::Write;
    let Ok(dir) = ctx.store.writable_dir() else { return };
    let line = serde_json::json!({"at": crate::util::now().to_string(), "profile": plan.profile, "plan": plan.token, "op": plan.op.name(), "summary": plan.summary, "outcome": outcome, "detail": crate::redact::scrub_string(detail)});
    let path = dir.join("audit.jsonl");
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(path) {
        let _ = writeln!(file, "{line}");
    }
}

pub fn history(ctx: &Ctx, limit: usize) -> Result<View> {
    let mut view = View::new("history");
    view.when = crate::views::header_when(&ctx.tz());
    let mut rows = Vec::new();
    for dir in [crate::config::state_dir(&ctx.active.profile.name), Some(crate::config::fallback_state_dir(&ctx.active.profile.name))].into_iter().flatten() {
        if let Ok(text) = std::fs::read_to_string(dir.join("audit.jsonl")) {
            for line in text.lines() {
                if let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) {
                    let field = |k: &str| entry.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                    rows.push((field("at"), Row::new().add("when", field("at")).add("outcome", field("outcome")).add("action", field("summary")).add("detail", field("detail"))));
                }
            }
        }
    }
    rows.sort_by(|a, b| b.0.cmp(&a.0));
    let more = rows.len().saturating_sub(limit);
    view.table("history", "CANVAS CHANGES MADE BY THIS TOOL", rows.into_iter().take(limit).map(|(_, r)| r).collect(), more);
    Ok(view)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commit_summaries_are_shell_safe_and_descriptive() {
        let payload = Payload { file: Some(FileStamp { name: "Lab 4 'final'.pdf".into(), bytes: 2048, ..Default::default() }), ..Default::default() };
        let summary = commit_summary(&Op::Submit, Some("a101"), &payload);
        assert_eq!(summary, "submit a101 file Lab 4 _final_.pdf 2KB");
        assert!(!summary.contains(['\'', '"', '$', '`', ';', '&', '|']));
    }
}
