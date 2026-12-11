# Canvas for Agents: plan v3

Status: proposal, 2026-12-11. Based on the code on branch `claude/great-faraday-w8uirx`. Nothing here is built yet.

## 1. Summary

The current tool answers "what is due" quickly once data is saved, but it has four real problems:

1. It hides work. On-paper, external-tool and no-submission assignments are left out of the default due list until they are graded.
2. Every refresh re-downloads everything: about 5 s and 350 KB each time saved data is over 5 minutes old, and 10 s on first use.
3. The most common real job, "read the assignment, then do the work", takes several calls and re-fetches every time.
4. Genius and agents.rs cannot use it properly. Genius builds against a library revision that no longer exists; agents.rs has only a raw API passthrough.

The plan: fix the due list and the sync on today's code first, then turn the single program into one library with a thin CLI on top, shaped to the calls Genius already makes.

| Measure (same real account) | Today | Target |
|---|---|---|
| first `brief`, nothing saved | 10.2 s | 3.5 s or less |
| refresh of assignments and submissions | 5 s, 185 KB | 1.5 s or less, 25 KB or less |
| `show` on an assignment seen before | 2 requests | 0 requests |
| repeated `find` | 22 requests | 2 or fewer |
| brief size | 1.9 KB | 1.3 KB or less with more items listed |

Targets are re-measured at each phase gate and published; none are estimates carried forward.

## 2. What we measured

Live, read-only, release build, a real 11-course student account with 315 assignments.

| Case | Result today |
|---|---|
| first `canvas brief` | 10.2 s, 6 requests; one GraphQL request takes 8.5 s and returns 185 KB |
| refresh when data is over 5 minutes old | about 5 s; re-downloads about 350 KB; nothing incremental |
| any command on saved data | about 5 ms, 0 requests |
| `canvas show <ref> --full` | 0.3 to 0.6 s, 2 requests, never cached |
| `canvas find <word>` | 1.3 s, 22 requests; 15 are 403/404 from courses that hide Files or Pages, repeated on every call |

Experiments on the same account:

