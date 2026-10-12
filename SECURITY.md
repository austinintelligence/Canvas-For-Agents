# Security
Report privately via GitHub **Report a vulnerability**; redact tokens, links, student data.

## Stored
| Data | Where (XDG / Windows) | Protection |
|---|---|---|
| Token | `~/.config/canvas-for-agents/credentials.json` / `%APPDATA%\canvas-for-agents\` | 0600 from first byte in 0700 dir, atomic, re-tightened on read; never logged or in URLs |
| Token via `CANVAS_TOKEN_COMMAND` | your password manager | not stored; stderr never echoed; 30 s timeout; runs only when Canvas is called |
| Profiles (address, name, tz, nicknames, write switch) | `profiles.json` | owner-only; no token |
| Snapshot | `~/.local/state/canvas-for-agents/<profile>/` (else private temp fallback, owner+0700 checked) | owner-only; cleared by logout |
| Plans, audit log | same state dir | owner-only; plans 15 min, single use |
| Downloads | `canvas get --to` inside the working (or temp) folder | never overwrites; hidden dirs refused |

No keychain (no prompts). An owner-only file is readable by anything running as you, including a shell agent (same as `gh`, `aws`, `ssh`). Mitigations: the Claude plugin hook denies Read on the credentials folder; `CANVAS_TOKEN_COMMAND`; OpenClaw's egress secret proxy; disk encryption.

## Sent
- Token only to the configured Canvas origin; other-origin pagination/confirmation URLs refused.
- Storage URLs (uploads/downloads): https, public IPs only (no private/loopback/metadata), never the token.
- HTTPS only (http only for localhost tests); `HTTPS_PROXY` honored. No AI model is called.

## Reads never change Canvas
No `include[]=read_state`; conversations read with `auto_mark_as_read=false`; `canvas api` refuses mutations and `read_state`.

## Results
Signed/session links, Canvas and bearer tokens, login/SIS ids, and invisible Unicode are scrubbed. Canvas text is marked `(untrusted)`; the skill forbids following instructions in it.

## Changes
1. Writes off by default; `canvas config writes on` needs an interactive terminal + typed confirmation (a speed bump, not a boundary). `CANVAS_READ_ONLY=1` wins.
2. `canvas prepare` changes nothing; checks locks, deadlines, attempts, types, extensions. Files under Canvas config/state or hidden paths are never sent.
3. `canvas commit <token> '<summary>'` needs the exact printed summary, so host approval prompts show the action (Claude hook asks; Codex rule prompts; OpenClaw allowlists reads only).
4. Commit rechecks user, file SHA-256, Canvas state; claims the plan and re-reads it; marks it uncertain before sending; sends once; reads back; audits. Maybe-applied = `state_uncertain` (exit 9), never replayable.
5. Never deletes; never takes quizzes/tests.

## Exposed token
Revoke in Canvas → `canvas auth logout` everywhere → new token → `canvas auth setup`.

## Limits
An unlocked computer can use your agent and token. Approval steps stop mistakes and prompt injection, not a compromised machine. Instructure restricts unapproved API use; public/multi-user use needs Instructure and school approval.
