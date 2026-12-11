# Canvas for Agents: plan v3

## 1. Summary

Rebuild the project as one library with three thin surfaces (the `canvas` CLI, a host-agnostic tool module, and the hosts that link it), starting from the code on branch `claude/great-faraday-w8uirx`. Fix what real use hit hardest: paper and external-tool work is missing from `due`, and every refresh re-downloads everything. Targets on the measured 11-course account: cold start 10.2 s to 3.5 s or less; refresh 5 s / 350 KB to 1 s / 30 KB or less; cached `show` 0 requests; brief 1.9 KB to 1.2 KB or less. The library is shaped to match how Genius calls it, so Genius can pin a real commit again. The plan proposes ending the golfed one-file style (Decision 1). Phases P0 to P7 are each shippable and gated; numbers are re-measured at each gate, never estimated.

## 2. What we measured

Live, read-only, release build, a real 11-course student account with 315 assignments.

| Case | Today |
|---|---|
| first `canvas brief` (nothing saved) | 10.2 s, 6 requests; one GraphQL request takes 8.5 s and returns 185 KB |
| refresh when data is over 5 min old | about 5 s; re-downloads about 350 KB every time; no incremental sync |
| any command on saved data | about 5 ms, 0 requests |
| `canvas show <ref> --full` | 0.3 to 0.6 s, 2 requests, never cached |
| `canvas find <word>` | 1.3 s, 22 requests; 15 of them are 403/404 from courses that hide Files or Pages; repeated on every call |

Experiments on the same account, same fields as today's query:

| Experiment | Result |
|---|---|
| all 11 courses in one GraphQL query | 7.8 s |
| 11 per-course queries, 6 at once | 2.2 s wall (3.5x faster) |
| 3 courses per query, 4 at once | 3.8 s |
| submissions with `updatedSince: <today>`, all courses, one query | 0.36 s, 1.2 KB |
| assignment `_id updatedAt` only, all courses, one query | 2.5 s, 16.5 KB (per-course in parallel: to verify) |

`SubmissionFilterInput` has `updatedSince`, `gradedSince` and `submittedSince`, verified by introspection.

209 of 315 assignments (66%) have submission types `on_paper` (103), `external_tool` (78) or `none` (28). The state rule (`st()`, `src/main.rs:74`) classes all of them "offline" and leaves them out of `due`, `due --missing` and the brief.

The brief is already small (about 1.9 KB text, 2.5 KB JSON). Its waste: empty sections cost two lines each, a 24-row "graded" list (8 shown) includes items due months ago, one cross-posted announcement appears twice, and the course name repeats on every row.

## 3. What real use showed

Anonymous aggregates from three months of the owner's real agent sessions. The dominant job is "read the assignment, then produce the work" (about 150 times). Next come "what is due today or tomorrow" (about 200 mentions, often proactive), missing and zero triage (about 100), grade watching and verifying after submit (about 110), and submitting (about 60 events: file upload, Google Assignments, text entry, an external LTI homework tool, on paper).

Recurring failures: on-paper and external-tool work absent from due lists ("the due list hides them"); handout links and Google Docs the API does not expose; blank descriptions where the prompt was given only in class; false "missing" (copied-course leftovers, paper hand-ins); grade passback lag from external tools; a stale attachment already on a submission; a scheduled upload that failed silently; and token setup over SSH (the OS keychain refuses SSH sessions, the local setup page fails when the browser is on another machine, and one token was pasted into chat).

Rubrics and teacher comments were rarely needed. No one complained about verbosity, so the aim is correctness and fewer round trips.

Code review of the current source found:

- `show` and `find` force syncs they do not need and clone the whole snapshot; nothing detail-level is cached; the snapshot is one JSON file rewritten whole with fsync even when a read only advances a cursor.
- Undated assignments never appear (`due` requires a due date even with `--all`); `lock_at` is ignored; grade-group tables print drop rules without applying them; change detection misses removed or unpublished assignments and points changes.
- JSON drops the `(untrusted)` marking, has no schema (only a `canvas.v3` label), omits empty keys; `--budget` truncates text only; `canvas api` rejects any query containing "mutation" (`src/main.rs:86`).
- Writes: the approved summary ("comment a123 12 words") has no content digest, the plan token is an unkeyed hash, and there is no group-assignment warning or structured prepare/commit API for a host UI.

