# Canvas changes

Changes are named by what the person wants to do, not by a Canvas address.

Supported actions include:

- `submit` a file, text entry, or link
- `comment`, `post`, or `reply`
- `message` exact Canvas recipient IDs. Names alone are ambiguous and must not be guessed.
- `upload` a file
- `update` supported course material
- `publish` supported items
- deletion is intentionally unsupported

Discussion replies must target a discussion. Submissions and uploads must target an assignment. Unsupported Canvas actions stay unsupported instead of being sent as a guessed request.

An action has a target and may include text, a local file, a link, recipients, or allowlisted fields. `update` targets an assignment and accepts only `name`, `description`, `due_at`, `lock_at`, `unlock_at`, and `points_possible`; `publish` takes no fields.

Before a submission, check the assignment, course, accepted file types, due and lock dates, current attempt, and whether another attempt is allowed. A changed file or target invalidates its plan.

Canvas is not transactional across unrelated changes. If one part of a multi-action plan succeeds and another fails, the commit result's `data` lists `completed`, `failed`, and `not_attempted`; tell the user exactly which parts remain applied, and do not commit or re-prepare the plan to "finish" it without reading the targets first.

Some Canvas features depend on the school’s permissions or outside tools. An unsupported change should stay unsupported rather than falling back to an unrestricted request.
