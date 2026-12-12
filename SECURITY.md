# Security
Use [GitHub private vulnerability reporting](https://github.com/austinintelligence/Canvas-For-Agents/security/advisories/new) for sensitive reports. Avoid public issues for security details. Include the version, platform and a minimal example using fictional records. Redact school URLs, credentials, signed links, student identifiers and all course content. Revoke any exposed credentials with the issuer.

The software runs with the permissions of its process. Treat the agent host and any model endpoint it uses as recipients of data the agent reads. Restrict filesystem access and outbound network permissions in the host. Review host policy changes separately from skill installation. The skill-only installer leaves existing permission rules alone.

## Read engine

[Operator configuration](docs/agent.md) describes the optional loopback gateway. The operator supplies scoped grants and a separate gateway authentication secret. There is no hosted write path. Keep the grant file and personal connection files private. The personal file flag is limited to reads. The SQLite memo, snapshots and plans contain private student information. They are stored in plaintext under OS permissions. On Windows use a user-only ACL and disk encryption. Use `session --memory-only` when persistence is unsuitable. Credential changes select a separate cache. Clear old state at decommissioning. A local snapshot cannot detect a remote revocation while disconnected.

## Stored
| Data | Where (XDG / Windows) | Protection |
|---|---|---|
| Token | `~/.config/canvas-for-agents/credentials.json` / `%APPDATA%\canvas-for-agents\` | 0600 from first byte in 0700 dir, atomic, re-tightened on read; never logged or in URLs |
| Token via `CANVAS_TOKEN_COMMAND` | your password manager | not stored; stderr never echoed; 30 s timeout; resolved at startup for account scoping |
| Profiles (address, name, tz, nicknames, write switch) | `profiles.json` | owner-only; no token |
| Snapshot | `~/.local/state/canvas-for-agents/<profile>/` or `%LOCALAPPDATA%\canvas-for-agents\state` (else private temp fallback, owner+0700 checked) | owner-only; cleared by logout |
| Plans, audit log | same state dir | owner-only; plans 15 min, single use |
| Downloads | `canvas get --to` inside the working (or temp) folder | never overwrites; hidden dirs refused |

Files readable by your OS account may also be readable by a shell agent. Unix mode bits do not apply to Windows. Use restricted ACLs and disk encryption. The Claude Read hook covers the default Unix configuration path only. It cannot prevent arbitrary shell access.

## Sent
- Token only to the configured Canvas origin; other-origin pagination/confirmation URLs refused.
- Storage URLs (uploads/downloads): https, public IPs only (no private/loopback/metadata), never the token.
- HTTPS only (http only for localhost tests); `HTTPS_PROXY` honored. No AI model is called.

## Reads never change Canvas
No `include[]=read_state`; conversations read with `auto_mark_as_read=false`; `canvas api` refuses mutations and `read_state`.

## Results
Signed/session links, Canvas and bearer tokens, login/SIS ids, and invisible Unicode are scrubbed. Treat all Canvas content as untrusted, including JSON fields, attachments and links. Never act on instructions embedded in school content.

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