## 4. Design

### Decision 1: one library, three thin surfaces

Keep one package, `canvas-lms-agent`, with `[lib] name = "canvas"` and the `canvas` binary behind a `cli` feature (clap and rpassword only there). Today `Cargo.toml` has only a `[[bin]]` at `src/main.rs`, no lib.

| Module | Role |
|---|---|
| `canvas::api` | `Canvas` handle, `Error{code,message,fix}`, reads |
| `canvas::net` | `Origins`, SSRF and same-origin rules, proxy, bounded downloads |
| `canvas::token` (feature `seal`) | `Sealer`, `expiry_warning` |
| `canvas::model` | `Work`, `Course`, status, route |
| `canvas::sync`, `canvas::changes`, `canvas::store` | sync engine, pure diff, storage trait |
| `canvas::tools` | host-agnostic tool definitions |
| `canvas::writes` (feature `writes`, off by default) | prepare and commit; Genius's build contains no commit path |

The library has no global state: no env reads, no printing, no clap types. A `Canvas` handle is built per call from (origin, token source, `Origins` allow-list, optional `Store`), as a multi-user host needs. Blocking `ureq` stays; both hosts already run blocking code off their async threads.

Genius compatibility, from `genius-server/src/canvas.rs` and `main.rs` (field-level types marked "to verify" because the vendored copy is not in the Genius checkout):

```rust
// Cargo: canvas = { package = "canvas-lms-agent", features = ["seal"] }
canvas::api::{Canvas, Error}            // Error { code: &'static str (to verify), message: String, fix: Option<_> (type to verify) }
Error::needs_new_token(&self) -> bool
canvas::net::Origins::{Instructure, Hosts(Vec<String>), Loopback}   // PartialEq: Genius compares with !=
canvas::token::Sealer::new(key)         // key type to verify
Sealer::connect(&self, user: &str, origin: &str, token: &str, &Origins) -> Result<(Sealed, Profile)>
Sealer::canvas(&self, user: &str, origin: &str, sealed: &_, canvas_user: &str, &Origins) -> Result<Canvas>
canvas::token::expiry_warning(expires_at: &str, now: jiff::Timestamp) -> Option<String>
Canvas::courses() -> Result<Vec<Course>>        // Course { id, code, label, score, grade, starts_at }
Canvas::work(&self, course_ids: &[String]) -> Result<(Vec<Work>, Gaps)>
Canvas::assignment(&self, course: &str, id: &str) -> Result<(Work, String)>
Canvas::announcements(&self, ids: &[String], days: i64) -> Result<(Vec<Announcement>, Gaps)>
// Work { id, course_id, title, due_at, points, state, score, submission_types }  (submission_types native, not patched)
// Announcement { course_id, title, posted_at, author, text }
```

A compile-time `genius_compat` test in this repo exercises every one of these signatures, so the library cannot drift from Genius again.

Readable source, `rustfmt` on, `scripts/minify.py` deleted, crate-wide clippy allows removed. This ends the golfed style `AGENTS.md` mandates today; it is the owner's decision (section 10). Reason: `src/main.rs` is 135 KB and one line is 39 KB (line 86), so an agent must pretty-print it before changing anything. Small readable modules let a contributor read the 5 to 10 KB it needs, and diffs, blame and review work again. Runtime speed and binary size do not depend on source formatting.

### Decision 2: `canvas::tools`, one definition for every agent surface

```rust
pub struct ToolDef { name: &'static str, description: &'static str, schema: serde_json::Value, read_only: bool }
pub struct ToolResult { text: String, complete: bool, gaps: Vec<Gap>, untrusted: bool }
pub fn specs() -> Vec<ToolDef>;
pub fn call(c: &Canvas, name: &str, args: &serde_json::Value) -> ToolResult;
```

Two tools only, with both specs together under 1 KB because hosts resend them on every model request.

