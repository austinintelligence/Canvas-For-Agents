//! Read-through freshness: each command names the sources it needs; only stale ones are fetched,
//! in one parallel round, under a lock shared by every `canvas` process for this profile.
use crate::canvas::fetch;
use crate::canvas::http::{Client, Job, parallel};
use crate::config::Active;
use crate::err::{Code, Error, Result};
use crate::model::{Change, Snapshot, SourceState};
use crate::store::Store;
use crate::util::{now_s, parse_ts};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    User,
    Courses,
    Work,
    Announcements,
    Planner,
    Inbox,
}

impl Source {
    pub fn key(self) -> &'static str {
        match self {
            Source::User => "user",
            Source::Courses => "courses",
            Source::Work => "work",
            Source::Announcements => "announcements",
            Source::Planner => "planner",
            Source::Inbox => "inbox",
        }
    }
    /// Default freshness in seconds.
    fn max_age(self) -> i64 {
        match self {
            Source::User => 86_400,
            Source::Courses | Source::Announcements => 900,
            Source::Work | Source::Planner | Source::Inbox => 300,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Freshness {
    #[default]
    Default,
    /// `--fresh`: fetch everything this command needs.
    Force,
    /// `--offline`: never call Canvas.
    Offline,
    /// `--max-age`: custom bound in seconds.
    MaxAge(i64),
}

pub struct Ctx {
    pub active: Active,
    pub store: Store,
    pub snap: Snapshot,
    pub fresh: Freshness,
    pub warnings: Vec<String>,
    /// Sources a command needed but that have never been saved (only with --offline).
    missing: Vec<String>,
    client: Option<Client>,
}

impl Ctx {
    pub fn new(active: Active, fresh: Freshness) -> Self {
        let store = Store::open(&active.profile.name);
        let snap = store.load(&active.profile.base_url);
        Self { active, store, snap, fresh, warnings: Vec::new(), missing: Vec::new(), client: None }
    }

    /// The Canvas client, built on first use (the token command only runs when Canvas is called).
    pub fn client(&mut self) -> Result<&Client> {
        if self.fresh == Freshness::Offline {
            return Err(Error::new(Code::NetworkBlocked, "This needs Canvas, but --offline was given.").fix("Run it again without --offline."));
        }
        if self.client.is_none() {
            let token = self.active.token()?;
            self.client = Some(Client::new(&self.active.profile.base_url, token)?);
        }
        Ok(self.client.as_ref().unwrap())
    }

    pub fn tz_name(&self) -> Option<&str> {
        self.snap.user.as_ref().and_then(|u| u.tz.as_deref()).or(self.active.profile.timezone.as_deref())
    }

    pub fn tz(&self) -> jiff::tz::TimeZone {
        crate::util::zone(self.tz_name())
    }

    fn age(&self, source: Source) -> Option<i64> {
        // `at == 0` marks a source that failed before it was ever fetched: no data yet.
        self.snap.sources.get(source.key()).filter(|s| s.at > 0).map(|s| now_s() - s.at)
    }

    fn is_stale(&self, source: Source) -> bool {
        match (self.fresh, self.age(source)) {
            (_, None) => true,
            (Freshness::Force, _) => true,
            (Freshness::Offline, _) => false,
            (Freshness::MaxAge(max), Some(age)) => age > max,
            (Freshness::Default, Some(age)) => age > source.max_age(),
        }
    }

    /// Ages (seconds) of the sources a view used, for its header line.
    pub fn ages(&self, sources: &[Source]) -> Vec<(String, i64)> {
        sources.iter().filter_map(|s| self.age(*s).map(|age| (s.key().to_string(), age))).collect()
    }

    pub fn gaps(&self, sources: &[Source]) -> Vec<String> {
        let mut gaps: Vec<String> = sources.iter().filter_map(|s| self.snap.sources.get(s.key()).and_then(|st| st.gap.as_ref()).map(|gap| format!("{}: {gap}", s.key()))).collect();
        gaps.extend(self.missing.iter().map(|key| format!("{key}: not saved yet (offline)")));
        gaps
    }

    /// Make every needed source fresh enough, fetching only stale ones.
    pub fn ensure(&mut self, needs: &[Source]) -> Result<()> {
        let mut needs: Vec<Source> = needs.to_vec();
        // Course ids drive work/announcement fetches.
        if needs.iter().any(|s| matches!(s, Source::Work | Source::Announcements)) && !needs.contains(&Source::Courses) {
            needs.push(Source::Courses);
        }
        if !needs.contains(&Source::User) {
            needs.push(Source::User);
        }
        needs.sort();
        needs.dedup();
        let stale: Vec<Source> = needs.iter().copied().filter(|s| self.is_stale(*s)).collect();
        if stale.is_empty() {
            return Ok(());
        }
        if self.fresh == Freshness::Offline {
            // Answer from whatever is saved; only fail when nothing useful is.
            let have_any = needs.iter().any(|s| !matches!(s, Source::User) && self.age(*s).is_some());
            if !have_any {
                let never: Vec<_> = stale.iter().map(|s| s.key()).collect();
                return Err(Error::new(Code::NetworkBlocked, format!("No saved data yet for: {}.", never.join(", "))).fix("Run without --offline once so Canvas data can be saved."));
            }
            self.missing = stale.iter().filter(|s| !matches!(s, Source::User)).map(|s| s.key().to_string()).collect();
            return Ok(());
        }
        // One sync at a time per profile; a waiting process reuses what the first one fetched.
        let _lock = self.store.lock();
        self.snap = self.store.load(&self.active.profile.base_url);
        let stale: Vec<Source> = needs.iter().copied().filter(|s| self.is_stale(*s)).collect();
        if stale.is_empty() {
            return Ok(());
        }
        match self.fetch(&stale) {
            Ok(()) => {}
            Err(error) if error.code == Code::NetworkBlocked && needs.iter().all(|s| self.age(*s).is_some()) => {
                self.warnings.push(format!("STALE: {} Showing saved data.", error.message));
                return Ok(());
            }
            Err(error) => return Err(error),
        }
        if let Some(warning) = self.store.save(&self.snap)? {
            self.warnings.push(warning);
        }
        Ok(())
    }

    fn fetch(&mut self, stale: &[Source]) -> Result<()> {
        self.client()?;
        let client = self.client.take().expect("client was just built");
        let result = self.fetch_with(&client, stale);
        self.client = Some(client);
        result
    }

    fn fetch_with(&mut self, client: &Client, stale: &[Source]) -> Result<()> {
        let old = self.snap.clone();
        let want = |s: Source| stale.contains(&s);
        let known_courses: Vec<String> = self.snap.courses.iter().map(|c| c.id.clone()).collect();
        let planner_etag = self.snap.sources.get("planner").and_then(|s| s.etag.clone());
        let concurrency = client.concurrency();

        // Round 1: everything that does not need course ids, plus course-dependent work when the
        // course list is already known (the common, warm case: a single parallel round).
        let need_round2 = known_courses.is_empty() && (want(Source::Work) || want(Source::Announcements));
        let round1_courses = if need_round2 { Vec::new() } else { known_courses.clone() };
        let mut jobs: Vec<Job<'_, Fetched>> = Vec::new();
        if want(Source::User) {
            jobs.push(Box::new(|| Fetched::User(fetch::user(client))));
        }
        if want(Source::Courses) {
            jobs.push(Box::new(|| Fetched::Courses(fetch::courses(client))));
        }
        if want(Source::Planner) {
            let etag = planner_etag.clone();
            jobs.push(Box::new(move || Fetched::Planner(fetch::planner(client, etag.as_deref()))));
        }
        if want(Source::Inbox) {
            jobs.push(Box::new(|| Fetched::Inbox(fetch::inbox_unread(client))));
        }
        if !round1_courses.is_empty() {
            if want(Source::Work) {
                let ids = round1_courses.clone();
                jobs.push(Box::new(move || Fetched::Work(fetch::work(client, &ids))));
            }
            if want(Source::Announcements) {
                let ids = round1_courses.clone();
                jobs.push(Box::new(move || Fetched::Announcements(fetch::announcements(client, &ids, 14))));
            }
        }
        let mut results = parallel(concurrency, jobs);

        // Round 2 only on a cold start, or when the course list changed under us.
        let fresh_courses = results.iter().find_map(|r| match r {
            Fetched::Courses(Ok(courses)) => Some(courses.iter().map(|c| c.id.clone()).collect::<Vec<_>>()),
            _ => None,
        });
        let course_ids = fresh_courses.clone().unwrap_or(known_courses.clone());
        let changed = fresh_courses.as_ref().is_some_and(|ids| {
            let a: BTreeSet<_> = ids.iter().collect();
            let b: BTreeSet<_> = round1_courses.iter().collect();
            a != b
        });
        if (need_round2 || changed) && !course_ids.is_empty() {
            let mut jobs: Vec<Job<'_, Fetched>> = Vec::new();
            if want(Source::Work) || changed && old.sources.contains_key("work") {
                let ids = course_ids.clone();
                jobs.push(Box::new(move || Fetched::Work(fetch::work(client, &ids))));
            }
            if want(Source::Announcements) || changed && old.sources.contains_key("announcements") {
                let ids = course_ids.clone();
                jobs.push(Box::new(move || Fetched::Announcements(fetch::announcements(client, &ids, 14))));
            }
            results.retain(|r| !matches!(r, Fetched::Work(_) | Fetched::Announcements(_)));
            results.extend(parallel(concurrency, jobs));
        }

        let now = now_s();
        let mut fatal = None;
        let mut snap = std::mem::take(&mut self.snap);
        for result in results {
            let (key, outcome): (&str, Result<()>) = match result {
                Fetched::User(r) => ("user", r.map(|u| snap.user = Some(u))),
                Fetched::Courses(r) => (
                    "courses",
                    r.map(|mut courses| {
                        // Keep grading groups (they come with work) across course refreshes.
                        for course in &mut courses {
                            if let Some(prev) = snap.courses.iter().find(|c| c.id == course.id) {
                                course.groups = prev.groups.clone();
                                course.weighted = course.weighted || prev.weighted;
                            }
                        }
                        snap.courses = courses;
                    }),
                ),
                Fetched::Work(r) => (
                    "work",
                    r.map(|result| {
                        // Courses that could not be read keep their previous rows instead of vanishing.
                        let gap_courses: BTreeSet<&str> = result.gaps.iter().map(|(id, _)| id.as_str()).collect();
                        let kept: Vec<_> = snap.work.iter().filter(|w| gap_courses.contains(w.course.as_str())).cloned().collect();
                        snap.work = result.work;
                        snap.work.extend(kept);
                        for (id, (weighted, groups)) in result.groups {
                            if let Some(course) = snap.courses.iter_mut().find(|c| c.id == id) {
                                course.weighted = weighted;
                                course.groups = groups;
                            }
                        }
                        if !result.gaps.is_empty() {
                            let names: Vec<String> = result.gaps.iter().map(|(id, why)| format!("{} ({why})", course_label(&snap, id))).collect();
                            snap.sources.insert("work".into(), SourceState { at: now, gap: Some(format!("unreadable courses: {}", names.join("; "))), etag: None });
                        }
                    }),
                ),
                Fetched::Announcements(r) => ("announcements", r.map(|a| snap.announcements = a)),
                Fetched::Planner(r) => (
                    "planner",
                    r.map(|planner| {
                        if let Some(planner) = planner {
                            snap.done = planner.done;
                            snap.todos = planner.todos;
                            snap.sources.insert("planner".into(), SourceState { at: now, gap: None, etag: planner.etag });
                        } else if let Some(state) = snap.sources.get_mut("planner") {
                            state.at = now;
                            state.gap = None;
                        }
                    }),
                ),
                Fetched::Inbox(r) => ("inbox", r.map(|n| snap.inbox_unread = Some(n))),
            };
            match outcome {
                Ok(()) => {
                    let entry = snap.sources.entry(key.to_string()).or_default();
                    if key != "planner" && !(key == "work" && entry.at == now && entry.gap.is_some()) {
                        *entry = SourceState { at: now, gap: None, etag: None };
                    }
                }
                Err(error) if matches!(error.code, Code::AuthInvalid | Code::AuthRequired | Code::NetworkBlocked) => fatal = Some(error),
                Err(error) => {
                    // Keep the previous data, mark the gap, and keep the old timestamp so it is retried.
                    // A source never fetched gets `at: 0`, which counts as "no data" everywhere.
                    let entry = snap.sources.entry(key.to_string()).or_default();
                    entry.gap = Some(error.message.clone());
                    self.warnings.push(format!("{key}: {}", error.message));
                }
            }
        }
        for work in &mut snap.work {
            work.done = snap.done.contains(&work.id);
        }
        self.snap = snap;
        if let Some(error) = fatal {
            return Err(error);
        }
        record_changes(&old, &mut self.snap, now);
        Ok(())
    }

    /// Unseen changes for `consumer`, oldest first, at most `limit`. `advance` moves the cursor
    /// only past the changes returned, so nothing is consumed unseen. A course filter never
    /// advances (other courses' changes would be skipped). A new named consumer starts now;
    /// `default` starts from the beginning of the log.
    pub fn take_changes(&mut self, consumer: &str, limit: usize, course: Option<&str>, advance: bool) -> (Vec<Change>, usize) {
        let cursor = match self.snap.cursors.get(consumer) {
            Some(cursor) => *cursor,
            None if consumer == "default" => 0,
            None => {
                let seq = self.snap.seq;
                self.save_cursor(consumer, seq);
                seq
            }
        };
        let unseen: Vec<&Change> = self.snap.changes.iter().filter(|c| c.seq > cursor && course.is_none_or(|id| c.course == id)).collect();
        let shown: Vec<Change> = unseen.iter().take(limit).map(|c| (*c).clone()).collect();
        let remaining = unseen.len() - shown.len();
        if advance
            && course.is_none()
            && let Some(last) = shown.last()
        {
            let seq = last.seq;
            self.save_cursor(consumer, seq);
        }
        (shown, remaining)
    }

    /// Persist a cursor under the sync lock, merged into the newest snapshot on disk.
    fn save_cursor(&mut self, consumer: &str, seq: u64) {
        let _lock = self.store.lock();
        let mut latest = self.store.load(&self.active.profile.base_url);
        let entry = latest.cursors.entry(consumer.to_string()).or_insert(0);
        *entry = (*entry).max(seq);
        self.snap.cursors.insert(consumer.to_string(), *entry);
        if let Ok(Some(warning)) = self.store.save(&latest) {
            self.warnings.push(warning);
        }
    }

    /// Mark sources stale (keeping their data and change tracking) so the next read refreshes them.
    pub fn invalidate(&mut self, keys: &[&str]) {
        let _lock = self.store.lock();
        let mut latest = self.store.load(&self.active.profile.base_url);
        for key in keys {
            if let Some(state) = latest.sources.get_mut(*key) {
                state.at = state.at.min(1);
                state.etag = None;
            }
        }
        let _ = self.store.save(&latest);
        self.snap = latest;
    }
}

enum Fetched {
    User(Result<crate::model::User>),
    Courses(Result<Vec<crate::model::Course>>),
    Work(Result<fetch::WorkResult>),
    Announcements(Result<Vec<crate::model::Announcement>>),
    Planner(Result<Option<fetch::PlannerResult>>),
    Inbox(Result<u32>),
}

fn course_label(snap: &Snapshot, id: &str) -> String {
    snap.courses.iter().find(|c| c.id == id).map_or_else(|| id.to_string(), |c| c.label().to_string())
}

const MAX_CHANGES: usize = 400;

/// Append what changed between two snapshots. Nothing is recorded for a source's first fetch.
pub fn record_changes(old: &Snapshot, new: &mut Snapshot, now: i64) {
    let mut found: Vec<(String, String, String)> = Vec::new();
    let had = |key: &str| old.sources.get(key).is_some_and(|s| s.at > 0);
    let tz = crate::util::zone(new.user.as_ref().and_then(|u| u.tz.as_deref()));
    let when = |raw: &Option<String>| raw.as_deref().and_then(parse_ts).map_or_else(|| "no date".to_string(), |ts| crate::util::short_when(ts, &tz));
    if had("work") {
        let previous: BTreeMap<&str, &crate::model::Work> = old.work.iter().map(|w| (w.id.as_str(), w)).collect();
        for work in &new.work {
            let reference = format!("a{}", work.id);
            let Some(before) = previous.get(work.id.as_str()) else {
                found.push((reference, work.course.clone(), format!("new: {} (due {})", work.title, when(&work.due))));
                continue;
            };
            if before.due != work.due {
                found.push((reference.clone(), work.course.clone(), format!("{}: due moved {} → {}", work.title, when(&before.due), when(&work.due))));
            }
            let (old_sub, new_sub) = (before.sub.as_ref(), work.sub.as_ref());
            let old_score = old_sub.and_then(|s| s.score).filter(|_| !old_sub.is_some_and(|s| s.hidden));
            let new_score = new_sub.and_then(|s| s.score).filter(|_| !new_sub.is_some_and(|s| s.hidden));
            match (old_score, new_score) {
                (None, Some(score)) => found.push((reference.clone(), work.course.clone(), format!("{}: graded {}{}", work.title, fmt_num(score), work.points.map(|p| format!("/{}", fmt_num(p))).unwrap_or_default()))),
                (Some(a), Some(b)) if (a - b).abs() > f64::EPSILON => found.push((reference.clone(), work.course.clone(), format!("{}: score {} → {}", work.title, fmt_num(a), fmt_num(b)))),
                _ => {}
            }
            let (old_unread, new_unread) = (old_sub.map_or(0, |s| s.unread_comments), new_sub.map_or(0, |s| s.unread_comments));
            if new_unread > old_unread {
                found.push((reference.clone(), work.course.clone(), format!("{}: {} new comment{}", work.title, new_unread - old_unread, if new_unread - old_unread == 1 { "" } else { "s" })));
            }
            if !old_sub.is_some_and(|s| s.missing) && new_sub.is_some_and(|s| s.missing) {
                found.push((reference, work.course.clone(), format!("{}: now marked missing", work.title)));
            }
        }
    }
    if had("announcements") {
        let seen: BTreeSet<&str> = old.announcements.iter().map(|a| a.id.as_str()).collect();
        for a in new.announcements.iter().filter(|a| !seen.contains(a.id.as_str())) {
            found.push((format!("n{}", a.id), a.course.clone(), format!("announcement: {}", a.title)));
        }
    }
    if had("courses") {
        for course in new.courses.iter().filter(|c| !c.hide_totals) {
            if let (Some(before), Some(after)) = (old.courses.iter().find(|c| c.id == course.id).and_then(|c| c.score), course.score)
                && (before - after).abs() >= 0.05
            {
                found.push((format!("c{}", course.id), course.id.clone(), format!("course grade {}% → {}%", fmt_num(before), fmt_num(after))));
            }
        }
    }
    for (reference, course, what) in found {
        new.seq += 1;
        new.changes.push(Change { seq: new.seq, at: now, r#ref: reference, course, what });
    }
    if new.changes.len() > MAX_CHANGES {
        let excess = new.changes.len() - MAX_CHANGES;
        new.changes.drain(..excess);
    }
}

pub fn fmt_num(value: f64) -> String {
    if (value - value.round()).abs() < 0.005 { format!("{}", value.round() as i64) } else { format!("{value:.2}").trim_end_matches('0').to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Sub, Work};

    #[test]
    fn changes_capture_grades_moves_and_new_work_but_not_first_sync() {
        let mut old = Snapshot::default();
        let work = |id: &str, due: &str, score: Option<f64>| Work { id: id.into(), course: "1".into(), title: format!("W{id}"), due: Some(due.into()), points: Some(10.0), sub: Some(Sub { state: "graded".into(), score, ..Default::default() }), ..Default::default() };
        let mut new = Snapshot { work: vec![work("1", "2026-10-13T04:59:00Z", None)], ..Default::default() };
        record_changes(&old, &mut new, 1);
        assert!(new.changes.is_empty(), "first sync records nothing");
        old.sources.insert("work".into(), SourceState { at: 1, ..Default::default() });
        old.work = new.work.clone();
        let mut next = Snapshot { work: vec![work("1", "2026-10-14T04:59:00Z", Some(9.0)), work("2", "2026-10-20T04:59:00Z", None)], ..Default::default() };
        record_changes(&old, &mut next, 2);
        let whats: Vec<&str> = next.changes.iter().map(|c| c.what.as_str()).collect();
        assert!(whats.iter().any(|w| w.contains("due moved")), "{whats:?}");
        assert!(whats.iter().any(|w| w.contains("graded 9/10")), "{whats:?}");
        assert!(whats.iter().any(|w| w.starts_with("new: W2")), "{whats:?}");
        assert_eq!(next.seq, 3);
    }
}