| Experiment | Result |
|---|---|
| all 11 courses in one GraphQL query (today's approach) | 7.8 s, 140 KB |
| same data as 11 per-course queries, 6 at once | 2.2 s |
| incremental refresh: per course, assignment `_id updatedAt` plus submissions with `updatedSince`, 6 at once | 1.1 s, 18 KB |
| same, 4 at once | 1.4 s |

`SubmissionFilterInput` has `updatedSince`, `gradedSince` and `submittedSince` (checked by introspection).

**Hidden work.** 209 of the 315 assignments (66%) have submission types `on_paper`, `external_tool` or `none`. The state rule `st()` reports such an item as `offline` unless it is already graded, submitted, excused, marked done or flagged missing by Canvas, and the default `due` view and the brief leave `offline` items out. On the day of measurement two assignments were due that night; `canvas due` and `canvas brief` listed one. The other, an on-paper assignment, appeared only with `--all`. In total 37 assignments were `offline` at that moment: 3 upcoming, 16 past due, 18 undated. Undated work never appears in `due` at all, even with `--all`.

**Brief size.** The brief is already small (1.9 KB text, 2.5 KB JSON). Its waste: empty sections take two lines each, the "graded" list has 24 rows including items due months ago, a cross-posted announcement appears twice, and the course name repeats on every row.

## 3. What real use showed

From three months of the owner's agent sessions (anonymous counts): the dominant job was "read the assignment, then produce the work" (about 150 times). Then came "what is due today or tomorrow" (about 200 mentions, often proactive), missing and zero triage (about 100), grade watching and checking after a submit (about 110), and submitting (about 60 events across file upload, Google Assignments, text entry, an external homework tool, and paper).

Recurring failures:

- on-paper and external-tool work absent from the due list;
- handout links and Google Docs the API does not return, and blank descriptions where the prompt was given only in class;
- false "missing" items (copied-course leftovers, paper hand-ins);
- grades from external tools arriving hours or days late;
- a stale attachment already on a submission, and a scheduled upload that failed silently;
- token setup over SSH: the OS keychain refuses SSH sessions, and the local setup page fails when the browser is on another machine.

Rubrics and teacher comments were rarely needed. Nobody complained that output was too long, so the aim is correct lists and fewer calls, with size held down.

Code review added: `show` and `find` trigger syncs they do not need; the whole snapshot is one JSON file, rewritten with fsync even when a read only advances a cursor; lock dates are ignored by the state rule; the grade-group table prints drop rules without applying them; change detection misses removed assignments and points changes; JSON output loses the `(untrusted)` marking, omits empty keys and ignores `--budget`.

## 4. Design

### Decision 1: one library, thin CLI

Keep one package, `canvas-lms-agent`, and add `[lib] name = "canvas"`. The `canvas` binary moves behind a `cli` feature (clap and rpassword only there). The library reads no environment variables, prints nothing and holds no global state: a `Canvas` handle is built per call from an origin, a token, an allow-list of hosts and an optional store. That is the shape a multi-student host needs. Blocking `ureq` stays; Genius already calls it under `spawn_blocking`.

| Module | Holds |
|---|---|
| `canvas::api` | `Canvas`, `Error { code, message, fix }`, read methods |
| `canvas::net` | `Origins`, same-origin and SSRF rules, proxy, bounded downloads |
| `canvas::token` (feature `seal`) | `Sealer`, `expiry_warning` |
| `canvas::model`, `canvas::sync`, `canvas::changes`, `canvas::store` | types, sync engine, pure diff, storage trait |
| `canvas::writes` (feature `writes`) | prepare and commit; off unless a host asks for it |
| `canvas::mock` (feature `mock`) | the stateful fake Canvas, exported so hosts stop copying it |

The surface Genius calls today, read from `genius-server/src` (`canvas.rs`, `main.rs`, `routes.rs`, `desk.rs`, `document_routes.rs`, `synthetic_submit.rs`, `tests/server.rs`):

```rust
canvas::api::Error { pub code: &'static str, pub message: String, pub fix: Option<_> } // exactly three public fields; code is open ("conflict" is used); fix type to confirm (only None is seen)
Error::needs_new_token(&self) -> bool
canvas::net::Origins::{Instructure, Hosts(Vec<String>), Loopback}   // PartialEq; Loopback accepts http://127.0.0.1
canvas::token::Sealer::new(key: [u8; 32])
Sealer::connect(&self, user, origin, token, &Origins) -> Result<(Vec<u8>, Profile { id, name }), Error>
Sealer::canvas(&self, user, origin, sealed: &[u8], canvas_user, &Origins) -> Result<Canvas, Error>
canvas::token::expiry_warning(expires_at, now: jiff::Timestamp) -> Option<String>
Canvas::courses(&self) -> Result<Vec<Course>, Error>                 // Course { id, code, label, score, grade, starts_at }
Canvas::work(&self, course_ids) -> Result<(Vec<Work>, Vec<(String, String)>), Error>   // second value: (course_id, reason) gaps
Canvas::assignment(&self, course, id) -> Result<(Work, String), Error>
Canvas::announcements(&self, course_ids, days) -> Result<(Vec<Announcement>, Vec<(String, String)>), Error>
// Work { id, course_id, title, due_at, points, state: &'static str, score, submission_types }
```

Argument types are to be confirmed against each call site while writing a `genius_compat` test that compiles every one of these uses. Three points to be honest about:

- `Sealer`, `Origins`, `Profile`, `expiry_warning` and `announcements()` do not exist in this repo. They are new code with their own tests, not a refactor.
- Tokens sealed by the lost revision cannot be opened by a new `Sealer`. An unreadable blob returns `auth_invalid`, which Genius already turns into "needs a new token". Each student reconnects once.
- `seal` adds one authenticated-encryption crate behind its feature. The CLI build keeps today's 9 direct dependencies.

**Source style is the owner's decision** (section 10). The recommendation is readable modules, `rustfmt` on, and `scripts/minify.py` removed. Reason: `src/main.rs` is 135 KB with one 39 KB line, so every agent that changes it must reformat a copy first and read far more than the part it needs. Modules of 10 to 25 KB let a contributor read one. Speed and binary size do not depend on source formatting. If the golfed style stays, the same module split still works as several minified files, and the rest of this plan is unaffected.

### Decision 2: keep the eight state names; show everything with how it is handed in

The state names `missing, overdue, open, submitted, graded, excused, done, offline` are an interface: Genius matches on them in Rust and in its web app. They stay. What changes is what the views do with them, plus three additions to `Work`:

| Addition | Meaning |
|---|---|
| `hand_in` | derived from all submission types: `upload`, `text`, `url`, `media`, `discussion`, `quiz`, `external tool`, `paper`, `nothing to hand in`; an assignment can have several |
| flags | `late`, `locked`, `not yet open`, `zero posted` |
| native fields | `submission_types`, `html_url`, `submitted_at`, `graded_at`, `updated_at` |

View rules:

- Paper and external-tool items appear in `due` and the brief by default, labelled. New Quizzes arrive as external tools, so the label is "external tool or quiz: open in a browser".
- A past-due item Canvas cannot verify reads "due passed, Canvas cannot see paper hand-ins". It is never called missing unless Canvas sets its own missing flag. This avoids bringing back false "missing" items.
- Items with nothing to hand in collapse to a count (`+2 with nothing to hand in`), shown in full with `--all`.
- Undated open work gets a short section of its own.
- A lock date in the past shows as `locked`; a posted zero with Canvas's missing flag shows as "missing (0 posted)".
- Copied-course leftovers stay hidden behind a count, as today.

```
today:  DUE 7D (1)
        a101  Biology    Lab 4 report      Fri 23:59  open
after:  DUE 7D (2) · +1 with nothing to hand in
        Biology    a101 Lab 4 report       Fri 23:59  open  upload
        Chemistry  a102 Worksheet 7        Fri 23:59  open  paper
```

Every list result carries `complete` and gaps. Saved data that is corrupt or from an unsupported version becomes a visible gap, replacing today's silent defaults.

### Decision 3: sync engine

| Part | Behaviour |
|---|---|
| Cold | courses, planner, profile and inbox in parallel; then one GraphQL query per course, 4 to 6 at once, dropping to 1 when the rate-limit header runs low (as today) |
| Refresh | per course, one small query: every assignment `_id updatedAt`, plus submissions with `updatedSince`. Refetch only assignments whose `updatedAt` moved. Full resync at most hourly, on `--fresh`, and when the course list changes |
| Detail cache | assignment detail keyed by assignment `updatedAt` and submission update time, with a 15-minute limit because rubric or file edits may not move `updatedAt`; `--fresh` bypasses it |
| Capability cache | remember for 24 hours that a course's Files, Pages or Modules returned 403/404; `find` searches saved data first |
| Store | a `Store` trait (get and put named blobs). The CLI default is one file per source plus a small cursor file. Genius passes its own SQLite. No SQLite dependency here |
| Course filter | sync takes the list of courses to read, so a host never fetches courses a student excluded |

Rules that keep incremental sync honest:

- The `updatedSince` value comes from Canvas's clock (the response `Date` header of the previous sync) minus an overlap, never the local clock.
- Canvas works out `missing` and `late` when asked, so a due date passing does not touch the submission (to verify on the mock and live). Any unsubmitted item whose due date passed since the last sync is refetched by id.
- Removed and unpublished assignments are detected by comparing the full id set from the scan, and only for courses whose scan completed.
- A course whose scan fails becomes a gap. Its older data is shown as older, with its age.
- The first sync after an upgrade, or after a store format change, records no changes.
- The mock gains tests for each case above, and for GraphQL pagination, which it cannot exercise today.

### Decision 4: commands built around the real jobs

- **`canvas show <ref>` returns the task packet by default.** Instructions as text; how to hand it in; points and weight; due and lock dates; the existing submission (attempt, files already attached, comments); the rubric when there is one; and every link classified: Canvas file (ref and size), Google Doc ("needs the student's Google sign-in"), external tool ("open in a browser"). An empty description says so: "no instructions in Canvas; the prompt may be on paper or given in class". `--files` also downloads the Canvas files. `--full` is kept as a no-op so existing skills keep working.
- **Brief.** Empty sections collapse to one `none:` line; rows group by course; the graded list is the newest 5; cross-posted announcements merge; `--since-last` prints only what changed for that consumer.
- **JSON.** Stay on `canvas.v3` and change it only by addition, because Genius's older runner parses it: keys always present (null when unknown), `complete` and gaps in the envelope, `--budget` applied by dropping whole rows with a `+N more` marker. Publish the schema in `docs/`.
- **Untrusted text.** One notice in the envelope names the fields that hold Canvas-authored text, and text output keeps its `(untrusted)` delimiters. The real defence against instructions hidden in assignment text stays the write approval in Decision 5.
- **Help.** Real `--help` descriptions (empty today), with `docs/reference.md` generated from them. The skill-drift test stays.
- **Auth for headless hosts.** Keep the hidden prompt and `CANVAS_TOKEN_COMMAND`; add a token-file option so a host need not use the environment. The plain 0600 file stays the CLI default because OS keychains fail over SSH. `SSL_CERT_FILE` (added on this branch) and `NO_PROXY` are honoured.
- **Genius's four carried patches** go upstream: `submission_types` on `Work`, the proxy hook, the bounded-download policy, and `api --page-envelope`.

Token cost is measured on a fixed mock fixture (bytes and tokens for `brief`, `due`, `show`), so changes can be compared release to release.

### Decision 5: writes

Every invariant in `AGENTS.md` and `SECURITY.md` stays: only commit writes, the uncertain marker is written before sending, no write is retried, "maybe applied" exits 9 and is never replayable, writes are off by default.

- **CLI.** `prepare` then `commit <token> '<summary>'` is unchanged, so the existing approval hook still matches. The hook changes from a fixed message to one that prints the plan's preview, so the person approving sees the text or file name, size and hash at the moment of approval.
- **Hosts with their own approval screen.** `writes::run(&Canvas, Op) -> Outcome { Applied { proof } | Rejected { reason } | Unknown { note } }` performs the same recheck, marker, send and read-back in one call. The host shows the full operation (target, text or file) to the student and binds approval to exactly those arguments; no plan has to be stored between steps.
- **Turning writes on in a host** is an explicit argument when the handle is built, per student. A handle built read-only cannot write. Genius builds without the `writes` feature at all.
- **Previews** warn when the assignment is a group assignment and when a file is already attached to the submission. `proof` is what Canvas shows after the write.

## 5. How it fits Genius

Genius links this project as a library (`genius-server/Cargo.toml:26`) pinned to revision `fa9325b` (`dependencies.ps1:35`). That revision is in neither this repo nor GitHub, and the owner has confirmed it cannot be supplied, so the library is rebuilt here.

| Genius today | After |
|---|---|
| pins a revision that does not exist; patches `Work` on import | pins a real commit; no patch |
| state names matched in Rust and the web app | unchanged names |
| own SQLite rows per student | unchanged; optionally passed in as the `Store` |
| own 15-minute freshness, single-flight, serve-stale-then-refresh | stays in Genius: that is host policy. Refreshes get cheaper through Decision 3 |
| own `snapshot::changes(old, new)` | `canvas::changes` reproduces its kinds exactly (`added, removed, due_changed, newly_missing, missing_cleared, grade_changed`) and its rule: due and grade changes always; added, removed and newly missing only when the course was read completely both times. Genius's tests are ported. Deleting Genius's copy is optional |
| copy of the test mock that parses one aliased query | uses `canvas::mock` |
| read-only | builds without `writes` |

Genius's development machine is Windows 11, so `cargo test` for the library on Windows is a release gate.

## 6. How it fits agents.rs

agents.rs has a built-in `canvas` tool (`crates/agents/src/connections/tools.rs:46-75`): it GETs any REST path and returns raw JSON capped at 16 KiB, with no due-date logic, no saved data and no writes. It also puts `CANVAS_BASE_URL`, `CANVAS_ACCESS_TOKEN` and `CANVAS_READ_ONLY` into every sandbox shell command so the `canvas` CLI works there (`connections/secrets.rs:80-88`).

Recommended, as work in the agents.rs repo:

| Item | Mapping |
|---|---|
| read tool | one tool `canvas` with an `action` argument (`brief, due, show, grades, changes, find`), `Impact::ReadOnly`, `ApprovalPolicy::Never`. One small spec, because specs are resent on every model request |
| write tool | `canvas_write` carrying the whole operation (target, text or file path), `Impact::External`, `ApprovalPolicy::Always`. agents.rs binds approval to the hash of those arguments, so the student approves the content |
| "maybe applied" | `Outcome::Unknown`, which agents.rs never retries |
| per user | the handle is built per call from that user's stored connection; nothing is read from the process environment |
| placement | in the `agents` server crate next to the current tool. `agents-tools` must build for wasm32 and `ureq` does not |
| tests | against `canvas::mock` on loopback; tool names written as literals so the docs check in `tests/docs.rs` sees them |

This is a few hundred lines, not a one-line swap. The token in the shell environment can be removed only if agents.rs stops running the CLI in its sandbox; otherwise it should be supplied through `CANVAS_TOKEN_COMMAND`. No dependency from this repo on agents.rs.

## 7. Phases and gates

There is no hosted CI, so every gate is run locally before the phase is called done.

| Phase | Work | Gate |
|---|---|---|
| P0 | Housekeeping: revoke the Canvas token that was pasted into a chat. Check what the October secret alert pointed at (the token-shaped strings in history look like test fixtures) and rewrite history only if a real token is confirmed. Add credential file patterns to `.gitignore`. One version string. Correct the README counts (4.66 MB, 118 lockfile packages) | secret scan clean; versions agree |
| P1 | On today's code: per-course parallel GraphQL; Decision 2's view rules for `due` and the brief | tests pass; cold `brief` re-measured; the on-paper case from section 2 is listed |
| P2 | Safety net: golden-output tests for every command against the mock; mock pagination; direct tests for redaction, SSRF and commit | goldens pass on P1 code |
| P3 | Restructure with no behaviour change: format first without renaming, split into modules, rename last; `[lib]` plus `cli` feature | goldens identical; warm start and binary size within 10% |
| P4 | Genius surface: `Origins`, `Sealer`, `announcements`, `Store`, course filter, `canvas::changes`, `canvas::mock`, `genius_compat` test, Windows test run | Genius builds and passes its suite against a commit of this repo |
| P5 | Incremental refresh, detail cache, capability cache, per-source store | section 1 targets met and published; incremental-sync mock tests pass |
| P6 | Task packet, brief tightening, JSON additions, budgets, help text, token-cost fixture | size targets met; schema tests |
| P7 | Writes: preview-printing hook, `writes::run`, group and attachment warnings | `tests/writes.rs` extended; Unknown never replays |
| P8 | agents.rs tool (in that repo); Genius drops its patches and mock copy | both host suites green |

P1 delivers the two largest user-visible gains before any restructuring. P3 is the riskiest step, which is why P2 comes before it and why renaming comes last.

| Goal | Phases |
|---|---|
| faster | P1, P5 |
| better for agents | P1, P6, P7 |
| more token-efficient | P6 (output), P8 (one small tool spec in place of raw JSON) |
| better in real use | P1, P5, P6 |
| works in Genius and agents.rs | P4, P8 |

## 8. What stays the same

The error codes, exit codes and `FIX` text; the prepare-then-commit state machine; redaction of everything shown; token only to the Canvas origin, with storage hosts required to be public https; one mapper over REST and GraphQL with no field aliases; per-consumer change cursors; "unknown stays unknown" and "first fetch records no changes"; about 5 ms on saved data; tests that never touch a real Canvas.

## 9. Not in this plan

No daemon or background process. No async runtime. No SQLite in this repo. No MCP server: the 1.1 server cost about 9 KB of schemas per session, and agents.rs asks for approval on every MCP call unless the server is trusted. No what-if grade calculator. No browser automation, quiz taking or deletes. No hosted multi-user features beyond a per-call handle; multi-user use needs school or Instructure approval (`SECURITY.md`).

## 10. Decisions for the owner

1. **Source style.** End the golfed one-file style and delete `scripts/minify.py` (recommended), or keep it and split into several minified files?
2. **Reconnect.** Accept that each Genius student reconnects Canvas once, because tokens sealed by the lost revision cannot be read?
3. **agents.rs.** Replace its raw `canvas` tool with the library-backed one, and stop putting the token in sandbox shells?
4. **Windows.** Is Windows a tested platform for the CLI too, or only for the library Genius builds?
