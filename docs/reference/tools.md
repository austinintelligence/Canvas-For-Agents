# Tool reference

The MCP server exposes three tools. Each has a risk label the host can show: reads never write, previews never write, and only the commit can change Canvas.

## `school` (read-only)

One tool, selected by `intent`:

| `intent` | Purpose | Key arguments |
| --- | --- | --- |
| `profile` | Connection facts, timezone, active and current courses (with references, codes, and teacher names), and what this connection can do. | `include_past` |
| `status` | Lists of work. | `mode`: `today` (default), `new`, `grades`, `missing`, `overdue`, `week`, `unfinished`; plus `from`, `to`, `course`, `query`, `limit` |
| `changes` | What changed since the last check, plus new activity and to-dos. The first run creates a baseline. | `from`, `to`, `course`, `query`, `limit` |
| `search` | Typo-tolerant search. | `query`, `course`, `from`, `to`, `limit` |
| `context` | One assignment's task packet. | `query` (required): a title, a link, or a reference such as `course:12/assignment:34`; `depth` |
| `resources` | Course files, pages, and modules. | `query`, `course`, `limit` |
| `raw` | Read-only GET of a same-origin `/api/` path. | `path`, `params`, `select`, `limit` |

Arguments:

- `course` accepts a course ID, a name, a code, a teacher name, or a remembered nickname or period. An ambiguous value returns the candidate courses instead of guessing.
- `from` and `to` accept `YYYY-MM-DD`, or `today`, `tomorrow`, and `yesterday` in your Canvas timezone.
- `query` on `today` filters both assignments and calendar items.
- Unknown fields are rejected. Blank strings are treated as absent.

## `school_prepare` (preview, never writes)

Takes 1 to 16 actions, each with `op`, `target`, and optional `text`, `file`, `url`, `recipients`, or `set`:

- `submit`: an assignment, with one text, file, or link.
- `upload`: a file to an assignment.
- `comment`, `post`, `reply`: text on a discussion.
- `message`: text to exact recipient IDs. Names are never guessed.
- `update`: an assignment's `name`, `description`, `due_at`, `lock_at`, `unlock_at`, or `points_possible`.
- `publish`: publishes an item.

It resolves each target live, checks readiness (locks, deadlines, attempts, accepted formats), and returns the preview with a plan token that expires in 15 minutes. `file` paths are local-only; a hosted server cannot read them.

## `school_commit` (writes, token only)

Takes only `plan`, the token from `school_prepare`. It rechecks Canvas, applies the change, reads it back, and reports what was verified. Write it only after the student has approved that exact preview.

## Result envelope

Every result is a `canvas.agent.v2` envelope:

```json
{
  "schema_version": "canvas.agent.v2",
  "status": "ok | partial | blocked | ambiguous | not_found | unknown",
  "data": {},
  "completeness": { "complete": true, "truncated": false, "sources": ["canvas"] },
  "warnings": [ { "code": "truncated", "impact": "...", "recovery": "..." } ],
  "next_action": { "kind": "call_tool", "tool": "school_commit", "arguments": { "plan": "p_..." }, "reason": "..." },
  "error": { "code": "rate_limited", "retryable": true, "message": "..." }
}
```

`next_action.kind` is one of `call_tool`, `use_skill`, `host_action`, `ask_user`, `wait`, or `stop`.

## Error codes

These codes are stable. Agents may rely on `error.code` and `error.retryable`.

| `error.code` | `status` | Retryable | Meaning and next step |
| --- | --- | --- | --- |
| `auth_required` | blocked | no | Canvas is not connected or the token was rejected. Use `canvas-setup`. |
| `setup_required` | blocked | no | The local setup is incomplete. Use `canvas-setup`. |
| `config_error` | blocked | no | The server is misconfigured. Report it. |
| `invalid_input` | blocked | no | The request is malformed. The message says what to change. |
| `not_found` | not_found | no | Nothing matched. Search more broadly, then retry with an exact reference. |
| `ambiguous` | ambiguous | no | Several items match. Ask the student, or retry with `course` or an exact reference. |
| `permission_denied`, `locked`, `closed`, `unsupported` | blocked | no | Canvas will not allow it. Report it; do not work around it. |
| `rate_limited` | blocked | yes | Canvas is throttling. Wait, then retry once. |
| `network_error`, `canvas_unavailable`, `timeout` | blocked | yes (reads) | Retry reads once. For commits, read the target first. |
| `plan_expired`, `plan_changed` | blocked | no | Nothing was written. Prepare again and get fresh approval. |
| `plan_busy` | blocked | no | Another commit of this plan is running or was interrupted. Read the target. |
| `plan_consumed`, `plan_uncertain` | blocked / unknown | no | The plan was already committed. Read the target; never re-prepare blindly. |
| `write_rejected` | blocked | no | Canvas refused the change and nothing changed. |
| `partial_write` | partial | no | Some actions were applied and verified. `data` lists them; do not commit again. |
| `state_uncertain` | unknown | no | A write may have reached Canvas. Read the target first. Never retry automatically. |

The complete contract, including commit reports, is in [SPEC.md](../../SPEC.md#agent-contract).