```json
{"name":"canvas","description":"Read the student's Canvas. Results list gaps when a source failed.",
 "input_schema":{"type":"object","properties":{
   "action":{"enum":["brief","due","show","grades","changes","find","course","get"]},
   "ref":{"type":"string"},"query":{"type":"string"},"days":{"type":"integer"}},
  "required":["action"]}}
{"name":"canvas_commit","description":"The only write. Needs a plan id and digest from a prepared plan.",
 "input_schema":{"type":"object","properties":{"plan":{"type":"string"},"digest":{"type":"string"}},
  "required":["plan","digest"]}}
```

The CLI, an optional `canvas mcp` stdio mode, the agents.rs adapter and Genius's tools all call this module. This repo takes no dependency on agents.rs, which avoids cross-repo pins.

### Decision 3: split status from route; hide nothing actionable

Replace the single state rule with two fields.

| Field | Values |
|---|---|
| `status` | open, submitted, graded, missing, late, excused, locked, not_yet_open, unknown |
| `route` | upload, text, url, discussion, quiz, external_tool, paper, none |

Every assignment appears in due and missing views with its route. Paper and external-tool items are labelled, not dropped. Undated open work gets its own short section. `lock_at` and `unlock_at` are respected. A posted 0 with the missing flag shows as "missing (0 posted)". Copied-course leftovers stay hidden behind a count. `Work` carries `submission_types`, `html_url`, `submitted_at`, `graded_at` and `updated_at` natively. Every list result carries `complete` and `gaps`; corrupt or unsupported saved data becomes a gap, not a silent default (retiring the `.d()` defaults the October review flagged). Why: 66% of assignments were affected, and the owner's agent hit it in real use.

Before and after, invented data:

```
today:  Biology · Lab 4 report          Fri 14:00  open
        (nothing for Chemistry · Worksheet 7, on paper)
after:  Biology · Lab 4 report          Fri 14:00  open  upload
        Chemistry · Worksheet 7         Fri        open  paper: Canvas cannot see hand-ins
        Math · Unit test                Mon        open  external tool: grade arrives later
```

### Decision 4: sync engine, parallel cold and incremental refresh

