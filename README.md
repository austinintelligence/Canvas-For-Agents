<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/canvas-for-agents-logo.svg"><img src="assets/canvas-for-agents-logo-light.svg" width="560" alt="Canvas for Agents logo"></picture></p>
<h1 align="center">canvas-for-agents</h1>
<p align="center"><strong>A student's Canvas, for AI agents, in one fast command.</strong><br>What's due, what changed, what an assignment needs, what you need on the final. Canvas changes always go through a preview you approve.</p>
<p align="center"><a href="docs/guide.md"><strong>Get started</strong></a> · <a href="docs/reference.md">Reference</a> · <a href="docs/architecture.md">How it works</a> · <a href="SECURITY.md">Security</a> · <a href="LICENSE"><img alt="MIT" src="https://img.shields.io/badge/license-MIT-8CF2C1"></a></p>

Works with **Claude Code**, **Codex**, **OpenClaw**, or any agent with a shell. Ask normally: "What's due this week?", "What changed since yesterday?", "What does Lab 4's rubric want?", "Reply to the Week 7 discussion; show me first."

```text
$ canvas brief
canvas brief · Mon 10/13 08:02 CDT · age 40s · ok
DUE 7D (1)
a5512  BIO   Lab 4 report        Tue 10/14 23:59  open     20 pts  4.1%
MISSING (1)
a5470  HIST  Reading response 3  Wed 10/08 23:59  missing  10 pts  1.2%
NEW (oldest first) (1)
a5401  BIO   Quiz 3: graded 18/20
  grades: BIO 91.2% A- · CHEM 84% B · HIST 88.5% B+
NEXT canvas show a5512 --full · canvas show a5470 · canvas due --days 14
```

| Command | Gives |
|---|---|
| `canvas brief` | due, missing, new grades/changes, announcements, grades, unread, in one call |
| `canvas due` | unfinished work; `--missing`, `--by-day` |
| `canvas show a123 --full` | instructions, rubric, feedback, links, attempts, grade weight |
| `canvas grades BIO` | grade, groups/weights, graded, left |
| `canvas changes` | new grades, moved deadlines, new work, announcements |
| `canvas find mitosis --kind file` | typo-tolerant search incl. files/pages |
| `canvas get f901 --to ./bio` | download for the agent to read |
| `canvas prepare …` → `canvas commit …` | submit, comment, reply, message, mark done: previewed, approved, verified |

## Setup
1. Install (Rust 1.89+): `scripts/install-local.sh`, or `cargo install --path . --locked`.
2. Connect (private local page; token never in chat): `canvas auth setup`.
3. Add to your agent:
   - Claude Code: `/plugin marketplace add austinintelligence/Canvas-For-Agents` then `/plugin install canvas-lms@canvas-for-agents`
   - Codex / OpenClaw: `canvas integrate codex` · `canvas integrate openclaw`

[Full guide →](docs/guide.md)

## Why a CLI
- **One call per question**; a skill costs ~one line of context until used.
- **Fast**: answers come from a local snapshot; only stale data refreshes, mostly via one GraphQL request. Live: cold brief ~5 s / 7 requests, warm ~15 ms / 0.
- **Small**: one 3.8 MB binary, 85 crates, ~3 ms start; no server, daemon, or keychain.
- **Honest**: line 1 says freshness and `PARTIAL` sources; missing data never looks like "nothing due".

## Safety
- Writes are **off** until you run `canvas config writes on` in your own terminal.
- `canvas prepare` changes nothing; the printed `canvas commit p_… 'submit a5512 file lab4.pdf 412KB'` names the action, so your agent's approval prompt shows it.
- Commits are single use, rechecked, verified by readback, never retried, and logged (`canvas history`). Uncertain = `state_uncertain`: stop and check.
- Reads never mark anything read. Token: owner-only file or `CANVAS_TOKEN_COMMAND`; never in chat/logs/URLs; signed links scrubbed.
- Never deletes; never takes quizzes/tests.

## FAQ
<details><summary>Allowed at my school?</summary>Maybe not: Instructure restricts unapproved API use. Use only where personal tokens and this use are permitted.</details>
<details><summary>Accidental submissions?</summary>No: writes off by default; each needs a preview, your approval of exactly it, and a commit line naming the action.</details>
<details><summary>MCP?</summary>2.0 is CLI-only. 1.1 (MCP + hosted): <code>cargo install --git https://github.com/austinintelligence/Canvas-For-Agents --tag v1.1.0</code>.</details>
<details><summary>From my phone?</summary>OpenClaw on your machine; the guide has a no-model morning brief to Telegram/WhatsApp/Discord.</details>

Status: 2.0 in development (`v2` branch); tested end to end against a mock Canvas and verified read-only against a live school account. MIT. Contributing: [AGENTS.md](AGENTS.md).
