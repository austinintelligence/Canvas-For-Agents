# Troubleshooting

## The keychain asks for my password

macOS asks because the approval is tied to the code signature of the program requesting your token. Two things help:

- Choose **Always Allow** the first time it asks. This is only needed once per signature.
- Reinstall with a stable identity: `CANVAS_SIGN_IDENTITY="Apple Development: Your Name (TEAMID)" scripts/install-local.sh`. Ad-hoc signatures change with every build, so approval does not carry over.

The MCP server asks at most once a minute when it is not connected, so a missing token does not produce a prompt per call.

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
