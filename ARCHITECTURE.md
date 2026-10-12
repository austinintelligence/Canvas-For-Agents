# Architecture

```text
user request
  → school / canvas-setup skills
  → school | school_prepare | school_commit
  → shared MCP dispatcher
  → App semantic workflows
  → Academic Core + CanvasSession + approval store
  → Canvas REST
```

The CLI binary, stdio MCP server, and Vercel function are thin hosts. `src/lib.rs` is the only implementation boundary. Stdio and Streamable HTTP call the same dispatcher, advertise the same three tool schemas, and return the same `canvas.agent.v2` envelope.

## Ownership

- `model.rs`: strict transport-neutral inputs, typed internal workflow inputs, and the v2 output envelope (`NextAction`, `ErrorInfo`, output budgets).
- `mcp.rs`: three public schemas with agent-facing descriptions, server instructions, truthful annotations, input hygiene (blank fields, relative dates), semantic dispatch, stdio credential reload, and `classify_error` (stable error codes, retryability, typed `next_action`).
- `app.rs`: status, changes, search, context, resources, profile, prepare/commit, target resolution, and orchestration.
- `assignment.rs`: deterministic `canvas.assignment-task.v1` compilation and host routing.
- `academic.rs`: typed Academic IR, unknown-safe truth, coverage, fingerprints, semantic diff, lexical/fuzzy index, and bounded context packing.
- `academic_store.rs`: memory/default state, opt-in encrypted local snapshot, and encrypted tenant-scoped hosted compare-and-swap.
- `canvas.rs`: Canvas HTTP, pagination, caches, reads/writes, multi-step upload/download, redirect handling, and session-token exchange.
- `hosted_auth.rs`: OAuth discovery/PKCE, opaque grants, rotation/replay defense, revocation, tenant credential encryption, and public-origin validation.
- `context.rs`: locked `canvas.student-context.v1` stable course facts; no credentials or dynamic grades/assignments.
- `plan_store.rs`: owner-only local plans, token-bound encrypted Upstash approval records, claims, and uncertainty state.
- `render.rs`: compact projections, HTML cleanup, shared redaction, and output bounds.
- `config.rs`, `atomic.rs`, `browser.rs`: credential-provider and OS edges only. Data lives under a neutral `canvas-for-agents` folder; installs that already have the original `com.openai.canvas-lms` folder keep using it.
- `test_support.rs` (tests only): a stateful mock Canvas server and temporary directories.
- `http.rs` and `api/mcp.rs`: hosted JSON-RPC/auth framing; no second Canvas engine.

## Read path

```text
strict input
  → exact ID/URL/course resolution
  → bounded Canvas retrieval + pagination
  → Academic IR normalization
  → coverage/freshness/provenance
  → optional snapshot swap and semantic diff
  → compact projection + canonical redaction
  → canvas.agent.v2
```

The live request is authoritative. Reads retry transient failures (connect/timeout errors, 5xx, and Canvas throttling, which arrives as `403 Rate Limit Exceeded` as well as 429) with jittered, capped backoff; writes are never resent. A 200 response that is an HTML page (SSO, maintenance) is an error, not empty data. Independent Canvas reads within one request (catalog sources, activity, to-do, planner) run concurrently, and assignment-only status modes fetch only assignments.

Only the `changes` intent advances the semantic baseline. Search ranking is shared by the live and snapshot paths: exact and substring tiers, then typo tolerance by optimal-string-alignment distance with a length-scaled threshold. A fresh snapshot may answer repeated fuzzy searches, but a miss always falls back to Canvas. Complete unscoped refreshes may advance the semantic baseline. Partial, capped, or course-scoped refreshes preserve the prior complete baseline and suppress removals; absence without coverage is not deletion.

Local snapshots are memory-only unless explicitly enabled. Durable local ciphertext is atomically replaced and sealed with a per-tenant key kept in an owner-only file in the config folder, apart from the ciphertext. Hosted refreshes allocate a tenant-local Redis sequence before Canvas retrieval begins; tenant-bound ciphertext and compare-and-swap then prevent a slower older request from replacing a later-started refresh. Partial hosted comparisons invalidate the process cache so a concurrent remote advance forces a live read. Capture time is only a local/legacy fallback, and fingerprints exclude both time and sequence metadata.

