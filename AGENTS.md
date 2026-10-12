# Working on Canvas for Agents
Users: [docs/guide.md](docs/guide.md). Design: [docs/architecture.md](docs/architecture.md).

```bash
cargo build --locked && cargo test --locked && cargo clippy --locked --all-targets -- -D warnings
python3 scripts/minify.py src/main.rs tests/*.rs tests/mock/mod.rs   # keep golfed style
claude plugin validate .  &&  scripts/gen-reference.sh               # plugin; regenerate docs/reference.md
```
No hosted CI: run all before committing. Tests never touch real Canvas (`tests/mock` = stateful fake REST+GraphQL). Live checks are read-only (`scripts/bench.sh`); never write to a real school account.

## Layout
`src/main.rs` (one file, minified; `rustfmt` disabled), in order: errors (`K`/`E`, codes+exits), utils, CLI (clap), dispatch · profiles/credentials/token command/auth/redaction/SSRF · HTTP client, Canvas reads (one `a|b` path mapper for REST/GraphQL), writes, prepare/commit · model, refs, state rule, store, sync, change log · renderer, HTML, views, admin · text constants. Macros: `f!`=format!, `r![k:v]`=row; `.d()`=unwrap_or_default; `X`=String. `skills/canvas-lms/` (compiled in), `commands/`+`hooks/`+`.claude-plugin/` (Claude), `.codex-plugin/`+`.agents/plugins/` (Codex).

## Invariants
- Only `canvas commit` writes Canvas; no read mutates (read state, module progress, views).
- Commit: uncertain marker before sending; never retry writes; maybe-applied = exit 9, never replayable; never turn a verified write into an error.
- Commit requires the exact printed, shell-safe summary. Writes off by default; enabling needs a terminal.
- Unknown stays unknown: failed sources = `PARTIAL`; first fetch records no changes.
- Token only to the Canvas origin; storage hosts get none and must be public https.
- Everything shown passes `sc` (redaction). No credentials in source/fixtures/logs.
- GraphQL fragments: no field aliases (Canvas counts all aliases toward 20/query).

## Extending
Command/flag: clap in `main.rs` + a view returning `V`; mention in the skill if agents should use it (drift test checks every `canvas …` there); `scripts/gen-reference.sh`. Error: add to `K`/`KT` (codes are API). Source: `Src` + max age + fetch fn + mock route. Write op: `pf`/`apy`/`ck` arms + `sum` + a test in `tests/writes.rs`.
