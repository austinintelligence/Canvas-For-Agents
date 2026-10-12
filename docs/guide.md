# Guide

Install, connect, add the skill to your agent, and fix common problems.

## 1. Install `canvas`

You need Rust 1.89 or newer ([rustup.rs](https://rustup.rs)).

```bash
scripts/install-local.sh                 # from a checkout: installs ~/.local/bin/canvas
cargo install --git https://github.com/austinintelligence/Canvas-For-Agents --locked   # without a checkout
```

Linux, macOS, and Windows are supported. Nothing depends on a desktop session or a keyring, so the same steps work over SSH and in containers.

On Windows, use the MSVC toolchain. The command installs as `%USERPROFILE%\.cargo\bin\canvas.exe`.

## 2. Connect your Canvas account

1. In Canvas, open **Account → Settings → Approved Integrations → New Access Token**. If the button is missing, your school does not allow personal tokens.
2. Run `canvas auth setup`. A page opens on your computer only. Enter your school's Canvas address (a pasted course link works) and the token.
3. Check the connection with `canvas doctor`.

Other ways to sign in:

| Situation | How |
|---|---|
| No browser (SSH) | `canvas auth setup --no-open`, then open the printed link through an SSH tunnel |
| Type the token in the terminal (hidden) | `canvas auth login --url https://school.instructure.com` |
| Token from a password manager | `CANVAS_TOKEN_COMMAND='pass show canvas'`. The command runs only when Canvas is actually called. |
| Containers and CI | `CANVAS_BASE_URL` plus `CANVAS_ACCESS_TOKEN`. Writes need `CANVAS_ALLOW_WRITES=1`. |

Never paste a token into chat.

### Turning writes on

Canvas changes (submit, comment, reply, message, mark done) are off by default. Turn them on yourself, in your own terminal:

```bash
canvas config writes on
```

Every change still needs a preview and your approval. `CANVAS_READ_ONLY=1` forces read-only whatever the profile says.

## 3. Add it to your agent

### Claude Code

```text
/plugin marketplace add austinintelligence/Canvas-For-Agents
/plugin install canvas-lms@canvas-for-agents
```

The plugin adds three things:

- **The `canvas-lms` skill.**
- **`/canvas-lms:brief`.** The briefing arrives inside the command itself, with no tool call.
- **Two hooks.** One always asks before `canvas commit`. The other blocks the agent from reading the credentials folder.

Claude Code asks before every `canvas` command until you allow it. Run `canvas guide recipes` for a settings snippet that allows reads and asks for writes.

If you use Claude Code's sandbox, choose one of these:

- Add your Canvas host to `sandbox.network.allowedDomains`, and `~/.local/state/canvas-for-agents` to `sandbox.filesystem.allowWrite`.
- Add `"canvas *"` to `excludedCommands`.

### Codex

```bash
canvas integrate codex       # skill in ~/.agents/skills, rules in ~/.codex/rules/canvas.rules
```

Codex's sandbox blocks network access by default. The installed rules let read commands run outside the sandbox and make `canvas commit` ask first. Restart Codex after installing.

Without the rules, `canvas` answers from saved data when it can and says `STALE`. Otherwise it stops immediately with exit code 7 and tells you how to fix it.

As a plugin instead: `codex plugin marketplace add austinintelligence/Canvas-For-Agents`, then `codex plugin add canvas-lms@canvas-for-agents`.

### OpenClaw

```bash
canvas integrate openclaw    # skill in ~/.openclaw/skills/canvas-lms
```

OpenClaw runs host commands without asking by default. To be asked before writes, set `tools.exec.mode` to `allowlist` and allow only the read commands. `canvas guide recipes` prints the exact allowlist entry.

A morning brief delivered to your phone, with no model call:

```bash
openclaw automations create "0 7 * * 1-5" --name "Canvas brief" \
  --command-argv '["canvas","brief","--consumer","morning","--quiet-unless-new","NO_REPLY"]' \
  --announce --channel telegram --to <chat>
```

### Any other agent with a shell

Point it at `canvas guide`, the built-in, agent-oriented manual, or copy `skills/canvas-lms` into the agent's skills folder.

## Everyday use

```bash
canvas brief                         # start here
canvas due --by-day                  # this week, grouped by day
canvas show a123 --full              # everything needed to do an assignment
canvas grades bio                    # one course's grade and what is left
canvas changes                       # what changed since last time
canvas find "lab template" --kind file
canvas get f901 --to ./bio           # download, then let the agent read it
canvas config alias bio "AP Biology" # nickname a course
```

Answers come from a local snapshot that refreshes only what is stale (work every 5 minutes, grades every 15). Three flags change that:

- `--fresh` refreshes now.
- `--max-age 30s` sets your own limit.
- `--offline` never calls Canvas.

## Troubleshooting

| You see | Do this |
|---|---|
| `ERROR auth_required` (exit 3) | Run `canvas auth setup` |
| `ERROR auth_invalid` (exit 3) | Your token expired or was revoked. Create a new one and run `canvas auth setup` |
| `network_blocked` (exit 7) | You are inside an agent sandbox. See the Codex or Claude Code sandbox notes above |
| `PARTIAL: …` on line 1 | A source could not be read (a hidden tab, a timeout). The rest of the answer is still valid |
| `writes_disabled` (exit 7) | Run `canvas config writes on` yourself if you want agents to make changes |
| `plan_invalid` (exit 8) | The plan expired, was used, or Canvas changed. Prepare again |
| `state_uncertain` (exit 9) | A write may have happened. Check with `canvas show <ref>` before anything else |
| A GUI agent can't find `canvas` | Desktop apps may not see your shell's PATH. Use the full path from `which canvas` |

Run `canvas doctor` to check the profile, token source, cache folder, network, and sandbox at once.

## Uninstall

```bash
canvas integrate all --remove   # remove installed skills and Codex rules
canvas auth logout              # delete the saved token and cached data
cargo uninstall canvas-lms-agent
```

Then revoke the token in Canvas.
