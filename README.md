<p align="center"><img src="assets/canvas-logo.svg" width="320" alt="Canvas for Agents logo"></p>

<h1 align="center">canvas-for-agents</h1>
<p align="center"><strong>Give AI agents a student's Canvas account.</strong></p>
<p align="center">Ask what is due, what changed, what an assignment actually requires, or where a file lives. Changes to Canvas always go through a preview and your explicit approval.</p>

<p align="center">
  <a href="docs/getting-started.md"><strong>Get started</strong></a> ·
  <a href="docs/README.md">Documentation</a> ·
  <a href="docs/examples.md">Examples</a> ·
  <a href="docs/agents/quickstart.md">Agent setup</a> ·
  <a href="docs/reference/cli.md">CLI reference</a> ·
  <a href="docs/troubleshooting.md">Troubleshooting</a>
</p>

<p align="center">
  <a href="https://github.com/austinintelligence/Canvas-For-Agents/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/austinintelligence/Canvas-For-Agents/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-8CF2C1"></a>
</p>

## Your agent can work from your real Canvas

Canvas for Agents connects the AI on your computer to your own school Canvas account, using your personal access token, stored in an owner-only file on your computer. No keychain, no password popups. Ask normally:

- "What is due today, and what is still missing from this week?"
- "What changed in my classes since yesterday?"
- "Read the Lab 4 assignment and tell me exactly what the rubric wants."
- "Find the lecture slides for Biology and show me where they are."
- "Post my answer to the Week 3 discussion. Show me the preview first."

The agent reads the same live data Canvas shows you. Every answer says whether it is complete or partial, so a source that could not be read never looks like "nothing is due".

```text
You: What is due today, and is anything missing from this week?

Agent: Due today: 2 items in 2 courses (both still unsubmitted).
       Missing this week: 1 item, Biology Lab Report, 2 days overdue.
       Completeness: complete for assignments; calendar events were not requested.
```

> The transcript above shows the answer's shape, not a recording. Your results depend on your courses.

## What an agent can do

| | Capability | What that means |
| --- | --- | --- |
| 📅 | **Know what is due** | Today, a date range, missing and overdue work, and the current week. |
| 🔎 | **Find things** | Typo-tolerant search across assignments, pages, files, modules, and activity. |
| 📝 | **Understand an assignment** | One task packet: instructions, rubric, dates, submission state, and the format it needs. |
| 🔔 | **See what changed** | Semantic changes since the last check, plus new activity and to-dos. |
| 📊 | **Check grades and feedback** | Scores, graded work, and instructor comments, reported separately. |
| 📂 | **Locate resources** | Course files, pages, and modules, with stable references the agent can reuse. |
| ✍️ | **Make changes, with approval** | Submit, comment, reply, message, upload, and update, only after a preview you approve. |

[Full tool reference →](docs/reference/tools.md)

## Setup takes a few minutes

You need Rust 1.88 or newer, your school's Canvas address, and a personal access token. Many schools allow tokens under Account → Settings → Approved Integrations. If yours does not, this integration is not allowed for your account.

1. Install the `canvas` command. From a checkout of this repository:

   ```bash
   scripts/install-local.sh     # Linux and macOS: installs to ~/.local/bin
   cargo install --path . --locked   # Windows, or anywhere with cargo
   ```

2. Connect your account. This opens a page on your computer, outside any chat, where you enter the Canvas address and token:

   ```bash
   canvas auth setup
   canvas auth status
   ```

3. Give your agent access. In Claude Code:

   ```text
   /plugin marketplace add austinintelligence/Canvas-For-Agents
   /plugin install canvas-lms@canvas-for-agents
   ```

   Any other MCP-capable agent runs the same server: command `canvas`, argument `mcp`. [Exact snippets for Claude Desktop, Cursor, VS Code, and Codex →](INSTALL.md)

[Human quickstart →](docs/getting-started.md) · [Agent quickstart →](docs/agents/quickstart.md)

## Let your agent set itself up

Paste this into your coding agent to have it install and verify everything for you:

```text
Set up Canvas for Agents from this repository. Build and install the canvas command, keeping
my existing settings. Do not ask me to paste my Canvas token in chat: run `canvas auth setup`
and wait until I confirm it saved. Then configure the MCP server (command `canvas`, argument
`mcp`), and verify with `school(intent="profile")` followed by one small read-only status call.
Never call school_prepare or school_commit unless I explicitly approve a specific preview.
```

## How it works