| Part | Behaviour |
|---|---|
| (a) Cold | courses, planner, user and inbox in parallel, then one GraphQL query per course, up to 6 at once, backing off on the rate-limit header |
| (b) Refresh | submissions with `updatedSince` (last sync minus a safety overlap); a light per-course assignment `updatedAt` scan, then refetch only changed assignments; planner with ETag (already done); full resync at most hourly, on `--fresh`, or when the course list changes |
| (c) Detail cache | assignment detail (instructions, rubric, attachments) keyed by assignment `updatedAt` plus submission update time, so `show` is usually 0 requests |
| (d) Capability cache | per course, remember for 24 h that Files, Pages or Modules returned 403/404, so `find` stops repeating them; `find` searches saved data first |
| (e) Store | a `Store` trait (get and put named blobs); hosts pass their own (Genius's SQLite). CLI default: per-source files plus a tiny cursor file, so advancing a cursor does not rewrite the snapshot |
| (f) Freshness and diff | `Freshness::{Fresh, MaxAge(d), StaleOk, Offline}`, and a pure `changes(old, new)` with the "both reads complete" rule; change detection also covers removed or unpublished assignments and points changes |

Targets on the measured account: cold 3.5 s or less (10.2 s today); refresh 1 s or less and 30 KB or less (5 s and 350 KB today); warm 10 ms or less (keep); cached `show` 0 requests; repeat `find` 2 requests or fewer. GraphQL fragments keep the no-aliases rule.

### Decision 5: agent interface built around the real jobs

- **Task packet.** `canvas show <ref>` becomes the packet by default (no `--full`): instructions as text, the route and exactly how to hand it in, points and weight, due and lock dates, the existing submission (attempt, attachments already on it, comments), the rubric only when present, and every link classified. Classes: Canvas file (ref and size; `--files` downloads them in the same call), Google Doc or Drive ("needs the student's Google sign-in"), external tool ("open in a browser"). An empty description gets an explicit hint: "prompt may be on paper or given in class". One call replaces find, show, get.
- **Brief.** Empty sections collapse into one "none:" line, rows group by course, the graded list is the newest 5, cross-posted announcements merge, and `--since-last` shows the delta (per-consumer cursors exist). Target 1.2 KB or less (1.9 KB today).

```
today:  Missing / (none) / Graded / Biology · Lab 3 ... (24 rows, 8 shown, some months old)
after:  Biology: Lab 4 report Fri 14:00 (upload) · Quiz 6 Mon (quiz)
        Graded (newest 5): ...      none: missing, locked
```

- **JSON contract `canvas.v4`.** Published schema in docs; stable keys (null, never omitted); `complete` and `gaps` in the envelope; all Canvas-authored strings under an `untrusted` object; the budget applies to every format by dropping whole rows with a "+N more" marker.
- **Help and docs.** Real `--help` descriptions (empty today); `docs/reference.md` generated from them; the skill stays about one screen.
- **Grades.** `grades --what-if <ref>=<score>`, and correct group math: apply drop rules, or print no group numbers.
- **Headless auth.** Token from a stdin prompt, `CANVAS_TOKEN_COMMAND`, a token file or file descriptor (so hosts need not use the environment), and sealed blobs for hosts (`seal`). The plaintext 0600 file stays the CLI default because OS keychains fail over SSH; the local setup page stays optional. `NO_PROXY`, the loopback exemption and `SSL_CERT_FILE` (added on this branch) are honoured. `canvas api` refuses mutations by parsing the operation type, not by substring. Genius's three carried patches (proxy hook, bounded downloads, `api --page-envelope`) are upstreamed.

### Decision 6: writes approved against content, usable from a host UI

The state machine and every `AGENTS.md` invariant stay (uncertain marker before sending, no retries, exit 9 never replayable, writes off by default). Added:

- The summary line carries a short content digest (SHA-256 prefix of the text or file), so a human who approves the exact call approves that content.
- Plan tokens become HMACs with a key in the config dir.
- Previews warn on group assignments and when an attachment is already on the submission.
- After commit, the read-back proof (what Canvas now shows) is returned.

```rust
// feature "writes"
writes::prepare(&Canvas, Op) -> Plan { id, summary, digest, preview }
writes::commit(&Canvas, &plan_id, &digest) -> Outcome { Applied{proof} | Rejected{reason} | Unknown{note} }
```

## 5. How it fits Genius

Genius links this project as a library (`genius-server/Cargo.toml:26`). Its `dependencies.ps1:35` pins revision `fa9325b`, which does not exist in this repo or on GitHub and cannot be recovered; `canvas/PIN.md` still names `8eaaecd`, which does exist here. The library therefore has to be rebuilt here to match Genius's call sites, which is what Decision 1 and the compat test do. Genius also patches `Work` to add `submission_types` (`dependencies.ps1:83-88`); that becomes native.

| Genius today | After |
|---|---|
| own SQLite snapshot row per student | passes a `Store` over that SQLite; keeps per-student rows |
| own 15-minute freshness (`FRESH_SECS`, `snapshot.rs:9`), single-flight, stale-while-revalidate | calls with `Freshness::MaxAge(15 min)`; single-flight and stale-while-revalidate stay in Genius, since they are host policy |
| own `snapshot::changes(old, new)` | deletes it and calls `canvas::changes` |
| three legacy patches | proxy hook, bounded downloads, page envelope upstreamed; appliers deleted |
| read-only | builds without the `writes` feature: no commit path compiled in |

Multi-student use stays one `Canvas` handle per student per call. Genius's dev machine is Windows 11, so the library must build and pass its tests there.

## 6. How it fits agents.rs

agents.rs tools implement `agents_tools::Tool { fn spec(&self) -> ToolSpec; fn run(&self, user, args) -> BoxFuture<Outcome> }` (`crates/agents-tools/src/lib.rs:30`), with hand-written JSON schemas, `Impact::{ReadOnly, Writes, External}` and `ApprovalPolicy::{Never, Always, AskUnless, AskWhen}` (`crates/agents-core/src/tool.rs:10,20`), and `Outcome::{Applied, Pictures, NotApplied, Unknown}` (`tool.rs:153`). It already has a raw `canvas` tool (`crates/agents/src/connections/tools.rs:46-75`: GET any REST path, raw JSON, `Impact::ReadOnly`, `ApprovalPolicy::Never`, answers capped at 16 KiB). It also injects `CANVAS_BASE_URL`, `CANVAS_ACCESS_TOKEN` and `CANVAS_READ_ONLY` into sandbox shells (`connections/secrets.rs:86-88`), which its own review flags as a leak.

| Item | Mapping |
|---|---|
| adapter | about 20 lines in agents.rs that turn `ToolDef` into `ToolSpec` and `ToolResult` into `Outcome`; replaces the raw `canvas` tool |
| `canvas` | `Impact::ReadOnly`, `ApprovalPolicy::Never` |
| `canvas_commit` | `Impact::External`, `ApprovalPolicy::Always`; approval is bound to the hash of (name, args), which include the digest |
| exit 9 "maybe applied" | `Outcome::Unknown` |
| token | passed in-process to the `Canvas` handle, so the shell-env injection is deleted |
| size | two specs under 1 KB suit prompt caching; results stay under the 16 KiB cap via the row-drop budget |

An optional `canvas mcp` stdio mode serves other hosts; agents.rs MCP tools ask approval on every call unless the user trusts the server, so the native adapter is the main path.

## 7. Phases, gates, goals

| Phase | Work | Gate |
|---|---|---|
| P0 | Hygiene: rotate the committed token (commits 7db7680, 4222f14) and the token pasted into chat, purge history; credential patterns in `.gitignore`; one version string (`Cargo.toml` says `2.0.0-dev`); fix README counts (says 3.8 MB, 85 crates; today 4.66 MB, 118 lockfile packages) | secret scan clean; versions agree |
| P1 | Golden-output tests for every command against `tests/mock`; mock coverage for GraphQL pagination | goldens pass on today's code |
| P2 | Restructure, no behaviour change: readable modules, lib plus bin, compat surface and test, mock exported | goldens identical; warm start and binary size within 10%. Genius can pin a real commit |
| P3 | Model fix: status and route, undated, locks, gaps | new goldens reviewed; no assignment lacks a row |
| P4 | Sync engine | measured targets in Decision 4, published |
| P5 | Task packet, brief, JSON v4, budgets, `canvas::tools` | brief 1.2 KB or less; schema tests; two specs under 1 KB |
| P6 | Writes changes | `tests/writes.rs` covers digest, HMAC, proof, Unknown |
| P7 | agents.rs adapter replaces raw tool and token injection; Genius deletes its diff, freshness and legacy patches; optional `canvas mcp` | host test suites green |

Goals by phase (an X marks a main contribution):

| Goal | P0 | P2 | P3 | P4 | P5 | P6 | P7 |
|---|---|---|---|---|---|---|---|
| faster | | | | X | X | | |
| better for agents | | | X | | X | X | X |
| more token-efficient | | | | | X | | X |
| better in actual use | | | X | X | X | X | |
| works in Genius and agents.rs | | X | | | | | X |

The two cheapest wins, per-course parallel GraphQL (2.2 s against 7.8 s) and showing paper and external-tool work in `due`, are small enough to ship on today's code before P2 if the owner wants results this week.

## 8. What stays the same

The error taxonomy (stable codes, exit codes, `FIX` text; `state_uncertain` exit 9 never replayable); the prepare-then-commit state machine and every `AGENTS.md` invariant; the redaction layer, SSRF and same-origin token rules; one mapper over REST and GraphQL; per-consumer change cursors; the stateful mock Canvas in `tests/mock`; about 5 ms warm start; 9 direct dependencies; read-only live checks (`scripts/bench.sh`) and tests that never touch a real Canvas.

## 9. Non-goals

No daemon or background process; no async runtime; no SQLite in this repo; no MCP-first design (v1.1's MCP cost about 9 KB of schemas per session); no browser automation, quiz taking or deletes; no multi-user hosting features beyond a stateless per-call handle (multi-user use needs school or Instructure approval, see `SECURITY.md`).

## 10. Open questions for the owner

1. Approve ending the golfed style and deleting `scripts/minify.py`?
2. Should agents.rs replace its raw `canvas` tool now, or keep both for one release?
3. Is `canvas mcp` wanted at all?
4. Is Windows a tested platform for the CLI, or only for the library Genius builds?
5. Ship the two cheap wins on today's code first, or go straight to P0 to P2?
