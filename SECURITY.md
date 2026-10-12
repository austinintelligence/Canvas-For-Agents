# Security

Canvas for Agents acts on a student's real account. This page says exactly what it stores, what it sends, and what it refuses to do.

## Reporting a vulnerability

Please do not open a public issue. Use GitHub's **Report a vulnerability** (a private security advisory) on the repository. Include the version, the steps, and what you expected. Redact any token, link, or student data.

## What is stored, and where

| Data | Linux and macOS (XDG) / Windows | Protection |
| --- | --- | --- |
| Canvas access token | `~/.config/canvas-for-agents/credentials.json` / `%APPDATA%\canvas-for-agents\` | `0600` file in a `0700` folder. Written atomically and owner-only from the first byte. Never logged, never in a URL. |
| Token from a password manager | Wherever your `CANVAS_TOKEN_COMMAND` reads it | Not stored. The command's error output is never echoed. It runs only when Canvas is called, never for answers served from the snapshot. |
| Profile (address, name, time zone, nicknames, write switch) | `~/.config/canvas-for-agents/profiles.json` | Owner-only. No token. |
| Snapshot (courses, assignments, grades, announcements) | `~/.local/state/canvas-for-agents/<profile>/snapshot.json` | Owner-only. If that folder is read-only (inside an agent sandbox), a per-user folder under the system temp directory is used instead. Deleted by `canvas auth logout`. |
| Plans and the audit log | `~/.local/state/canvas-for-agents/<profile>/plans/`, `audit.jsonl` | Owner-only. Plans expire after 15 minutes and are single use. |
| Downloads | The folder you name with `canvas get --to` | Existing files are never overwritten unless you pass `--overwrite`. |

`XDG_CONFIG_HOME` and `XDG_STATE_HOME` are honored, and `CANVAS_HOME` puts everything under one folder. No OS keychain is used, so nothing prompts for a password.

**Trade-off:** an owner-only file is protected by your account's permissions. Anything running as your user can read it, and that includes a coding agent with shell access. It is the same model as `~/.config/gh/hosts.yml`, `~/.aws/credentials`, and `~/.ssh`. These reduce that exposure:

- The Claude Code plugin ships a hook that denies the agent's Read tool on the credentials folder.
- `CANVAS_TOKEN_COMMAND` keeps the token in a password manager.
- OpenClaw's secret egress proxy keeps the real token out of the agent's environment.
- Full-disk encryption protects a lost or stolen computer.

## What is sent, and to whom

- **Only your Canvas address receives the token.** Every request is checked against the configured origin. Pagination links and confirmation URLs from other origins are refused.
- **File transfers go without the token.** Canvas hands out storage URLs for uploads and downloads. They are contacted only over https, only when they resolve to public addresses (no private, loopback, or cloud-metadata IPs), and never with the token.
- **HTTPS only.** Plain HTTP is accepted only for `localhost`, for tests.
- **Proxy-aware.** `HTTPS_PROXY` is honored, so agent sandboxes and egress proxies work.
- **No AI model is called by this tool.** Your agent receives the results, so treat what it shows as shared with that agent's provider.

## Reads never change Canvas

Reading is side-effect-free:

- Submissions are never fetched with `include[]=read_state`.
- Conversation reads pass `auto_mark_as_read=false`.
- `canvas api` refuses GraphQL mutations and `read_state` parameters.

## Protections in results

- Signed and session links (`verifier`, `signature`, `token`, cloud-storage signatures) are removed from every result and error, including links inside markup.
- Canvas tokens and bearer credentials are removed from text. Login and SIS identifiers are dropped from raw API output.
- Invisible Unicode characters that can hide instructions are stripped.
- Canvas content is labeled as data, not instructions. The skill tells agents never to follow instructions found inside it.

## Changes to Canvas

1. **Writes are off by default.** `canvas config writes on` works only from an interactive terminal and needs a typed confirmation. This is a speed bump against an agent turning writes on by itself, not a hard boundary. `CANVAS_READ_ONLY=1` always wins.
2. **`canvas prepare` changes nothing.** It checks Canvas (locks, deadlines, attempts left, accepted types and extensions) and saves a single-use plan.
3. **`canvas commit <token> '<summary>'` needs the exact summary that prepare printed.** Each host's approval prompt therefore shows what is being approved:
   - The Claude Code plugin hook always asks before `canvas commit`.
   - The Codex rules from `canvas integrate codex` prompt for it.
   - OpenClaw allowlists cover reads only.
4. **Commit rechecks everything before sending:**
   - the signed-in user
   - the file's SHA-256
   - the target's lock, deadline, and attempt state
5. **Commit sends once and verifies.**
   - It marks the plan uncertain before sending, never retries, and reads Canvas back to confirm.
   - A write that may have landed but cannot be confirmed is `state_uncertain` (exit 9). It can never be replayed.
   - Every outcome is appended to the audit log (`canvas history`).
6. **Some things are never done.** Nothing is ever deleted, and quizzes and tests are never taken or submitted.

## If your token may be exposed

1. Revoke the token in Canvas (Account → Settings → Approved Integrations).
2. Run `canvas auth logout` on each computer that stored it.
3. Create a new token and run `canvas auth setup`.

## Known limits

- Anyone with your unlocked computer can use your agent and the token it can read.
- The approval steps protect against mistakes and prompt injection, not against a compromised computer.
- Instructure's API policy restricts unapproved use of the Canvas API. Use this only where your school permits it. A public or multi-user deployment needs approval from Instructure and the institution.
