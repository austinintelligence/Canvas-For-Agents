# Working on Canvas for Agents

Guidance for anyone changing this repository, human or coding agent. Users start at [docs/guide.md](docs/guide.md). The design is in [docs/architecture.md](docs/architecture.md).

## Commands

```bash
cargo build --locked
cargo test --locked                                    # unit tests + end-to-end tests against a mock Canvas
cargo clippy --locked --all-targets -- -D warnings
cargo fmt                                              # rustfmt.toml: long lines are the house style
claude plugin validate .                               # Claude Code marketplace + plugin manifests
scripts/gen-reference.sh                               # regenerate docs/reference.md after changing the CLI
```

There is no hosted CI. Run all of these before every commit.

Tests never touch a real Canvas account. `tests/mock/mod.rs` is a stateful fake Canvas (REST and GraphQL) on loopback. `tests/cli.rs` and `tests/writes.rs` run the real binary against it and check output, request counts, exit codes, and the full prepare → commit flow.

Live checks against a real account are read-only and manual (`scripts/bench.sh`). Never write to a real school account from a test.

## Layout

| Path | Owns |
|---|---|
| `src/cli.rs` | Every command and flag. The single source for `--help`, `canvas guide`, and the skill drift test |
| `src/lib.rs` | Dispatch, output rendering, exit codes |
| `src/sync.rs` | Freshness planner, single-flight sync, change detection (`record_changes`), consumer cursors |
| `src/store.rs` | Snapshot load/save, temp-folder fallback, sync lock |
| `src/model.rs` | Typed snapshot (`Course`, `Work`, `Sub`, …) and `Ref` parsing |
| `src/state.rs` | The one classifier for missing/overdue/open/submitted/graded/excused/done, and grade weight |
| `src/canvas/http.rs` | HTTP: same-origin token, retries for reads only, rate-limit pacing, uploads/downloads with SSRF checks |
| `src/canvas/fetch.rs` | Canvas reads → model (GraphQL dashboard, REST fallback, planner ETag) |
| `src/canvas/write.rs`, `src/plan.rs` | Write ops (preflight, apply, verify), plans, commit, audit |
| `src/views/` | `brief`, `due`, `grades`, `changes`, `show`, `get`, `find`, `course` |
| `src/out.rs` | The `View` model and its text/json/tsv encoders |
| `src/redact.rs`, `src/html.rs` | Scrubbing and HTML-to-text |
| `src/integrate.rs`, `src/admin.rs`, `src/auth.rs` | Skill install and Codex rules, guide/doctor/config/api, sign-in |
| `skills/canvas-lms/` | The one skill for every host (compiled into the binary) |
| `commands/`, `hooks/`, `.claude-plugin/` | Claude Code plugin pieces |
| `.codex-plugin/`, `.agents/plugins/` | Codex plugin and marketplace |

## Invariants (do not weaken)

- **Only `canvas commit` writes to Canvas.** No read path may mutate Canvas state, including read state, module progress, or views. New read parameters must be side-effect-free.
- **Commit honesty.** Mark the plan uncertain before sending. Never retry a write. A write that may have landed is `state_uncertain` (exit 9) and can never be replayed. Never turn a verified write into an error.
- **The summary binds the approval.** `commit` must require the exact summary printed by `prepare`, and summaries must stay shell-safe.
- **Writes stay off by default.** Turning them on needs an interactive terminal.
- **Unknown stays unknown.** A source that failed is reported as `PARTIAL` with its reason, never as empty. The first sync of a source records no changes.
- **Same origin for the token.** The bearer token goes only to the configured Canvas origin. Storage hosts get no token and must be public https.
- **Everything shown passes through `redact::scrub_string`.**
- **No credentials anywhere** in source, fixtures, or logs. Build token-shaped test strings at runtime.

## Extending

- **New command or flag:** edit `src/cli.rs`, add a view that returns a `View`, then run `scripts/gen-reference.sh`. If agents should use it, mention it in `skills/canvas-lms/SKILL.md`. The drift test fails if the skill names a command or flag that does not exist.
- **New error:** add a `Code` with a stable `snake_case` name and an exit code in `src/err.rs`, and document it in `canvas guide errors`. Codes are API; don't rename them.
- **New Canvas source:** add a `Source` with a default max age in `sync.rs`, fetch it in `canvas/fetch.rs` straight into typed structs, and cover it in the mock.
- **New write op:** add an `Op` with preflight, apply, and verify in `canvas/write.rs`, a summary in `plan.rs`, and an end-to-end test in `tests/writes.rs`.

## Style

- Match the surrounding code: long single-line expressions and early returns, typed `serde` structs for Canvas data, and no `unwrap` on Canvas data.
- Comments explain *why* (Canvas quirks, safety), not what.
- Commit messages: an imperative summary, then the user-visible effects.
