//! The typed academic model kept in the local snapshot. Every view reads these types; nothing
//! downstream of `canvas/` touches raw Canvas JSON.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const SCHEMA: u32 = 1;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Snapshot {
    pub schema: u32,
    /// Canvas origin and user the snapshot belongs to; a mismatch discards it.
    pub base_url: String,
    pub user: Option<User>,
    /// When each source was last fetched, and how completely.
    pub sources: BTreeMap<String, SourceState>,
    pub courses: Vec<Course>,
    pub work: Vec<Work>,
    pub announcements: Vec<Announcement>,
    /// Planner to-dos that are not assignments (pages, notes, ungraded discussions, peer reviews).
    pub todos: Vec<Todo>,
    pub inbox_unread: Option<u32>,
    /// Assignment ids the student marked done (or dismissed) in the planner.
    #[serde(default)]
    pub done: std::collections::BTreeSet<String>,
    /// Change log for `brief`/`changes`, with one cursor per consumer.
    pub changes: Vec<Change>,
    pub seq: u64,
    pub cursors: BTreeMap<String, u64>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct User {
    pub id: String,
    pub name: String,
    pub tz: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct SourceState {
    /// Unix seconds.
    pub at: i64,
    /// `None` = complete; otherwise why it is partial or unavailable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Course {
    pub id: String,
    pub code: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
    /// When the course's term (or the course) started; work due before it is copied-course residue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub teachers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
    #[serde(default)]
    pub hide_totals: bool,
    #[serde(default)]
    pub weighted: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<Group>,
}

impl Course {
    /// The short label shown in tables: nickname, else course code, else name.
    /// Schools often encode teacher and section into the code (`English 12-Lambert-4054 10`);
    /// the part before the first `-` is what students call the class.
    pub fn label(&self) -> &str {
        if let Some(nick) = self.nickname.as_deref().filter(|s| !s.is_empty()) {
            return nick;
        }
        let code = if self.code.is_empty() { self.name.as_str() } else { self.code.as_str() };
        match code.split_once('-') {
            Some((head, tail)) if code.len() > 16 && !head.trim().is_empty() && tail.chars().any(|c| c.is_ascii_digit()) && tail.chars().any(char::is_alphabetic) => head.trim(),
            _ => code,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Group {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub weight: f64,
    #[serde(default)]
    pub drop_lowest: u32,
    #[serde(default)]
    pub drop_highest: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub never_drop: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Assignment,
    Quiz,
    Discussion,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Work {
    /// Canvas assignment id (quizzes and graded discussions are assignments too).
    pub id: String,
    pub course: String,
    pub kind: Kind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlock: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<String>,
    #[serde(default)]
    pub omit_from_final: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiz_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<Sub>,
    /// Marked done in the planner by the student.
    #[serde(default)]
    pub done: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Sub {
    /// Canvas workflow state: unsubmitted, submitted, pending_review, graded.
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graded: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
    #[serde(default)]
    pub late: bool,
    #[serde(default)]
    pub missing: bool,
    #[serde(default)]
    pub excused: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub attempt: u32,
    #[serde(default)]
    pub unread_comments: u32,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Announcement {
    pub id: String,
    pub course: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub posted: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// Plain text, already converted and scrubbed, capped.
    #[serde(default)]
    pub text: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Todo {
    pub r#ref: String,
    #[serde(default)]
    pub course: Option<String>,
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    #[serde(default)]
    pub done: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
pub struct Change {
    pub seq: u64,
    /// Unix seconds when it was observed.
    pub at: i64,
    pub r#ref: String,
    pub course: String,
    pub what: String,
}

/// A stable, compact reference an agent can pass back: `a123`, `c45`, `p45:slug`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ref {
    Course(String),
    Assignment(String),
    Quiz(String),
    Discussion(String),
    Announcement(String),
    File(String),
    Page { course: String, slug: String },
    Module(String),
    Conversation(String),
}

impl Ref {
    pub fn parse(raw: &str) -> Option<Ref> {
        let raw = raw.trim();
        if let Some(rest) = raw.strip_prefix('p')
            && let Some((course, slug)) = rest.split_once(':')
        {
            return (is_id(course) && !slug.is_empty()).then(|| Ref::Page { course: course.into(), slug: slug.into() });
        }
        let (kind, id) = raw.split_at(raw.find(|c: char| c.is_ascii_digit())?);
        if !is_id(id) {
            return None;
        }
        let id = id.to_string();
        Some(match kind {
            "c" => Ref::Course(id),
            "a" => Ref::Assignment(id),
            "q" => Ref::Quiz(id),
            "d" => Ref::Discussion(id),
            "n" => Ref::Announcement(id),
            "f" => Ref::File(id),
            "m" => Ref::Module(id),
            "v" => Ref::Conversation(id),
            _ => return None,
        })
    }

    /// Canvas web URLs (`/courses/1/assignments/2`) as refs.
    pub fn from_url(raw: &str) -> Option<Ref> {
        let path = raw.split("://").nth(1).map_or(raw, |rest| rest.find('/').map_or("", |at| &rest[at..]));
        let path = path.split(['?', '#']).next().unwrap_or("");
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        match parts.as_slice() {
            ["courses", c] => Some(Ref::Course(c.to_string())),
            ["courses", _, "assignments", a, ..] => Some(Ref::Assignment(a.to_string())),
            ["courses", _, "quizzes", q, ..] => Some(Ref::Quiz(q.to_string())),
            ["courses", _, "discussion_topics", d, ..] => Some(Ref::Discussion(d.to_string())),
            ["courses", _, "announcements", n, ..] => Some(Ref::Announcement(n.to_string())),
            ["courses", _, "files", f, ..] | ["files", f, ..] => Some(Ref::File(f.to_string())),
            ["courses", c, "pages", slug, ..] => Some(Ref::Page { course: c.to_string(), slug: slug.to_string() }),
            ["courses", _, "modules", m, ..] => Some(Ref::Module(m.to_string())),
            ["conversations", v, ..] => Some(Ref::Conversation(v.to_string())),
            _ => None,
        }
        .filter(|r| match r {
            Ref::Page { course, .. } => is_id(course),
            other => is_id(other.id()),
        })
    }

    pub fn id(&self) -> &str {
        match self {
            Ref::Course(id) | Ref::Assignment(id) | Ref::Quiz(id) | Ref::Discussion(id) | Ref::Announcement(id) | Ref::File(id) | Ref::Module(id) | Ref::Conversation(id) => id,
            Ref::Page { slug, .. } => slug,
        }
    }
}

impl std::fmt::Display for Ref {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Ref::Course(id) => write!(f, "c{id}"),
            Ref::Assignment(id) => write!(f, "a{id}"),
            Ref::Quiz(id) => write!(f, "q{id}"),
            Ref::Discussion(id) => write!(f, "d{id}"),
            Ref::Announcement(id) => write!(f, "n{id}"),
            Ref::File(id) => write!(f, "f{id}"),
            Ref::Module(id) => write!(f, "m{id}"),
            Ref::Conversation(id) => write!(f, "v{id}"),
            Ref::Page { course, slug } => write!(f, "p{course}:{slug}"),
        }
    }
}

/// Canvas ids are digits, optionally sharded as `123~456`.
fn is_id(raw: &str) -> bool {
    !raw.is_empty() && raw.len() <= 24 && raw.bytes().all(|b| b.is_ascii_digit() || b == b'~') && raw.as_bytes()[0].is_ascii_digit()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs_round_trip_and_reject_junk() {
        for raw in ["a123", "c45", "q9", "d7", "n8", "f99", "p45:lab-notes", "m3", "v12"] {
            assert_eq!(Ref::parse(raw).unwrap().to_string(), raw);
        }
        for junk in ["", "a", "x12", "a12b", "p:slug", "p12:", "a../1"] {
            assert!(Ref::parse(junk).is_none(), "{junk}");
        }
    }

    #[test]
    fn pasted_canvas_links_become_refs() {
        assert_eq!(Ref::from_url("https://s.instructure.com/courses/1/assignments/22?x=1"), Some(Ref::Assignment("22".into())));
        assert_eq!(Ref::from_url("https://s.instructure.com/courses/1/pages/week-3"), Some(Ref::Page { course: "1".into(), slug: "week-3".into() }));
        assert_eq!(Ref::from_url("/courses/5"), Some(Ref::Course("5".into())));
        assert_eq!(Ref::from_url("https://s.instructure.com/courses/x/assignments/2"), Some(Ref::Assignment("2".into())));
        assert_eq!(Ref::from_url("https://example.com/other"), None);
    }
}

#[cfg(test)]
mod label_tests {
    use super::Course;

    #[test]
    fn labels_drop_teacher_and_section_but_keep_years() {
        let label = |code: &str| Course { code: code.into(), ..Default::default() }.label().to_string();
        assert_eq!(label("English 12-Lambert-4054 10"), "English 12");
        assert_eq!(label("BAHS Student Life 26-27"), "BAHS Student Life 26-27");
        assert_eq!(label("BIO"), "BIO");
    }
}
