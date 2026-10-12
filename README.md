<p align="center"><img src="assets/canvas-logo.svg" width="320" alt="Canvas for Agents logo"></p>

<h1 align="center">canvas-for-agents</h1>
<p align="center"><strong>Give AI agents a student's Canvas, in one fast command.</strong></p>
<p align="center">Ask what is due, what changed, what an assignment actually requires, or what you need on the final. A small Rust CLI answers from a local snapshot in milliseconds. Changes to Canvas always go through a preview you approve.</p>

<p align="center">
  <a href="docs/guide.md"><strong>Get started</strong></a> ·
  <a href="docs/reference.md">Command reference</a> ·
  <a href="docs/architecture.md">How it works</a> ·
  <a href="SECURITY.md">Security</a>
</p>

<p align="center">
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-8CF2C1"></a>
</p>

## Your agent can work from your real Canvas

Canvas for Agents connects the coding agent you already use to your own school Canvas account. It works with **Claude Code**, **OpenAI Codex**, and **OpenClaw**, or any agent with a shell. Ask normally:

- "What do I need to do this week? Is anything missing?"
- "What changed in my classes since yesterday?"
- "Read the Lab 4 assignment and tell me exactly what the rubric wants."
- "What's my grade in Biology, and what's left?"
- "Download the lab template and help me start it."
- "Reply to the Week 7 discussion. Show me the preview first."

```text
$ canvas brief
canvas brief · Mon 10/13 08:02 CDT · synced 40s ago · complete
DUE NEXT 7 DAYS (2)
a5512  BIO   Lab 4 report        Tue 10/14 23:59  open  20 pts  4.1%
d77    ENG   Week 7 discussion   Fri 10/17 23:59  open  5 pts   1.0%
MISSING OR OVERDUE (1)
a5470  HIST  Reading response 3  Wed 10/08 23:59  missing  10 pts  1.2%
NEW SINCE LAST CHECK (2)
a5401  BIO   Quiz 3: graded 18/20
n9921  CHEM  announcement: Lab moved to room 204
  grades: BIO 91.2% A- · CHEM 84% B · HIST 88.5% B+
NEXT canvas show a5512 --full · canvas show a5470 · canvas due --days 14
```

> The output above shows the shape, not a recording. Your results depend on your courses.

## What an agent can do

| | Command | What you get |
| --- | --- | --- |
| 📅 | `canvas brief` | Everything that matters now, in one call: due soon, missing, new grades and changes, announcements, course grades, unread messages. |
| 🗓️ | `canvas due` | Unfinished work by date. Add `--missing`, or `--by-day` for weekly planning. |
| 📝 | `canvas show a123 --full` | One task packet: instructions, rubric, feedback, linked files, attempts left, and how much of your grade it is worth. |
| 📊 | `canvas grades BIO` | Course grade, assignment groups and weights, graded work, and what is left. |
| 🔔 | `canvas changes` | What changed since you last checked: new grades, moved deadlines, new work, announcements. |
| 🔎 | `canvas find mitosis --kind file` | Typo-tolerant search across assignments, announcements, files, pages, and courses. |
| 📂 | `canvas get f901 --to ./bio` | Download course files so your agent can read them. |
| ✍️ | `canvas prepare …` then `canvas commit …` | Submit, comment, reply, message a teacher, or mark done. Each one is previewed, approved by you, and verified. |

## Setup takes a few minutes

You need your school's Canvas address and a personal access token. Many schools allow tokens under **Account → Settings → Approved Integrations**. If yours does not, this integration is not allowed for your account.

1. **Install the `canvas` command** (Rust 1.89 or newer). From a checkout of this repository:

   ```bash
   scripts/install-local.sh            # Linux and macOS: installs to ~/.local/bin
   cargo install --path . --locked     # Windows, or anywhere with cargo
   ```

2. **Connect your account.** This opens a private page on your computer, outside any chat:

   ```bash
   canvas auth setup
   ```

