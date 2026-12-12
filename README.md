<p align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="assets/canvas-for-agents-logo.svg"><img src="assets/canvas-for-agents-logo-light.svg" width="560" alt="Canvas for Agents logo"></picture></p>
<h1 align="center">canvas-for-agents</h1>
<p align="center"><strong>A student’s Canvas, for AI agents, in one fast command.</strong></p>

<p align="center">
  <a href="#install-with-an-agent">Install with an agent</a> ·
  <a href="docs/guide.md">Student guide</a> ·
  <a href="docs/agent.md">Agent protocol</a> ·
  <a href="docs/measurements.md">Benchmarks</a> ·
  <a href="SECURITY.md">Privacy</a>
</p>

**Canvas for Agents** gives your AI assistant a way to answer three questions about Canvas LMS. What's due? What does the assignment require? Did Canvas receive my work?

One Rust binary runs on your computer. It can answer from a local snapshot, keep a private session warm across turns and go back to Canvas for live evidence. Bring your own agent. No model API key or background service is required.

**3.0 development build** · Windows, macOS and Linux source install · MIT · Independent project, unaffiliated with Instructure

## Install with an agent

Copy this into a coding agent with terminal access on your computer.

```text
Install Canvas for Agents from https://github.com/austinintelligence/Canvas-For-Agents.
Read the README and docs/guide.md first. Check for an existing canvas binary
and preserve any unrelated installation. Use the locked Cargo install below.
Run canvas capabilities and confirm canvas.agent.v1 and read_only=true.
If you support a listed host, preview and install only that host's skill
using --skill-only. Leave existing files, permissions and write settings alone.
Stop before authentication. Tell me how to run canvas auth setup privately.
Never request, read or print my credentials. Report the installed path and version.
```

### Commands for the installing agent

1. Check for a conflicting `canvas` command with `Get-Command canvas -All` in PowerShell or `command -v canvas` in a POSIX shell. Check `rustc --version` and `cargo --version`. Building requires [Rust 1.89 or newer](https://rustup.rs/) and a native C toolchain for bundled SQLite. See [platform setup and upgrades](docs/guide.md#build-tools).
2. Install the default binary from `main`. The same commands work in PowerShell and POSIX shells.

```sh
cargo install --locked --git https://github.com/austinintelligence/Canvas-For-Agents.git --branch main --bin canvas canvas-lms-agent
canvas --version
canvas capabilities
```

3. Choose **one** host. Review the preview, then run the matching install command. Restart the host so it can discover the skill. A generic shell agent can skip this step.

| Host | Preview | Install |
| --- | --- | --- |
| Codex | `canvas integrate codex --skill-only --dry-run` | `canvas integrate codex --skill-only` |
| Claude Code | `canvas integrate claude --skill-only --dry-run` | `canvas integrate claude --skill-only` |
| OpenClaw | `canvas integrate openclaw --skill-only --dry-run` | `canvas integrate openclaw --skill-only` |

`--skill-only` preserves host permission rules and refuses to overwrite differing skill files. For a briefing command and approval hooks, Claude Code users can choose the [plugin](docs/guide.md#agent-hosts) in place of the standalone skill.

```text
/plugin install canvas-lms --marketplace austinintelligence/Canvas-For-Agents
```

### Connect privately

The student runs this in a personal terminal, where the institution permits personal API access.

```sh
canvas auth setup
canvas focus brief
```

Keep tokens out of prompts, shell arguments, repositories and issue reports. Use a [private connection file](docs/agent.md#personal-use) if you already have one. Local changes require a separate opt-in and approval. The session and gateway support reads only.

## A typical agent turn

> What's due in biology this week, and did Canvas receive my lab report?

```sh
canvas focus due --course BIO --days 7
canvas focus search --course BIO --query "lab report"
canvas open a123 --need prompt,rubric
canvas verify a123 --check receipt
```

Use the course name and assignment reference returned by Canvas. A submitted assignment can disappear from pending work, so search by title to find its reference. Skip `open` if the student only needs the receipt. Report any coverage gaps and distinguish an unverified result from a missing submission.

| Task | Best starting point |
| --- | --- |
| Get a compact overview | `canvas focus brief` |
| Check late or undated work | `canvas focus missing` or `canvas focus undated` |
| Check a deadline live | `canvas verify a123 --check deadline` |
| See a human-readable summary | `canvas brief --peek` |
| Keep a private process between turns | `canvas session --memory-only` |
| Discover operations and limits offline | `canvas capabilities` |

## Build an integration

Use [the skill](skills/canvas-lms/SKILL.md) for a shell agent. Hosts can send one JSON object per line to a persistent child. A batch of independent reads needs one round trip.

```json
{"read":[{"op":"focus","view":"due","days":7},{"op":"focus","view":"missing"}]}
```

- [Python example](examples/session.py) and [tool definitions](docs/tools.json) for `focus`, `open` and `verify`
- [Protocol and gateway](docs/agent.md) for patches, evidence, authentication and operator limits
- [Architecture](docs/architecture.md) for embedding the Rust engine, caching and school traffic
- [Command reference](docs/reference.md) for local files, course materials and actions

The optional `hosted` feature adds a read-only loopback HTTP gateway. It requires an external OAuth broker and trusted ingress for multi-user use. It does not provide a public login service or MCP endpoint.

## What gets faster?

In [one Windows read-only session](docs/measurements.md), the first brief took **3.47 s** and six Canvas calls. Repeated briefs had a **0.037 ms** median and made **zero** additional Canvas calls. A title search took **0.028 ms** at the median. A live deadline check still required a network request. These timings exclude model inference and vary by school, machine and cache state.

## Contribute

Start with [AGENTS.md](AGENTS.md) for the code map, local tests and safety rules. See [what changed](CHANGELOG.md), [migration notes](docs/plan-v3.md) and the [security policy](SECURITY.md). Keep real school data out of public discussions. Licensed under [MIT](LICENSE).
