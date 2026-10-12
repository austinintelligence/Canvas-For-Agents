# Guide
## Install
Rust 1.89+ ([rustup.rs](https://rustup.rs)): `scripts/install-local.sh` (→ `~/.local/bin/canvas`) or `cargo install --git https://github.com/austinintelligence/Canvas-For-Agents --locked`. Linux, macOS, Windows (MSVC); no desktop session/keyring needed (works over SSH, in containers).

## Connect
1. Canvas → Account → Settings → New Access Token (missing = school disallows tokens).
2. `canvas auth setup` (local-only page; paste address + token). Check: `canvas doctor`.

| Situation | Use |
|---|---|
| SSH / no browser | `canvas auth setup --no-open` + SSH tunnel |
| Hidden prompt | `canvas auth login --url https://school.instructure.com` |
| Password manager | `CANVAS_TOKEN_COMMAND='pass show canvas'` (runs only when Canvas is called) |
| Containers | `CANVAS_BASE_URL` + `CANVAS_ACCESS_TOKEN`; writes need `CANVAS_ALLOW_WRITES=1` |

Never paste tokens into chat. Writes: `canvas config writes on` (your terminal; each write still previewed + approved). `CANVAS_READ_ONLY=1` forces read-only.

## Agents
**Claude Code**: `/plugin marketplace add austinintelligence/Canvas-For-Agents`, `/plugin install canvas-lms@canvas-for-agents`. Adds the skill, `/canvas-lms:brief` (briefing inlined, no tool call), and hooks: ask before `canvas commit`, deny reading the credentials folder. Allow reads without prompts: `canvas guide recipes`. Sandbox: add your Canvas host to `sandbox.network.allowedDomains` and `~/.local/state/canvas-for-agents` to `sandbox.filesystem.allowWrite`, or `excludedCommands: ["canvas *"]`.

**Codex**: `canvas integrate codex` (skill → `~/.agents/skills`, rules → `~/.codex/rules/canvas.rules`: reads run outside the sandbox, commit prompts). Restart Codex. Without rules: saved data marked `STALE`, else exit 7 instantly. Plugin: `codex plugin marketplace add austinintelligence/Canvas-For-Agents`, `codex plugin add canvas-lms@canvas-for-agents`.

**OpenClaw**: `canvas integrate openclaw`. Default exec mode `full` never asks; set `allowlist` and allow reads only (`canvas guide recipes`). Morning brief, no model:
```bash
openclaw automations create "0 7 * * 1-5" --name "Canvas brief" --command-argv '["canvas","brief","--consumer","morning","--quiet-unless-new","NO_REPLY"]' --announce --channel telegram --to <chat>
```
**Other**: `canvas guide`, or copy `skills/canvas-lms`.

## Use
`canvas brief` · `canvas due --by-day` · `canvas show a123 --full` · `canvas grades bio` · `canvas changes` · `canvas find "lab template" --kind file` · `canvas get f901 --to ./bio` · `canvas config alias bio "AP Biology"`. Freshness: work 5m, grades 15m; `--fresh`, `--max-age 30s`, `--offline`.

## Troubleshooting
| Seen | Do |
|---|---|
| `auth_required`/`auth_invalid` (3) | `canvas auth setup` (new token if expired) |
| `network_blocked` (7) | agent sandbox: see Codex/Claude notes |
| `PARTIAL: …` | a source failed (hidden tab, timeout); rest valid |
| `writes_disabled` (7) | `canvas config writes on` (you) |
| `plan_invalid` (8) | prepare again |
| `state_uncertain` (9) | maybe applied: `canvas show <ref>` first |
| GUI agent can't find `canvas` | use the full path from `which canvas` |

## Uninstall
`canvas integrate all --remove` · `canvas auth logout` · `cargo uninstall canvas-lms-agent` · revoke the token in Canvas.
