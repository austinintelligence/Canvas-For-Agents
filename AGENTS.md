# Working on Canvas for Agents

Guidance for anyone changing this repository, human or coding agent. User-facing setup lives in [INSTALL.md](INSTALL.md); the product contract lives in [SPEC.md](SPEC.md).

## Commands

```bash
cargo build --locked
cargo test --locked                                   # unit + mock-Canvas integration tests
cargo test --locked --features hosted                 # include the Vercel server
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo fmt                                             # rustfmt.toml: max_width = 400 (long lines are the house style)
cargo run --quiet -- maintain --root .                # manifests, skills, no credentials; exits 1 on failure
claude plugin validate .                              # Claude Code plugin + marketplace manifests
```

CI (`.github/workflows/ci.yml`) runs fmt, clippy, `maintain`, tests on Linux/macOS/Windows, and an MSRV (1.88) check. Run the first four locally before committing.

Tests never touch a real Canvas account. Use `src/test_support.rs`: `mock_canvas(|method, path, body| MockResponse::json(200, "..."))` serves a stateful fake Canvas on 127.0.0.1, and `TempDir` gives a self-deleting plan directory. `src/app.rs` tests show a full prepare → commit flow against it.

## Layout

| Path | Owns |
|---|---|
| `src/mcp.rs` | The three tool schemas and descriptions, server instructions, dispatch, input hygiene, and `classify_error` (error code, retryability, `next_action`) |
| `src/model.rs` | Inputs, the `canvas.agent.v2` envelope, `NextAction`, `ErrorInfo`, output budgets |
| `src/app.rs` | `AppError`, read workflows (status, search, changes, context, resources, profile), target and course resolution, prepare/commit, and the CLI |
| `src/canvas.rs` | Canvas HTTP: pagination, retries and rate limits, caches, reads and writes, uploads, readback |
| `src/render.rs` | HTML to text, redaction (`scrub_string`), references, file names, compact projections |
| `src/academic.rs`, `src/academic_store.rs` | Snapshot IR, fingerprints, semantic diff, typo-tolerant index, local or hosted snapshot storage |
| `src/assignment.rs` | The `canvas.assignment-task.v1` task packet and deliverable routing |
| `src/plan_store.rs` | Plan records, atomic claims, uncertainty markers (files locally, Upstash hosted) |
| `src/hosted_auth.rs`, `src/http.rs`, `api/mcp.rs` | Hosted OAuth, JSON-RPC framing, the Vercel entry point |
| `src/config.rs`, `src/context.rs` | Profiles, XDG folders, remembered course nicknames; `src/credentials.rs` owns the token file and `CANVAS_TOKEN_COMMAND` |
| `skills/` | Host-neutral agent skills (`school`, `canvas-setup`) |
| `.claude-plugin/`, `.codex-plugin/`, `.mcp.json` | Host plugin manifests; keep them free of personal names |

## Invariants (do not weaken)

- **Reads never write.** `school` is read-only; `school_prepare` never writes; only `school_commit` writes, and only from a plan token.
- **Commit honesty.** A write that may have reached Canvas is `state_uncertain` and is never retried automatically. Once any write lands, every later failure must report what was completed (`AppError::CommitIncomplete`). Never turn a verified write into a plain error.
- **Commit errors are never `retryable`**, without exception. `classify_error` enforces this structurally; keep the tests in `mcp.rs` passing.
- **Unknown stays unknown.** Missing evidence is not "unsubmitted", "absent", or "nothing due". Partial or scoped refreshes never advance the semantic baseline, and only the `changes` intent advances it.
- **Canvas content is untrusted data.** Everything Canvas returns goes through `render::normalize_value` and `scrub_string` before an agent sees it.
- **Same origin only.** The bearer token goes only to the Canvas origin. Raw reads stay under `/api/`, checked after URL normalization.
- **No credentials anywhere** in source, fixtures, logs, URLs, or bundles. Build test tokens at runtime; `maintain` scans for token-shaped literals.

## Extending the agent contract

- **New error:** add an `AppError` variant, then map it in `classify_error` to a stable `snake_case` code, `retryable`, and a `NextAction`. Add it to the table in SPEC.md. Codes are API: don't rename them.
- **New `school` intent or field:** update the schema and its descriptions in `mcp.rs` (agents choose arguments from these), the dispatcher in `call_school`, `skills/school/SKILL.md`, and SPEC.md.
- **References:** emit `EntityRef::key()` or `course:<id>/<kind>:<id>`. Every reference you emit must parse with `render::parse_reference` (round-trip test in `render.rs`).
- **Limits:** when truncating, push `truncation_warning(...)` so the envelope reports `truncated` with the true total.

## Style

- Match the surrounding code: long single-line expressions, `json!` for agent-facing data, `?` with typed `AppError`s, and no `unwrap` on Canvas data.
- Comments explain *why* (Canvas quirks, safety reasons), not what.
- Commit messages: imperative summary, then a bullet list of user-visible effects.
