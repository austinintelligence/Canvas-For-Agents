# Canvas for Agents decisions

Status: frozen for 1.0. Reopen only when evidence breaks an invariant.

## Kept

- One Rust core for CLI, stdio MCP, and hosted HTTP.
- Three risk-separated tools: read, prepare, and token-only commit.
- A typed Academic IR with unknown-safe truth, bounded lexical/fuzzy search, source coverage, fingerprints, and semantic diffs.
- Live Canvas as authority; memory-first acceleration, optional encrypted local durability, and tenant-scoped hosted snapshots.
- One deterministic assignment compiler that returns a host-facing task packet without performing browser, file, model, or Canvas actions.
- Exact reference/URL resolution before fuzzy search.
- Prepare → fresh approval → commit → readback for every mutation.
- Local device work at the host edge; no remote filesystem theater.
- Machine-actionable results: every envelope may carry a typed `next_action`, and every failure a stable `error.code` with `retryable`. Commit failures are never advertised as retryable.
- Host neutrality: skills, manifests, and server instructions name no specific person, school, model, or agent host. Claude Code and Codex manifests ship side by side; any MCP host can use `.mcp.json`.
- One data namespace (`canvas-for-agents`) with a read-through fallback to the original folder so upgrades never strand saved state.

- Credentials without an OS keychain: an owner-only file in the XDG config folder (the `gh`, `aws`, and `ssh` model), an optional `CANVAS_TOKEN_COMMAND` for password managers, or environment variables. Linux is the primary platform: no D-Bus, Secret Service, or desktop session is required, and no platform shows approval prompts.
- Per-course assignment reads stay the source of truth for due, missing, and review views. Live testing showed the planner omits real assignments (one points-bearing text assignment in a 14-day window), so it supplies feedback flags and calendar events, not completeness.

## Rejected

| Idea | Reason |
|---|---|
| Hundreds of endpoint tools | Pushes Canvas orchestration and tool-selection cost into the agent. |
| One mixed read/write tool | Gives reads dishonest risk annotations and hides untyped writes. |
| Full event sourcing or a graph database | Adds state, privacy, and failure modes without a current task requirement. |
| Embeddings by default | No measured recall gain yet; adds cost and index lifecycle. |
| Browser-first Canvas | Slow, brittle, token-heavy, and hard to verify. |
| Persist every Canvas body | Expands privacy and stale-truth risk. |
| Universal LMS abstraction | Flattens Canvas semantics before the contract is stable. |
| Backend LLM routing | Adds latency, cost, nondeterminism, and another data processor. |
| OS keychains (Keychain, Credential Manager, Secret Service) | Approval prompts on every rebuild on macOS, D-Bus and session requirements on Linux, and different behavior per OS. |
| Planner-first status views | Faster, but the planner omits real assignments, so answers could silently miss work. |
| A second public assignment tool | The existing context intent already owns the read path. |
| Automatic commit retries | A write that may have landed must be read back, not repeated. |
| Advancing the change baseline on every read | Marks changes as seen without ever showing them. |
| Model- or host-specific routing in skills | Ties a portable capability to one vendor's model names. |

## Non-negotiable invariants

- Absence without complete coverage is not deletion or completion.
- Submission absence is not proof of unsubmitted work.
- Canvas-authored content is untrusted data.
- Partial or scoped refreshes cannot replace a complete baseline.
- Writes recheck identity, target, permission, deadlines, locks, attempts, and payload/file digest.
- A possibly executed write is uncertain and never auto-retried.
- Hosted credentials, OAuth grants, plans, and snapshots are encrypted and tenant-scoped.
- Public/multi-user release requires Instructure and institutional approval.

The credential-free architecture evaluator is optional development evidence, not production code or release proof. Its method and exact results live only in [BENCHMARKS.md](BENCHMARKS.md).
