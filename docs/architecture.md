# Architecture

Canvas for Agents 2.0 is one Rust binary that agents call through their shell. It has no server, no daemon, and no MCP.

```text
agent shell (Claude Code Bash · Codex exec · OpenClaw exec)
        │ argv
        ▼
cli.rs ── read verbs ──► views/* (pure) ◄── store.rs (typed snapshot, change log, cursors)
   │                         ▲ needs {source, max age}      ▲ atomic replace
   │                         └──────── sync.rs ─────────────┘
   │                                    │ only stale sources · one parallel round · file lock
   │                                    ▼
   │                          canvas/http.rs (ureq + rustls, ≤4 parallel, adaptive to rate limits)
   │                          canvas/fetch.rs (one GraphQL dashboard query, REST for the rest)
   ├─ prepare ─► plan file (no Canvas write)
   └─ commit ──► recheck → write → read back → audit.jsonl   (canvas/write.rs, plan.rs)
out.rs: one View model → text (default) | json | tsv
```

## Decisions

**CLI and skill, not MCP.**
- Agents with a shell already run commands, and a skill costs about one line of context until it is used.
- Version 1.1 loaded about 9 KB of tool schemas into every session.
- Published comparisons show CLIs win on context when they are designed for few round trips. That is the design here: one command per question.

**Read-through freshness.**
- Each command declares which sources it needs (`courses`, `work`, `announcements`, `planner`, `inbox`, `user`).
- Only sources older than their limit are fetched (work and planner 5 minutes, courses and announcements 15 minutes, the user profile 24 hours).
- A warm call makes zero requests and needs no token, so `CANVAS_TOKEN_COMMAND` does not run at all.

**One GraphQL request for all coursework.**
- Current courses are requested by id with aliases (`c0: course(id: …)`), each with `assignmentsConnection`, `submissionsConnection`, and `assignmentGroupsConnection`. This replaces 1.1's per-course fan-out.
- Two pitfalls are handled: assignments default to the current grading period (we pass `gradingPeriodId: null`), and submissions default to submitted states only (we pass the states explicitly).
- Any course GraphQL cannot serve falls back to REST, per course.

**Single-flight sync.**
- A sync holds an exclusive file lock (`std::fs::File::lock`).
- A second `canvas` process, such as a parallel subagent or a hook, waits and then reuses the fresh snapshot instead of calling Canvas again.

**One state rule.** `state.rs` alone decides what missing, overdue, open, submitted, graded, excused, done, and offline mean. 1.1 had three conflicting definitions of "overdue".

**Change log with a cursor per consumer.**
- Each sync diffs the old and new snapshot into events: new work, moved due dates, grades, score changes, new comments, announcements, and course-grade moves.
- `brief` and `changes` advance only their own consumer's cursor. A scheduled `--consumer morning` job and an interactive session never steal each other's news.

**Writes are single-action plans.**
- One preview, one approval, one commit line that names the action.
- That removes 1.1's partial multi-action commits, and the host's approval prompt becomes readable.

**Reads never mutate Canvas.**
- No `include[]=read_state`.
- Conversation reads pass `auto_mark_as_read=false`.
- `canvas api` refuses GraphQL mutations.

**Sandbox-aware.**
- A read-only state folder falls back to a per-user temp folder, which Codex's sandbox can write.
- `CODEX_SANDBOX_NETWORK_DISABLED` fails fast, or serves saved data labeled `STALE`.
- `HTTPS_PROXY` is honored, which covers Claude Code's sandbox proxy and OpenClaw's egress proxy.

**Output for agents.**
- The default text puts status and freshness on line 1 and `NEXT` on the last line, because hosts truncate long output by keeping the head and tail.
- One encoder renders every command, and `--json` and `--fields` are always available.
- On the same 23-item briefing, terse text measured 770 tokens, compact JSON 1,477, and pretty JSON 2,021 (o200k tokenizer).

## Dependencies

| Need | Crate | Why not something bigger |
|---|---|---|
| Arguments and `--help` | `clap` | `--help` is the agents' documentation. The skill drift test reads it too. |
| HTTP and TLS | `ureq` + `rustls` | Synchronous, so there is no async runtime. Four parallel requests use scoped threads. |
| Time zones | `jiff` | Reads the system time-zone database. `chrono-tz` alone cost 1.7 ms and 4.5 MiB at every start. |
| JSON | `serde`, `serde_json` | Typed decode from bytes. A 3 MB snapshot decodes in about 3 ms. |
| Hashing, randomness | `sha2`, `getrandom` | Plan fingerprints, file digests, nonces. |
| URLs | `url` | Strict parsing for the same-origin and SSRF checks. |
| Hidden prompt | `rpassword` | `canvas auth login`. |

HTML-to-text (`html.rs`) and redaction (`redact.rs`) are small modules in this repository.

## Measurements (Apple M1)

| | 1.1 | 2.0 |
|---|---|---|
| Release binary | 7.55 MB | 3.93 MB |
| Unique crates | 185 | 85 |
| `canvas --version` (median wall time, about 2 ms of it is process spawn) | 5.1 ms | 3.4 ms |
| Instructions at start | 36.0 M | 19.9 M |
| Peak memory at start | 7.7 MiB | 2.6 MiB |
| Warm `brief` (whole process, mock fixture) | 4–9 s live, always fetched | 4.1 ms, 0 requests |

Live, read-only, against a real school account (11 courses, `scripts/bench.sh`):

| | 1.1 | 2.0 |
|---|---|---|
| Cold `brief` (empty cache) | 4–9 s per view, several views per question | 4.9 s, 7 requests |
| Full refresh (`brief --fresh`) | | 3.4 s, 7 requests in one parallel round |
| Warm `brief` / `due` / `grades` | | 16 ms / 7 ms / 6 ms, 0 requests |

The GraphQL request asks for current courses by id. `allCourses` also returned every past enrollment: 28.6 s and 1.27 MB, against 4.8 s and 117 KB by id.
