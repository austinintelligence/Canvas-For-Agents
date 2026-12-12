# Moving to Canvas for Agents 3

The [original proposal](https://github.com/austinintelligence/Canvas-For-Agents/blob/cd8e6c374a12208d492eb9ecdaf9018643f0cb90/docs/plan-v3.md) is archived in Git. This page tracks the behavior of the development build.

## Before switching

1. Finish or inspect any pending actions with the old installation. For an uncertain submission, check Canvas itself. Never replay an old action against a new account or version.
2. Stop old workers. Install the new CLI and run `canvas capabilities`. Confirm `canvas.agent.v1`. Keep old credentials, state and audit files private.
3. Check the intended profile in your terminal. The new cache is scoped to the origin, profile and credential. Expect the first read to contact Canvas.
4. Compare a course, a known deadline and an existing receipt before relying on a new integration. Keep writes disabled while validating.

| Previous workflow | Current choice |
| --- | --- |
| v1 MCP client | Replace the transport with a local process or embed the Rust library. There is no drop-in MCP endpoint. |
| v2 CLI scripts | Keep the text commands or their `canvas.v3` JSON. Test output and change consumption before switching. |
| Polling for every answer | Keep one private `session` per grant. Reuse exact queries or retain a patch base. |
| Inspecting a task | Use `open` with requested sections. Use `verify` for live evidence. |
| Hosted reads | Build the optional loopback adapter. Supply institution-approved OAuth, ingress and grant rotation separately. |

## Current limits

- Dashboard preview is partial. A workload refresh can still reconcile multiple courses. There is no generic server-side stream of assignment changes.
- Search defaults to assignment titles. Remote expansion adds metadata and Canvas traffic. It does not index every document body.
- The planner uses user estimates and a greedy ordering. It does not infer effort or resolve calendar conflicts.
- The gateway's budget and cache are process-local. There is no distributed coordination or hosted write path.

[Architecture](architecture.md) · [Agent contract](agent.md) · [Observed performance](measurements.md)
