# Canvas for Agents 1.0 product contract

## Boundary

Canvas for Agents is a private student capability, not an endpoint catalog. Canvas owns live school truth; the host owns Calendar, Drive, browser, local files, research, and artifact creation.

```text
one plugin → school/setup skills → three MCP tools → one Rust core → Canvas
```

## MCP surface

`school(intent, query?, course?, from?, to?, mode?, select?, depth?, path?, params?, limit?)` is read-only. Intents are:

- `profile`: non-secret connection facts, current courses with references, codes, teacher names, and dates (ended courses are hidden unless `include_past=true`), and capabilities (local or hosted, file uploads, remembered aliases);
- `status`: `today`, `new`, `grades`, `missing`, `overdue`, `week`, or `unfinished`;
- `changes`: semantic changes (with title, course, and a resolvable reference) plus live activity and to-do evidence;
- `search`: bounded, typo-tolerant discovery;
- `context`: one typed assignment task packet;
- `resources`: files, pages, modules, and related material;
- `raw`: same-origin read-only `/api/` escape hatch.

Input rules:

- Unknown fields fail closed. Blank strings are treated as absent.
- `from`/`to` accept `YYYY-MM-DD` (unpadded forms are canonicalized) or `today`, `tomorrow`, `yesterday`, resolved in the student's Canvas timezone.
- `course` accepts a course ID (`123` or `course:123`), an exact name, code, teacher, or remembered nickname/period, or a phrase that uniquely matches whole words of one course name or code (`Biology` → "AP Biology - Period 2"). Ambiguous or unknown values fail with the candidate courses listed.
- `query` and `target` accept exact references (`course:12/assignment:34`, or the short `assignment:34`), Canvas URLs on the connected origin, or titles. Only `http`/`https` strings are treated as links, so titles like "Quiz: Chapter 3" are searched as titles.
- `raw` shares the normal redaction and output budgets and must stay under `/api/` after URL normalization.

`school_prepare(actions)` accepts 1–16 typed records with `op`, `target`, and optional `text`, `file`, `url`, exact `recipients`, or allowlisted `set` fields. Operations are `submit`, `comment`, `post`, `reply`, `message`, `upload`, `update`, and `publish`. `update` targets assignments and accepts `name`, `description`, `due_at`, `lock_at`, `unlock_at`, and `points_possible`. It resolves live state and returns an immutable plan without writing.

`school_commit(plan)` accepts only the exact plan token and may mutate Canvas. Stdio and HTTP advertise the same three schemas from one function and dispatch through one router.

## Assignment task packet

`school(intent="context")` resolves one assignment, performs one full context read, optionally adds module placement, and returns `canvas.assignment-task.v1` plus its normalized Canvas source record. The typed task includes:

- canonical identity, instructions, rubric, dates, points, submission evidence, readiness, integrity boundary, placement, and coverage;
- stable `file:<id>` resources with name, media type, size, and source reference—never expiring download URLs;
- accepted and recommended formats, external-tool provider/launch reference, named missing inputs, deterministic fingerprint, and one route;
- routes: `assessment_help`, `external_template`, `fill_pdf`, `fill_docx`, `slides`, `sheet`, `canvas_text`, `url`, `local_document`, `handwritten`, or `unknown`.

Routing is deterministic metadata. The plugin never invokes a model, opens a browser, downloads, drafts, edits a document, or submits as part of context compilation. Assessment routes stop at explanation or study help.

## Authentication and network boundary

The credential contract is `{ base_url, access_token }` using the student's personal Canvas token where allowed. Local adapters read an owner-only credentials file (`0600`, XDG config folder), a user-configured `CANVAS_TOKEN_COMMAND`, or an explicit private environment. No OS keychain is used, so no platform prompts. Hosted Connect validates credentials against Canvas and stores encrypted tenant-scoped ciphertext. The MCP client receives opaque app access/refresh tokens, never Canvas credentials.

Hosted Canvas origins are HTTPS-only, resolve to public addresses, and are DNS-pinned. Redirects are manually bounded. Canvas bearer authorization is same-origin only and stripped from external transfer hops. Local explicitly configured self-hosted Canvas may use a private origin; hosted input may not.

Hosted OAuth serves any standards-compliant MCP client: protected-resource and authorization-server discovery, Client ID Metadata Documents (fetched only through a DNS-pinned public HTTPS client) or RFC 7591 registration of public clients, authorization code with mandatory PKCE S256, issuer identification, exact redirect matching (loopback port-agnostic per RFC 8252), resource binding, rotating refresh grants, and revocation. The Connect page names the requesting client and where the browser returns, and bounds credential attempts per flow. Password scraping, cookie import, shared Canvas tokens, and Canvas OAuth impersonation do not exist.

## Truth model

- Canvas remains authoritative; normalized state is derived evidence.
- Missing evidence stays unknown, never silently unsubmitted, complete, absent, or unchanged.
- Canonical serialization produces deterministic fingerprints and semantic diffs.
- Partial, unavailable, safety-capped, or scoped refreshes cannot prove removal or replace a complete baseline.
- Only the `changes` intent advances the semantic baseline; ordinary reads never mark changes as seen.
- Canvas's own `missing` flag is authoritative; excused and paper/no-submission work is never inferred missing.
- Search and packed context are bounded; truncation and incomplete coverage are explicit.
- Memory is the local default. Durable local snapshots are opt-in, encrypted, owner-only, and atomically replaced.
- Hosted snapshots are tenant-bound encrypted records with monotonic compare-and-swap ordering and a 24-hour TTL.

