# Security

Canvas for Agents acts on a student's real account, so this page describes exactly what it stores, what it sends, and what it refuses to do.

## Reporting a vulnerability

Please do not open a public issue for a security problem. Use GitHub's **Report a vulnerability** (private security advisory) on the repository. Include the version, the steps, and what you expected. Redact any token, link, or student data.

## What is stored, and where

| Data | Where | Protection |
| --- | --- | --- |
| Canvas access token | OS credential store: Keychain (macOS), Credential Manager (Windows), Secret Service (Linux) | Never written to a file, log, URL, or result. |
| Profile (Canvas address, name, timezone) | `profiles.json` in your user config folder | Owner-only permissions (`0600`); contains no token. |
| Course nicknames, periods, and cached course facts | `student-context.json` in your user data folder | Owner-only permissions; contains no credentials. |
| Pending plans (previews waiting for approval) | `plans/` in your user data folder | Owner-only folder and files; expire after 15 minutes. |
| Optional durable snapshots | User data folder | Encrypted with a key kept in the OS credential store; off by default. |
| Downloads | The folder you name with `--to` or `save` | Written only inside that folder; existing files are renamed, skipped, or replaced only as you choose. |

Data folders use a neutral `canvas-for-agents` name. Installations from the earlier `com.openai.canvas-lms` folder keep using it, so nothing is lost.

## What is sent, and to whom

- Requests go to your Canvas address only. Redirects are followed only within the same origin, and the token is never attached to a request to a different host.
- The token is sent as a bearer credential over HTTPS only. Plain HTTP is accepted only for `localhost`.
- Nothing is sent to an AI model by this tool. The agent you connected receives the results, so treat anything you show it as shared with that agent's provider.
- In hosted mode, requests go to the server you deployed. Each student's Canvas token is encrypted per user with a server key, and the server validates it against Canvas before saving it.

## Protections in the results

- Signed and session links (URLs with `verifier`, `signature`, `token`, or similar parameters) are removed from every result, warning, and error message, including links embedded in markup.
- Canvas Bearer tokens and personal access tokens are removed from text.
- Invisible Unicode characters used to hide instructions are stripped.
- Canvas content is data, not instructions: titles, instructions, and messages cannot change the agent's rules.

## Changes to Canvas

- Every change needs `school_prepare` followed by an explicit approval of that exact preview, then `school_commit` with only the plan token.
- A commit rechecks the target, the file (by digest), the deadline, the lock, and the attempt count. Any change since the preview refuses the plan.
- Writes are never retried automatically. If a write may have reached Canvas but cannot be confirmed, the result is `state_uncertain` and the agent must read the target first.
- Deletion is not supported.

## If your token may be exposed

1. Revoke the token in Canvas (Account → Settings → Approved Integrations).
2. Run `canvas auth logout` on each computer that stored it.
3. Create a new token and run `canvas auth setup`.

## Known limits

- Anyone with access to your unlocked computer can use your agent and the token it can read. Lock your screen and use OS disk encryption.
- The approval step protects against mistakes and prompt injection, not against a compromised computer.
- Instructure's API policy restricts MCP and other unapproved use of the Canvas API. Use this only where your school permits it. Public or multi-user release needs Instructure and institutional approval.
