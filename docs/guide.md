# Student and installation guide

[Home](../README.md) · [Agent protocol](agent.md) · [Command reference](reference.md) · [Privacy](../SECURITY.md)

Install the CLI where the agent runs its shell. A remote container and your laptop have separate executables, credentials and files.

## Build tools

Use [Rust and Cargo](https://rustup.rs/) 1.89 or newer. Cargo compiles bundled SQLite. You need a C toolchain and a linker.

| Platform | Prerequisite | Default executable |
| --- | --- | --- |
| Windows | MSVC with C++ Build Tools and Windows SDK | `%USERPROFILE%\.cargo\bin\canvas.exe` |
| macOS | Xcode Command Line Tools | `~/.cargo/bin/canvas` |
| Linux | C toolchain such as Debian's `build-essential` | `~/.cargo/bin/canvas` |

Check `rustc --version` and `cargo --version`. If another application owns the name `canvas`, choose an isolated Cargo `--root` and use its absolute path. Avoid forced overwrites.

```sh
cargo install --locked --git https://github.com/austinintelligence/Canvas-For-Agents.git --branch main --bin canvas canvas-lms-agent
canvas --version
canvas capabilities
```

For a local checkout run `cargo install --locked --path . --bin canvas`. To pin a Git install, replace `--branch main` with `--rev` followed by the reviewed commit hash. Resolve any uncertain actions before [upgrading](plan-v3.md).

`canvas capabilities` works before connecting. Confirm the schema is `canvas.agent.v1` and `read_only` is true. That flag describes the agent protocol. The local CLI also has an optional action workflow.

## Agent hosts

Choose one installation method for a host. Every method needs the CLI.

| Host | Preview | Default skill directory |
| --- | --- | --- |
| Codex | `canvas integrate codex --skill-only --dry-run` | `~/.agents/skills/canvas-lms` |
| Claude Code | `canvas integrate claude --skill-only --dry-run` | `~/.claude/skills/canvas-lms` |
| OpenClaw | `canvas integrate openclaw --skill-only --dry-run` | `~/.openclaw/skills/canvas-lms` |

Omit `--dry-run` to install. Restart your agent. OpenClaw respects `OPENCLAW_STATE_DIR`. Compare any differing local skill with [this version](../skills/canvas-lms/SKILL.md) before updating. **Running `integrate codex` without `--skill-only` also installs rules allowing commands outside the sandbox.** Review `canvas guide recipes` first.

**Claude Code plugin**. Run these slash commands in Claude Code to install the skill, `/canvas-lms:brief` and approval hooks together. Hooks cannot isolate files from an agent with shell access.

```text
/plugin marketplace add austinintelligence/Canvas-For-Agents
/plugin install canvas-lms@canvas-for-agents
```

**Other agents**. Give a shell agent the [skill instructions](../skills/canvas-lms/SKILL.md). An application can start a persistent [JSON session](agent.md) or embed the Rust library.

## Connect your account

Check institutional policy first. Keep credentials in your own terminal or secret manager. Never paste them into an agent conversation. Multi-user software needs an approved [OAuth integration](https://developerdocs.instructure.com/services/canvas/oauth2/file.oauth).

1. Run `canvas auth setup` privately. Use your school's exact HTTPS Canvas address on the local setup page. The CLI validates the connection and saves a profile.
2. Run `canvas auth status` to inspect your profile and `canvas focus brief` for a first read. Only share results with an agent you trust with school records.
3. To switch accounts, run `canvas auth setup --profile second` and `canvas auth use second`. `canvas auth list` lists profiles.

Without a browser, `canvas auth login --url https://school.instructure.com` prompts for a hidden token in an interactive terminal. Replace the example address. For an existing private file use [connection-file mode](agent.md#personal-use). A trusted launcher can inject `CANVAS_BASE_URL` and `CANVAS_ACCESS_TOKEN`. `CANVAS_TOKEN_COMMAND` supplies a saved profile's token from a password manager at startup, including for offline reads. Set `CANVAS_READ_ONLY=1` to disable Canvas changes.

## Ask a question

| Ask | Try |
| --- | --- |
| What's due in the next week? | `canvas focus due --days 7` |
| Anything without a date? | `canvas focus undated` |
| Which lab did the teacher grade? | `canvas focus changes` and `canvas focus grades` |
| Where's the template? | `canvas find template --kind file --course BIO` |
| What are the instructions? | `canvas open a123 --need prompt,rubric` |
| What feedback did I get? | `canvas open a123 --need feedback` |
| Can I check my receipt? | `canvas verify a123 --check receipt` |

Use actual course names and assignment references. For readable text use `canvas brief --peek`. Without `--peek` a successful, uncut, unfiltered briefing can advance your local change cursor. `canvas focus changes` preserves it.

Work normally refreshes after five minutes. `--fresh` requests a refresh, `--max-age 30s` sets a shorter tolerance and `--offline` limits reads to saved data. Preview can miss assignments. Check `gaps` and `more` before concluding the list is empty. Live verification requires network access.

## Optional local actions

Only a person should run `canvas config writes on` in a terminal. Review the plan, approve the exact change and run the printed command once. An uncertain result requires inspection in Canvas. Never repeat it automatically. See [the action checklist](../skills/canvas-lms/references/writes.md).

## Troubleshooting

| Symptom | Next step |
| --- | --- |
| Agent cannot find `canvas` | Check PATH inside the agent. Restart the host or use the absolute path. |
| `auth_required` or `auth_invalid` | Check the active profile and reconnect privately. |
| `network_blocked` | Review host policy. Use a permitted connection. |
| Partial or stale results | Name the affected scope. Retry later or use a targeted live check. |
| `rate_limited` | Wait before retrying. Avoid polling or parallel refresh loops. |
| `state_uncertain` | Stop. Check the account and `canvas history` before any further action. |

## Uninstall

Preview `canvas integrate codex --skill-only --remove --dry-run`, substituting your host. Omit `--dry-run` to remove matching skill files. If you installed Codex rules separately, also review `canvas integrate codex --remove --dry-run`. Remove marketplace plugins through the host. Use `canvas auth logout PROFILE` for each saved profile, revoke credentials in Canvas and run `cargo uninstall canvas-lms-agent`. Review separately managed connection files and private downloads.
