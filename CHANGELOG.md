# Changelog
## 2.0.0 (unreleased)
CLI-only rewrite for coding agents; MCP and hosted server removed.
- **Added**: `brief`; `due` (`--missing`, `--by-day`); `grades`; `changes` (per-consumer cursors); `show --full`; `find` (files/pages); `course --modules/--syllabus`; `get`; `history`; `prepare`/`commit` (submit comment reply message done undone note; writes off by default); local snapshot with read-through freshness and single-flight sync; one GraphQL request for coursework (REST fallback); one `canvas-lms` skill for Claude Code, Codex, OpenClaw; Claude plugin (`/canvas-lms:brief`, ask-before-write and credential hooks); `integrate`, `guide`, `doctor`; `--json`/`--fields`/`--format tsv`; stable exit codes.
- **Removed**: MCP server and tools, hosted Vercel/OAuth, eval harness, encrypted snapshots, `read`/`save`/`maintain`/`remember` (now `config alias`).
- **Changed**: binary 7.55→3.75 MB, crates 185→85, start 5.1→~3.4 ms; source golfed into one file (234→~130 KB non-ws); Rust ≥1.89.
## 1.1.0
Last MCP release: `cargo install --git https://github.com/austinintelligence/Canvas-For-Agents --tag v1.1.0`.
