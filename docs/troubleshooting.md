# Troubleshooting

## Where is my token?

`canvas auth status` shows the profile, the Canvas address, where the token comes from (`credentials file`, `CANVAS_TOKEN_COMMAND`, `CANVAS_ACCESS_TOKEN`, or `missing`), and the credentials file path. The default file is `~/.config/canvas-for-agents/credentials.json` with `0600` permissions. Nothing uses an OS keychain, so there are no password popups.

Upgrading from a version that used the macOS Keychain or another OS keyring: your profiles and course nicknames are copied over automatically, but the token is not, because reading it would trigger the prompt. Run `canvas auth setup` once. You can then delete the old "canvas-lms-for-agents" item from Keychain Access.

## Using a password manager

Set `CANVAS_TOKEN_COMMAND` to a command that prints the token, and Canvas for Agents never stores it:

```bash
export CANVAS_TOKEN_COMMAND='pass show canvas/token'                 # pass
export CANVAS_TOKEN_COMMAND='secret-tool lookup service canvas'      # GNOME Keyring / KWallet via libsecret
export CANVAS_TOKEN_COMMAND='op read op://Personal/Canvas/token'     # 1Password CLI
```

The profile name is passed in `CANVAS_PROFILE_NAME`. Put the variable where your agent host can see it, for example in the MCP server's `env` block.

## Headless Linux, SSH, and containers

- `canvas auth setup --no-open` prints the local link instead of opening a browser. From your laptop, forward the port (`ssh -L <port>:127.0.0.1:<port> server`) and open the link there.
- `canvas auth login --url https://school.instructure.com` asks for the token in the terminal instead.
- `CANVAS_HOME=/path/to/folder` keeps config, data, and state in one place, which is useful for containers and tests.

## `auth_required` or `setup_required`

Run `canvas auth status`. If it shows no profile or no token, run `canvas auth setup` and finish the page. A running agent picks up new credentials within a minute without a restart. If Canvas itself rejects the token, it was revoked or it expired: create a new one in Canvas and run `canvas auth setup` again.

## The server does not start in my desktop app

Desktop apps often do not inherit your shell's `PATH`. Replace `canvas` in the MCP configuration with the absolute path from `which canvas` (macOS and Linux) or `where canvas` (Windows).

## An answer says "partial"

Read the `warnings`. Common causes:

- **A course tab is turned off** (Files, Pages, or Discussions). Canvas answers 403 or 404 every time. Those courses simply have nothing in that tab.
- **The planner could not be read.** Feedback and calendar sections then say comments were not checked.
- **A list was capped.** Narrow the request with `course`, `from`, or `to`, or raise `limit` up to 100.
- **Canvas is slow or throttling.** Wait a minute and retry the read.

## Results look slow

- The first call of a session loads your courses. Later calls reuse them for two minutes.
- Activity and to-do reads depend on Canvas's own response time. A single activity page can take several seconds on Canvas's side, and Canvas for Agents cannot make Canvas faster.
- Narrow the window. `status mode="today"` is cheaper than `status mode="week"`.

## Feedback looks empty

The feedback section reports instructor comments found through the planner for items due in the requested range. A score alone appears under `graded`, not `feedback`. Widen the range if the comment is on older work.

## A change was refused

The commit rechecks Canvas first. Refusals such as `plan_changed` mean the assignment, its deadline, or the file changed after the preview. Nothing was written. Prepare again and approve the new preview.

## `canvas maintain` fails

It reports the failing check. The most common cause is a generated folder (such as `target/`) or a file with a token pasted into it. Remove the file, then run it again.

## Still stuck

Run the failing command with `--format json` and include the `error.code`, `error.retryable`, and the `warnings` (with secrets removed) in an issue.