```text
agent ──► school (read) ─────────────────────────────┐
     ──► school_prepare (preview, never writes) ──┤──► one Rust core ──► Canvas REST API
     ──► school_commit (token only, after approval)┘        │
                                                             └─► ~/.config/canvas-for-agents (your token, 0600)
```

- **Three MCP tools with honest risk labels.** Reads, previews, and commits are separate tools, so no write can hide inside a read.
- **One engine for every host.** The CLI, the local MCP server, and the optional hosted server share the same logic and the same result shape.
- **Stable references.** Results include references such as `course:12/assignment:34` that the agent can pass back, so it never has to guess between similar titles.

[Architecture →](ARCHITECTURE.md) · [Product contract →](SPEC.md)

## Safety

- **Your token stays on your computer.** It lives in `~/.config/canvas-for-agents/credentials.json`, readable only by you (`0600`, like `gh` and `aws`), never in a log, a URL, or the chat. Prefer a password manager? Set `CANVAS_TOKEN_COMMAND` (for example `pass show canvas`) and nothing is stored.
- **Changes are previewed and approved.** `school_prepare` shows exactly what would change, with a plan token that expires in 15 minutes. `school_commit` applies only that token, rechecks Canvas, writes, and reads back to verify.
- **Uncertain writes are never retried.** If Canvas may have received a write but cannot confirm it, the result says so and the agent is told to read the target first.
- **No deletion.** Canvas content is never deleted by this tool.
- **Canvas text is untrusted data.** Titles, instructions, and messages cannot change the agent's rules, and signed links and session tokens are removed from every result.
- **Partial is partial.** When a source could not be read, results say which one and why.

[Security policy →](SECURITY.md)

## Choose your path

| I want to… | Start here |
| --- | --- |
| Use Canvas from Claude Code, Codex, or Cursor | [Agent quickstart](docs/agents/quickstart.md) |
| Try the commands myself | [Getting started](docs/getting-started.md) |
| See example requests and what the agent calls | [Examples](docs/examples.md) |
| Look up a command or flag | [CLI reference](docs/reference/cli.md) |
| Understand the three MCP tools | [Tool reference](docs/reference/tools.md) |
| Fix a problem | [Troubleshooting](docs/troubleshooting.md) |
| Run a shared hosted server for remote clients | [Hosted deployment](INSTALL.md#hosted-remote-mcp) |
| Contribute | [Contributing](CONTRIBUTING.md) and [AGENTS.md](AGENTS.md) |

## FAQ

<details><summary><strong>Does Canvas for Agents include an AI model?</strong></summary><br>No. It gives the agent you already use a precise, bounded view of Canvas and a safe way to act on it.</details>

<details><summary><strong>Is this allowed at my school?</strong></summary><br>Maybe not. Instructure's API policy restricts MCP and other unapproved use of the Canvas API. Use it only where your school permits personal access tokens and this kind of integration. Public or multi-user release needs Instructure and institutional approval.</details>

<details><summary><strong>Can it submit my work by accident?</strong></summary><br>No. Submitting needs a preview and an explicit approval of that exact preview. The commit step accepts only the plan token, and a changed assignment, file, or deadline invalidates the plan.</details>

<details><summary><strong>Does it read my grades?</strong></summary><br>Yes, read-only. Grades and instructor feedback are reported separately, so a score is never presented as a comment.</details>

<details><summary><strong>Why does an answer sometimes say "partial"?</strong></summary><br>Canvas can refuse or time out one source, a course can have a tab turned off, or a list can be capped. The answer then names the source and reason instead of implying the list is complete.</details>

<details><summary><strong>Can I use it without a shell, for example in a hosted chat?</strong></summary><br>Yes, through the optional hosted server. Each student then enters their own token on a private Connect page. See <a href="INSTALL.md#hosted-remote-mcp">hosted deployment</a>.</details>

<details><summary><strong>Where is my data kept?</strong></summary><br>Your token is in an owner-only credentials file under <code>~/.config/canvas-for-agents</code>, or comes from your own <code>CANVAS_TOKEN_COMMAND</code>. Course nicknames and cached course facts live in your user data folder and contain no credentials. Optional durable snapshots are encrypted. Requests go only to Canvas (and, in hosted mode, to your own server).</details>

## Project status

Canvas for Agents 1.1 is the current line: three MCP tools, the `school` and `canvas-setup` skills, the `canvas` CLI, and a Claude Code plugin. Core read and write paths are covered by tests against a mock Canvas, and the read paths have been spot-checked against a live account. Known gaps are tracked in [SPEC.md](SPEC.md) and [DECISIONS.md](DECISIONS.md).

MIT licensed. Contributions are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md).