3. **Give your agent the skill.**

   - Claude Code (adds `/canvas-lms:brief` and asks before any Canvas write):

     ```text
     /plugin marketplace add austinintelligence/Canvas-For-Agents
     /plugin install canvas-lms@canvas-for-agents
     ```

   - Codex or OpenClaw (installs the skill; for Codex, also rules that let reads reach Canvas from the sandbox):

     ```bash
     canvas integrate codex
     canvas integrate openclaw
     ```

[Full guide, including headless servers and troubleshooting →](docs/guide.md)

## Why a CLI, not an MCP server

Coding agents already run shell commands, and a CLI with a short skill costs almost nothing until it is used. Each answer is one command, so the agent spends turns on your question instead of on tool plumbing.

- **One call per question.** `brief` replaces a chain of profile, status, and change lookups.
- **Fast by default.** Answers come from a typed local snapshot. Only stale data is refreshed, mostly with a single GraphQL request. A warm answer makes zero network requests.
- **Small.** A 3.9 MB binary with about 85 dependencies. It starts in about 3 ms and needs no server, daemon, or keychain.
- **Honest.** The first line always says how fresh the data is and whether anything is missing. `PARTIAL` never looks like "nothing due".

[Architecture and design decisions →](docs/architecture.md)

## Safety

- **Writes are off until you turn them on.** You run `canvas config writes on` yourself, in your own terminal.
- **Every change is previewed and approved.** `canvas prepare` changes nothing. The commit line it prints names the action, for example `canvas commit p_… 'submit a5512 file lab4.pdf 412KB'`, so your agent's approval prompt shows exactly what you are approving.
- **Commits are verified, single use, and never retried.** If Canvas cannot confirm a write, the result is `state_uncertain` (exit 9) and the agent must check before doing anything else. Every change is logged in `canvas history`.
- **Reads never change Canvas.** Nothing is marked read, completed, or viewed by looking at it.
- **Your token stays private.** It lives in an owner-only file (`0600`) or comes from your password manager (`CANVAS_TOKEN_COMMAND`). It is never in chat, logs, or URLs. Signed links are scrubbed from every result.
- **Some things are never done.** Nothing is ever deleted, and quizzes and tests are never taken.

[Security policy →](SECURITY.md)

## FAQ

<details><summary><strong>Does Canvas for Agents include an AI model?</strong></summary><br>No. It gives the agent you already use a precise, fast view of Canvas and a safe way to act on it.</details>

<details><summary><strong>Is this allowed at my school?</strong></summary><br>Maybe not. Instructure's API policy restricts unapproved use of the Canvas API. Use this only where your school permits personal access tokens and this kind of integration.</details>

<details><summary><strong>Can it submit my work by accident?</strong></summary><br>No. Writes are off until you enable them, and every submission needs a preview, your approval of that exact preview, and a commit line that names the action. A changed file, deadline, or attempt count invalidates the plan.</details>

<details><summary><strong>What happened to the MCP server?</strong></summary><br>Version 2.0 is CLI-only. Agents with a shell use the CLI and skill directly, which is faster and uses far less context. Version 1.1 (MCP and hosted) stays available: <code>cargo install --git https://github.com/austinintelligence/Canvas-For-Agents --tag v1.1.0</code>.</details>

<details><summary><strong>Can I use it from my phone?</strong></summary><br>Yes, through OpenClaw on your own computer or server. The guide includes a morning-brief automation that messages you on Telegram, WhatsApp, or Discord with no model call at all.</details>

## Project status

Version 2.0 is in development on the `v2` branch. It is tested end to end against a mock Canvas, covering reads, sync, GraphQL fallback, and the full write path. Reads are also verified live against a real school account: a cold `brief` takes about 5 s and a warm one about 16 ms. Writes have not yet been exercised against a live account.

MIT licensed. Contributions are welcome. Start with [AGENTS.md](AGENTS.md).
