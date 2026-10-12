# Architecture
One Rust binary agents call through their shell; no server, daemon, or MCP. Source: `src/main.rs` (dense, single file) + `skills/` (compiled in).
```text
argv → CLI → read views ◄─ snapshot (typed, change log, cursors) ◄─ sync (stale sources only, one parallel round, file lock) ◄─ HTTP (ureq+rustls, ≤4 parallel, rate-limit aware) ◄─ Canvas GraphQL + REST
       → prepare → plan file (no Canvas write)
       → commit → recheck → write once → read back → audit.jsonl
       → View → text | json | tsv
```
## Decisions
- **CLI + skill, not MCP**: ~one skill line of context until used (1.1 loaded ~9 KB of schemas per session). One command per question.
- **Read-through freshness**: each command names its sources (`courses work announcements planner inbox user`); only stale ones fetch (work/planner/inbox 5m, courses/announcements 15m, user 24h). Warm = 0 requests, no token, no `CANVAS_TOKEN_COMMAND` run.
- **One GraphQL request** for assignments + own submissions + groups of current courses, requested by id with aliases. Not `allCourses` (also every past enrollment: live 28.6 s / 1.27 MB vs 4.8 s / 117 KB). No field aliases: Canvas counts every alias toward 20 per query (found live). Pitfalls handled: `gradingPeriodId: null`, explicit submission states. Failing courses fall back to REST.
- **One mapper**: lookups like `due_at|dueAt` read REST or GraphQL.
- **Single-flight**: sync holds `std::fs::File::lock`; parallel processes wait and reuse.
- **One state rule** for missing/overdue/open/submitted/graded/excused/done/offline.
- **Change log + per-consumer cursors**: advanced only past what was shown; `--consumer morning` never steals interactive news. First fetch of a source records nothing.
- **Single-action plans**; commit line names the action; uncertain marker written before sending.
- **Reads never mutate**: no `read_state`; conversations with `auto_mark_as_read=false`; `canvas api` refuses mutations.
- **Sandbox-aware**: read-only state → private 0700 temp fallback (owner-checked); `CODEX_SANDBOX_NETWORK_DISABLED` → saved data `STALE` or instant exit 7; `HTTPS_PROXY` honored.
- **Output**: status line first, `NEXT` last (hosts keep head+tail). Terse text 770 tokens vs compact JSON 1,477 vs pretty 2,021 on one 23-item brief (o200k).
- **Golfed source**: one file, no comments, `f!`/`r!` macros, `.d()`, `X`=String; `scripts/minify.py` keeps it minified; tests and clippy guard behavior. Rationale lives here and in SECURITY.md.

## Dependencies
`clap` (help = agent docs) · `ureq`+`rustls` (sync HTTP) · `jiff` (system tz db; chrono-tz cost 1.7 ms + 4.5 MiB per start) · `serde`/`serde_json` · `sha2`/`getrandom` · `url` (strict same-origin/SSRF parsing) · `rpassword`.

## Measurements (Apple M1)
| | 1.1 | 2.0 |
|---|---|---|
| Binary / crates | 7.55 MB / 185 | 3.75 MB / 85 |
| `--version` | 5.1 ms, 7.7 MiB | ~3.4 ms, 2.6 MiB |
| Source (non-ws) | 234 KB, 28 files | ~130 KB, 1 file |
| Live cold / refresh / warm brief (11 courses) | 4–9 s per view, ~20–40 requests | 5.0 s · 3.8 s · 15 ms; 7 · 7 · 0 requests |