## Write contract

```text
prepare → exact preview → fresh explicit approval → token-only commit → live recheck → write → readback
```

A plan binds schema, profile, origin, user, operation, target state, payload/file digest, creation time, and expiry. Commit atomically claims it and records uncertainty before the first irreversible request. Success requires operation-specific terminal Canvas evidence. Receipts alone are not success; uncertain writes are never retried automatically.

Multi-action plans run in order. A later action on a target this commit already changed is not invalidated by that change. Once any action is applied, every later failure reports exactly which actions were completed, which failed and how (`rejected`, `uncertain`, `not_attempted`), and which were never attempted. A consumed or uncertain plan is reported as such (`plan_consumed`, `plan_uncertain`), never as merely expired, so agents do not re-prepare a write that may already exist. Verified writes are never reported as failures because plan bookkeeping failed afterwards.

## Output and platform contract

Every result uses `canvas.agent.v2`: typed status; normalized data; completeness; evidence/freshness/coverage; untrusted-content metadata; warnings; source references; next action; artifacts; and, on failure, an error block. Structured data is capped at 256 KiB and human text at 32 Ki characters. One canonical boundary removes secrets, signed/session URLs, credential parameters, Canvas tokens, invisible format characters, transient fields, and unnecessary identifiers, while preserving paragraph and list structure.

Local stdio and hosted Streamable HTTP use the same Rust library. Device save/open/remember/maintenance and local file paths remain local. Hosted authentication, approval, and snapshot state are tenant-scoped. Hosted stable student context is disabled to prevent cross-tenant local-state reuse. A long-lived stdio server reloads saved credentials when it is not connected or Canvas rejects the token, so reconnecting does not require restarting the host.

Release requires formatting, locked compile/test, strict Clippy, schema parity, plugin/skill validation (`canvas maintain`, `claude plugin validate`), package inventory/checksum, and authorized hosted readback. Windows/Linux claims require CI or native-host evidence. Public or multi-user distribution remains blocked until Instructure and institutional approval exists.

## Agent contract

`status` is one of `ok`, `partial` (complete=false: truncation, an unreadable source, or a warning), `ambiguous`, `not_found`, `blocked`, or `unknown` (Canvas may have changed and could not be confirmed).

`next_action`, when present, is the recommended follow-up:

| `kind` | Meaning | Extra fields |
|---|---|---|
| `call_tool` | Call `tool`; use `arguments` when given, otherwise supply your own | `tool`, optional `arguments` |
| `use_skill` | Load and follow the named skill | `skill` |
| `host_action` | Work for the host's own capabilities (browser, files, drafting) | — |
| `ask_user` | A human decision is needed first; `tool`/`arguments`, when present, are the call to make only after approval | optional `tool`, `arguments` |
| `wait` | Transient; the same call may succeed later | — |
| `stop` | Report the outcome; do not retry | — |

`school_prepare` always returns `ask_user` with the exact `school_commit` call. `context` returns `host_action` with the assignment route's next step.

On failure, `error` carries a stable `code`, `retryable`, and `message`. Codes are API and are not renamed:

| `error.code` | `status` | Retryable | Typical `next_action` |
|---|---|---|---|
| `auth_required` | blocked | no | `use_skill canvas-setup` (not connected, or Canvas rejected the token) |
| `setup_required` | blocked | no | `use_skill canvas-setup` |
| `config_error` | blocked | no | — |
| `invalid_input` | blocked | no | — (the message says what to fix) |
| `not_found` | not_found | no | `call_tool school` with a broader `search` |
| `ambiguous` | ambiguous | no | `ask_user` (the message lists candidates) |
| `permission_denied`, `locked`, `closed`, `unsupported` | blocked | no | `stop` |
| `rate_limited` | blocked | reads only | `wait` |
| `network_error`, `canvas_unavailable` | blocked | reads only | `wait` |
| `timeout` (hosted request budget) | blocked; `unknown` for commits | reads only | `wait`; commits: `call_tool school` to read the target |
| `canvas_rejected`, `invalid_url`, `local_file_error`, `invalid_state` | blocked | no | — |
| `plan_expired` | blocked | no | `call_tool school_prepare` (nothing was written) |
| `plan_changed` | blocked | no | `call_tool school_prepare` (nothing was written) |
| `plan_busy` | blocked | no | `call_tool school` to read the target (another commit is running or was interrupted) |
| `plan_consumed` | blocked | no | `call_tool school` to read the result |
| `plan_uncertain` | unknown | no | `call_tool school`; never re-prepare blindly |
| `write_rejected` | blocked | no | `stop` (Canvas refused; nothing changed) |
| `partial_write` | partial | no | `stop`; `data` lists `completed`, `failed`, `not_attempted` |
| `state_uncertain` | unknown | no | `call_tool school` to read the target first |

`school_commit` failures are never `retryable`. A commit's `data` on `partial_write`, `write_rejected`, or `state_uncertain` reports `completed` (verified writes), `failed` (`target`, `op`, `write`: `rejected` | `uncertain` | `not_attempted`, `reason`), `not_attempted`, and `plan_state_saved`.

Truncation is reported as a warning with code `truncated` and the true total; review results also include `totals`.