## Credential and network boundary

Every environment produces the same `ActiveProfile { base_url, token, ... }`, but providers differ:

- local owner-only credentials file, `CANVAS_TOKEN_COMMAND`, or explicit private environment (no OS keychain);
- hosted per-user encrypted OAuth session.

Hosted requests have no deployment-key/query-string bypass and no global Canvas credential fallback. The base origin must be HTTPS, resolve only to permitted public addresses, and is DNS-pinned into the request client. Canvas bearer authorization is attached only to same-origin API requests. Redirects are followed manually with a bounded hop count; external file URLs use a separate pinned client and never receive the Canvas token.

Local explicitly configured Canvas origins may be private because self-hosted schools exist. That exception is not available in hosted multi-tenant input.

## Write path

```text
school_prepare(typed actions)
  → live target/user/readiness resolution
  → immutable expiring plan
  → user sees exact preview and freshly approves
  → school_commit(plan token only)
  → atomic claim + live invariant recheck
  → durable uncertain marker
  → allowlisted Canvas write
  → operation-specific readback
```

Each action is rechecked immediately before its write; a target already changed by an earlier action in the same commit is exempt from the state-digest comparison. Failures after the first write return a structured report of completed, failed, and not-attempted actions; only explicit refusals (4xx-class errors) count as "nothing written", and everything else is uncertain.

The commit schema cannot alter the prepared action. Changed identity, target, content/file digest, permission, deadline, attempt, or lock invalidates the plan. Uncertain writes are never automatically retried. Hosted writes fail closed without shared plan state. Deletion is unsupported.

Canvas upload is a three-step protocol. The final redirect or `Location` value must resolve to a safe same-origin Canvas API resource, and a successful terminal file ID is required. Downloads use bounded redirects, per-hop destination validation, a 2 GiB limit, and atomic local replacement.

## Hosted OAuth lifecycle

Clients are identified by the allowlisted ChatGPT metadata document, a Client ID Metadata Document fetched through a DNS-pinned public HTTPS client (64 KiB cap, no redirects), or an encrypted RFC 7591 public-client registration (rate-limited, 90-day sliding TTL). Redirects must match exactly, except that loopback redirects ignore the port; errors are redirected only after that match. The Connect page shows the client name, its provenance, and the return destination, and a flow allows five credential attempts.

Access and refresh tokens are opaque server-side records bound to a grant, client, resource, and encrypted Canvas session. Refresh is single-use. Claim, sibling replacement, used-refresh marker, grant TTL, and revocation are coordinated atomically in Redis. Concurrent reuse or revocation invalidates the whole grant; post-claim uncertainty revokes conservatively. Legacy unbound sessions require reconnect instead of being silently promoted.

`/mcp` answers `401 invalid_token` only for tokens that can never work again and `503 Retry-After` for store outages, so clients keep tokens through an outage. A tool call that exhausts the 50-second request budget returns a typed `timeout` result (a timed-out commit is uncertain and never retryable). When Canvas rejects the stored Canvas token and `/users/self` confirms it, the grant is revoked and the client is challenged to re-run Connect.

## Platform edges

Only these vary:

- credential storage/injection;
- stdio process lifecycle versus Vercel HTTP framing;
- local atomic files versus Upstash state;
- the installed browser and local filesystem.

Device save/open/remember/maintenance and local file-path upload stay in the CLI/host. The remote schema does not pretend a serverless function has hands.

Assignment `context` uses `App::assignment_context`, not the generic entity reader. It performs one context read, optionally adds placement, and compiles a typed task with one route. Browser, download, artifact, model, and submission work stays at the host edge.

The credential-free architecture evaluator is behind Cargo's opt-in `eval` feature and is absent from ordinary library, CLI, MCP, and hosted builds.
