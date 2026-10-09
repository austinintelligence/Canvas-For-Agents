# Canvas for Agents 1.0 product contract

## Boundary

Canvas for Agents is a private student capability, not an endpoint catalog. Canvas owns live school truth; the host owns Calendar, Drive, browser, local files, research, and artifact creation.

```text
one plugin → school/setup skills → three MCP tools → one Rust core → Canvas
```

## MCP surface

`school(intent, query?, course?, from?, to?, mode?, select?, depth?, path?, params?, limit?)` is read-only. Intents are:

- `status`: `today`, `new`, `grades`, `missing`, `overdue`, `week`, or `unfinished`;
- `changes`: semantic changes plus live activity/to-do evidence;
- `search`: bounded fuzzy discovery;
- `context`: one typed assignment task packet;
- `resources`: files, pages, modules, and related material;
- `raw`: same-origin read-only `/api/` escape hatch;
- `profile`: non-secret connection facts.

Unknown fields fail closed. `raw` shares the normal redaction and output budgets.

`school_prepare(actions)` accepts 1–16 typed records with `op`, `target`, and optional `text`, `file`, `url`, exact `recipients`, or allowlisted `set` fields. Operations are `submit`, `comment`, `post`, `reply`, `message`, `upload`, `update`, and `publish`. It resolves live state and returns an immutable plan without writing.

`school_commit(plan)` accepts only the exact plan token and may mutate Canvas. Stdio and HTTP advertise the same three schemas from one function and dispatch through one router.

## Assignment task packet

`school(intent="context")` resolves one assignment, performs one full context read, optionally adds module placement, and returns `canvas.assignment-task.v1` plus its normalized Canvas source record. The typed task includes:

- canonical identity, instructions, rubric, dates, points, submission evidence, readiness, integrity boundary, placement, and coverage;
- stable `file:<id>` resources with name, media type, size, and source reference—never expiring download URLs;
- accepted and recommended formats, external-tool provider/launch reference, named missing inputs, deterministic fingerprint, and one route;
- routes: `assessment_help`, `external_template`, `fill_pdf`, `fill_docx`, `slides`, `sheet`, `canvas_text`, `url`, `local_document`, `handwritten`, or `unknown`.

Routing is deterministic metadata. The plugin never invokes a model, opens a browser, downloads, drafts, edits a document, or submits as part of context compilation. Assessment routes stop at explanation or study help.

## Authentication and network boundary

The credential contract is `{ base_url, access_token }` using the student's personal Canvas token where allowed. Local adapters use the OS credential vault or an explicit private environment. Hosted Connect validates credentials against Canvas and stores encrypted tenant-scoped ciphertext. The MCP client receives opaque app access/refresh tokens, never Canvas credentials.

Hosted Canvas origins are HTTPS-only, resolve to public addresses, and are DNS-pinned. Redirects are manually bounded. Canvas bearer authorization is same-origin only and stripped from external transfer hops. Local explicitly configured self-hosted Canvas may use a private origin; hosted input may not.

Hosted OAuth serves any standards-compliant MCP client: protected-resource and authorization-server discovery, Client ID Metadata Documents (fetched only through a DNS-pinned public HTTPS client) or RFC 7591 registration of public clients, authorization code with mandatory PKCE S256, issuer identification, exact redirect matching (loopback port-agnostic per RFC 8252), resource binding, rotating refresh grants, and revocation. The Connect page names the requesting client and where the browser returns, and bounds credential attempts per flow. Password scraping, cookie import, shared Canvas tokens, and Canvas OAuth impersonation do not exist.

## Truth model

- Canvas remains authoritative; normalized state is derived evidence.
- Missing evidence stays unknown, never silently unsubmitted, complete, absent, or unchanged.
- Canonical serialization produces deterministic fingerprints and semantic diffs.
- Partial, unavailable, safety-capped, or scoped refreshes cannot prove removal or replace a complete baseline.
- Search and packed context are bounded; truncation and incomplete coverage are explicit.
- Memory is the local default. Durable local snapshots are opt-in, encrypted, owner-only, and atomically replaced.
- Hosted snapshots are tenant-bound encrypted records with monotonic compare-and-swap ordering and a 24-hour TTL.

## Write contract

```text
prepare → exact preview → fresh explicit approval → token-only commit → live recheck → write → readback
```

A plan binds schema, profile, origin, user, operation, target state, payload/file digest, creation time, and expiry. Commit atomically claims it and records uncertainty before the first irreversible request. Success requires operation-specific terminal Canvas evidence. Receipts alone are not success; uncertain writes are never retried automatically.

## Output and platform contract

Every result uses `canvas.agent.v2`: typed status; normalized data; completeness; evidence/freshness/coverage; untrusted-content metadata; warnings; source references; next action; and artifacts. Structured data is capped at 256 KiB and human text at 32 Ki characters. One canonical boundary removes secrets, signed/session URLs, credential parameters, transient fields, and unnecessary identifiers.

Local stdio and hosted Streamable HTTP use the same Rust library. Device save/open/remember/maintenance and local file paths remain local. Hosted authentication, approval, and snapshot state are tenant-scoped. Hosted stable student context is disabled to prevent cross-tenant local-state reuse.

Release requires formatting, locked compile/test, strict Clippy, schema parity, plugin/skill validation, package inventory/checksum, and authorized hosted readback. Windows/Linux claims require CI or native-host evidence. Public or multi-user distribution remains blocked until Instructure and institutional approval exists.
