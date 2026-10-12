# Changelog

## 2.0.0 (unreleased)

A rewrite around how coding agents actually work: one fast CLI and one skill. MCP and the hosted server are gone.

### Added

- **`canvas brief`.** One call returns due work, missing work, new grades and changes, announcements, course grades, and unread messages.
- **Read commands:** `due` (with `--missing`, `--by-day`), `grades <course>`, `changes` (with a cursor per consumer), `show <ref>... --full` (task packet with rubric, feedback, linked files, and grade weight), `find` (typo-tolerant, files and pages included), `course --modules/--syllabus`, `get` (safe downloads), and `history`.
- **Local snapshot with read-through freshness.** Warm answers make zero Canvas requests. Concurrent `canvas` processes share one sync.
- **One GraphQL request for coursework**, with a per-course REST fallback.
- **Write commands:** `prepare submit|comment|reply|message|done|undone|note` and `commit <token> '<summary>'`. Writes are off by default (`canvas config writes on`).
- **Integrations:**
  - One `canvas-lms` skill for Claude Code, Codex, and OpenClaw.
  - A Claude Code plugin with `/canvas-lms:brief` and hooks that ask before writes and protect the token.
  - `canvas integrate codex|openclaw|claude`, which installs the skill and the Codex rules.
- **Self-description and diagnostics:** `canvas guide` (agent manual), `canvas doctor`, and `--json`/`--fields`/`--format tsv` output with stable exit codes.

### Removed

- The MCP server (`canvas mcp`) and its three tools, the hosted Vercel server and OAuth, the eval harness, encrypted durable snapshots, and the `read`, `save`, `maintain`, and `remember` commands. `remember` is now `config alias`.

### Changed

- Binary 7.55 MB → 3.93 MB, dependencies 185 → 85 crates, startup 5.1 ms → 3.4 ms (Apple M1).
- The minimum Rust version is now 1.89.

## 1.1.0

The last MCP release. Install it with `cargo install --git https://github.com/austinintelligence/Canvas-For-Agents --tag v1.1.0`.
