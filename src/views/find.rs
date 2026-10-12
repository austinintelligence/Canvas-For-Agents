//! `canvas find`: typo-tolerant search across courses. Saved work, announcements, and to-dos are
//! searched locally; files and pages are searched in Canvas (one request per course, in parallel).
use super::{course_label, fill_meta, resolve_course};
use crate::canvas::fetch::id_text;
use crate::canvas::http::{Job, parallel};
use crate::err::{Error, Result};
use crate::model::Ref;
use crate::out::{Row, View};
use crate::state::state;
use crate::sync::{Ctx, Source};
use crate::util::{now, parse_ts, short_date};
use serde_json::Value;

pub struct FindArgs {
    pub query: String,
    pub kinds: Vec<String>,
    pub course: Option<String>,
    pub limit: usize,
}

type RemoteHits = (String, &'static str, Result<Vec<Value>>);

struct Hit {
    score: usize,
    row: Row,
}

pub fn find(ctx: &mut Ctx, args: FindArgs) -> Result<View> {
    let terms = terms(&args.query);
    if terms.is_empty() {
        return Err(Error::usage("Give some words to search for."));
    }
    let sources = [Source::Courses, Source::Work, Source::Announcements, Source::Planner];
    ctx.ensure(&sources)?;
    let course = args.course.as_deref().map(|raw| resolve_course(ctx, raw).map(|c| c.id.clone())).transpose()?;
    let wants = |kind: &str| args.kinds.is_empty() || args.kinds.iter().any(|k| k == kind || k.trim_end_matches('s') == kind);
    let in_course = |id: &str| course.as_deref().is_none_or(|c| c == id);
    let (now, tz) = (now(), ctx.tz());
    let snap = ctx.snap.clone();
    let mut hits: Vec<Hit> = Vec::new();
    for work in snap.work.iter().filter(|w| in_course(&w.course)) {
        let kind = match work.kind {
            crate::model::Kind::Quiz => "quiz",
            crate::model::Kind::Discussion => "discussion",
            crate::model::Kind::Assignment => "assignment",
        };
        if !wants(kind) && !wants("assignment") {
            continue;
        }
        if let Some(score) = score(&terms, &work.title) {
            let when = work.due.as_deref().and_then(parse_ts).map(|d| format!("due {}", short_date(d, &tz)));
            hits.push(Hit { score: score + 1, row: Row::new().add("ref", format!("a{}", work.id)).add("kind", kind).add("course", course_label(&snap, &work.course)).add("title", work.title.clone()).add("when", when).add("state", state(work, now).label()) });
        }
    }
    if wants("announcement") {
        for a in snap.announcements.iter().filter(|a| in_course(&a.course)) {
            let title_score = score(&terms, &a.title);
            let body_score = score(&terms, &a.text).map(|s| s / 2);
            if let Some(score) = title_score.or(body_score) {
                hits.push(Hit { score, row: Row::new().add("ref", format!("n{}", a.id)).add("kind", "announcement").add("course", course_label(&snap, &a.course)).add("title", a.title.clone()).add("when", a.posted.as_deref().and_then(parse_ts).map(|p| short_date(p, &tz))) });
            }
        }
    }
    for todo in snap.todos.iter().filter(|t| t.course.as_deref().is_none_or(in_course)) {
        if !wants(&todo.kind) && !args.kinds.is_empty() {
            continue;
        }
        if let Some(score) = score(&terms, &todo.title) {
            hits.push(Hit { score, row: Row::new().add("ref", todo.r#ref.clone()).add("kind", todo.kind.clone()).add("course", todo.course.as_deref().map(|c| course_label(&snap, c))).add("title", todo.title.clone()) });
        }
    }
    if wants("course") {
        for c in snap.courses.iter().filter(|c| in_course(&c.id)) {
            if let Some(score) = score(&terms, &format!("{} {} {}", c.code, c.name, c.nickname.clone().unwrap_or_default())) {
                hits.push(Hit { score, row: Row::new().add("ref", format!("c{}", c.id)).add("kind", "course").add("course", c.label().to_string()).add("title", c.name.clone()) });
            }
        }
    }
    let mut view = View::new("find");
    fill_meta(&mut view, ctx, &sources);
    // Files and pages live only in Canvas; search them remotely when relevant.
    let remote_kinds: Vec<&str> = ["file", "page"].into_iter().filter(|k| wants(k)).collect();
    if !remote_kinds.is_empty() && args.query.trim().len() >= 2 {
        let client = ctx.client()?;
        let courses: Vec<(String, String)> = snap.courses.iter().filter(|c| in_course(&c.id)).map(|c| (c.id.clone(), c.label().to_string())).collect();
        let query = args.query.trim().to_string();
        let mut jobs: Vec<Job<'_, RemoteHits>> = Vec::new();
        for (id, label) in &courses {
            for kind in &remote_kinds {
                let (id, label, query) = (id.clone(), label.clone(), query.clone());
                let kind: &'static str = if *kind == "file" { "file" } else { "page" };
                jobs.push(Box::new(move || {
                    let path = format!("/api/v1/courses/{id}/{}", if kind == "file" { "files" } else { "pages" });
                    let result = client.get::<Vec<Value>>(&path, &[("search_term", query), ("per_page", "20".into())]);
                    (format!("{id}|{label}"), kind, result)
                }));
            }
        }
        let mut unavailable = 0;
        for (course, kind, result) in parallel(client.concurrency(), jobs) {
            let (id, label) = course.split_once('|').unwrap_or((&course, &course));
            match result {
                Ok(items) => {
                    for item in items {
                        let title = item.get("display_name").or_else(|| item.get("title")).and_then(Value::as_str).unwrap_or("").to_string();
                        let reference = if kind == "file" { format!("f{}", item.get("id").map(id_text).unwrap_or_default()) } else { Ref::Page { course: id.to_string(), slug: item.get("url").and_then(Value::as_str).unwrap_or("").to_string() }.to_string() };
                        let when = item.get("updated_at").and_then(Value::as_str).and_then(parse_ts).map(|d| format!("updated {}", short_date(d, &tz)));
                        hits.push(Hit { score: score(&terms, &title).unwrap_or(1) + 1, row: Row::new().add("ref", reference).add("kind", kind).add("course", label.to_string()).add("title", title).add("when", when) });
                    }
                }
                Err(_) => unavailable += 1,
            }
        }
        if unavailable > 0 {
            view.warnings.push(format!("{unavailable} course file/page lists were not available to this account (tab hidden or locked); results may be incomplete."));
        }
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.score));
    let more = hits.len().saturating_sub(args.limit);
    view.table("results", format!("RESULTS FOR \"{}\"", args.query.trim()), hits.into_iter().take(args.limit).map(|h| h.row).collect(), more);
    Ok(view)
}

fn terms(query: &str) -> Vec<String> {
    query.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|t| !t.is_empty()).map(str::to_string).collect()
}

/// Every term must match a word (exact > prefix > substring > one typo). Higher is better.
pub fn score(terms: &[String], text: &str) -> Option<usize> {
    let words = self::terms(text);
    let mut total = 0;
    for term in terms {
        let best = words
            .iter()
            .map(|word| {
                if word == term {
                    4
                } else if word.starts_with(term.as_str()) {
                    3
                } else if word.contains(term.as_str()) {
                    2
                } else if term.len() >= 4 && distance(word, term) <= 1 {
                    1
                } else {
                    0
                }
            })
            .max()
            .unwrap_or(0);
        if best == 0 {
            return None;
        }
        total += best;
    }
    Some(total)
}

/// Edit distance where swapping two adjacent letters counts as one typo.
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.len().abs_diff(b.len()) > 1 {
        return 2;
    }
    let mut d = vec![vec![0_usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_is_typo_tolerant_but_requires_every_term() {
        let q = terms("mitosis lab");
        assert!(score(&q, "Lab 4: Mitosis and Meiosis").is_some());
        assert!(score(&terms("mitosys"), "Mitosis notes").is_some(), "one typo");
        assert!(score(&terms("reprot"), "Lab report").is_some(), "a swapped pair is one typo");
        assert!(score(&q, "Mitosis reading").is_none(), "every term must match");
        assert!(score(&terms("lab"), "Lab 4").unwrap() > score(&terms("lab"), "Collaboration").unwrap());
    }
}
