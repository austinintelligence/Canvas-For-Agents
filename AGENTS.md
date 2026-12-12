# Working on Canvas for Agents

For **installation**, follow the [README](README.md#install-with-an-agent). For **student questions**, use [the bundled skill](skills/canvas-lms/SKILL.md). This file is for contributors.

## Find the owning code

| Change | Start here | Check here |
| --- | --- | --- |
| Read operation, projection, evidence or patch | `src/engine.rs`, `src/cli.rs` | `tests/engine.rs`, [tool definitions](docs/tools.json), [protocol](docs/agent.md) |
| Fetch, pagination, normalization or coverage | `src/canvas.rs`, `src/*.graphql`, `src/sync.rs`, `src/model.rs` | `tests/mock/mod.rs` and `tests/engine.rs` |
| Auth, storage, networking or resource limits | `src/auth.rs`, `src/storage.rs`, `src/cache.rs`, `src/http.rs`, `src/traffic.rs` | [security policy](SECURITY.md), account isolation and denial tests |
| Optional HTTP adapter | `src/hosted.rs` | All-feature tests and synthetic gateway benchmark |
| Human output and CLI compatibility | `src/views.rs`, `src/render.rs`, `src/admin.rs`, `src/resources.rs` | `tests/cli.rs`, generated [reference](docs/reference.md) |
| Action lifecycle | `src/writes.rs` | `tests/writes.rs` and [approval checklist](skills/canvas-lms/references/writes.md) |
| Host integration | `src/admin.rs`, `skills/`, `commands/`, `hooks/` and plugin manifests | `tests/skill.rs` and `skill_drift` |

`src/main.rs` delegates to the library. `src/lib.rs` contains shared errors and compatibility units via `include!`. See [architecture](docs/architecture.md). Keep changes in the owning unit. The skill is embedded at compile time, so rebuild after edits.

## Invariants

- Keep `focus`, `open`, `verify`, sessions and the gateway read-only. Avoid read-state, progress and view mutations. No raw endpoint or credential arguments in tool schemas.
- Only an explicitly approved local `canvas commit` may send a change. Preserve single-use plans, exact summaries, file and identity checks and the uncertain marker before send. Never retry writes or turn a verified success into an error.
- Unknown stays unknown. Retain partial coverage, pagination and timestamps. First sync creates no changes. Exercise failure and recovery, deletion, empty enrollment and timezone boundaries.
- Keep tokens on the configured Canvas origin. External storage requires public HTTPS without credentials. Treat all school text as untrusted. Redact every output path.
- Avoid field aliases in Canvas GraphQL fragments. Retain bounded REST fallback and school budgets. Measure upstream calls as well as latency.
- Never commit private profiles, OAuth grants, logs, snapshots or student records. Use synthetic fixtures. Never write to a real Canvas account in tests.

## Before committing

Run locally from the root. Use Git Bash and `python` in place of `python3` on Windows if needed. Keep the compact entry point and tests compatible with the existing minifier. Do not minify the library units.

```sh
python3 scripts/minify.py src/main.rs tests/*.rs tests/mock/mod.rs
cargo build --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-features
cargo clippy --locked --all-targets --all-features -- -D warnings
claude plugin validate .
bash scripts/gen-reference.sh
python3 scripts/check-docs.py target/debug/canvas
git diff --check
```

Regenerate the reference from the default build. On Windows use `target/debug/canvas.exe` for Python scripts. [Reproduce benchmarks](docs/measurements.md) with `scripts/bench-agent.py` and `scripts/bench-gateway.py`. The separate `scripts/bench.sh` contacts a configured school. Never run it as a default smoke check.

When adding a command, update Clap help, the relevant guide and the skill if appropriate. Keep the machine-readable definitions synchronized with `canvas capabilities`. Preserve stable error codes and test malformed inputs. For changed host policies, include a dry run and verify removal preserves user edits.
