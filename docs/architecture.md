# Architecture

## Runtime

The Rust library exposes `Engine::new`, `Engine::execute` and `Engine::read_line`. The CLI is the executable adapter. The [protocol guide](agent.md) covers prompt surfaces, request limits, account scope and operator setup. All source state is attached to a single connection. No global active user exists.

| Component | Responsibility |
|---|---|
| `engine.rs` | Strict read commands, assignment resolution, due-time and title indexes, changes, evidence, response caching and patches |
| `sync.rs` and `model.rs` | Select required sources, apply successful results, retain uncertainty, normalize work, track changes and delivery |
| `canvas.rs`, `work.graphql` and `preview.graphql` | Source projections, pagination and course-scoped REST fallback |
| `http.rs` and `traffic.rs` | Origin checks, connection pooling, concurrency gates, request accounting, retry limits and throttling |
| `storage.rs` and `cache.rs` | Credential-scoped snapshot publication, file locking and bounded SQLite memoization |
| `hosted.rs` | Optional authenticated loopback HTTP gateway with a common budget per school |
| `cli.rs`, `views.rs` and `render.rs` | Existing command compatibility, human formatting, projections, delivery acknowledgement |
| `auth.rs`, `writes.rs` and `admin.rs` | Local profiles and credentials, explicit plans, approvals, verification, downloads and integration management |

The CLI compatibility units share private items using `include!` in `lib.rs`. Engine, traffic, cache and hosted code have explicit module boundaries. Legacy features still use the original domain types. The user-visible CLI, profile setup and action ledger remain separate from the read-only protocol.

## Workload reads

1. Parse a bounded request and choose only the required sources. Course membership and the current student anchor cross-course reads. Identity and membership can load together. Brief also checks planner, announcements and unread messages. A first dashboard preview only needs identity and its query. Its coverage is always partial.
2. Begin with a lightweight inventory for workload reads. Use batched course IDs, explicit self filtering, explicit workflow states and all grading periods. Each connection has its own cursor. Invalid connections or errors lead to bounded REST fallback with the same school budget. A rich command upgrades a light inventory before relying on grade groups or discussion IDs. Preserve a rich inventory once obtained.
3. Publish one snapshot generation. Prune removed courses, including a successful empty enrollment list. Unreadable courses create gaps. A course permission failure omits its student rows. A broader transport failure can leave historical evidence with an explicit gap. Rebuild the active index after a generation change. Relative due windows end at local midnight. Course content remains untrusted.
4. At rest a hash of origin, profile and credential selects a private directory. Credential rotation intentionally starts cold. The primary snapshot is a versioned JSON file replaced atomically. The SQLite memo stores sanitized assignment and feedback responses and remote search results, including short-lived denial markers. A successful empty search is reusable. The file has a 2,048-page ceiling and a 256-entry retention target. Missing or unwritable memo storage degrades to direct reads.
5. In a running engine, reuse indexes, bounded query matches, the last patchable result and one encoded output. Serialized reuse is limited by the next local calendar boundary, task transitions, source expiration, snapshot modification time and a 30-second ceiling. Verification bypasses it. The response's original observation timestamp remains intact.

The source defaults are five minutes for work, planner and inbox, fifteen minutes for courses and announcements, and one day for user metadata. A stale inventory is reconciled with a batch fetch. This build has no subscribed event stream or generic incremental assignment feed. A fresh submission read alone cannot establish an exhaustive list of changes. The planner and dashboard can both omit relevant work.

## Boundaries

- A CLI sync holds an account-specific file lock across refresh. Shared HTTP workers use a per-grant mutex plus an origin budget. No locking mechanism spans gateway instances. A single deployment must own each school's upstream budget.
- One-shot CLI output, retained patches and journal consumers are distinct. A CLI consumer advances after an unfiltered, uncut, successful output flush. A patch requires an exact retained base. Consumers should resynchronize after history expiry.
- A bounded read batch is ordered. It cannot submit, launch code, choose a different endpoint or send arbitrary API requests. Existing local approval commands remain the only path to side effects.
- Old snapshots and plan directories are intentionally excluded. Resolve any uncertain legacy actions before switching versions. Never retry an unresolved action using a fresh plan or run two write-capable installations concurrently.
- The hosted process has a fixed session-count bound. Memory still varies with course size. Production operations require an external grant broker, ingress, retention rules and per-institution capacity testing. See [verified measurements](measurements.md).
