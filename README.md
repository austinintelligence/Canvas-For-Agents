# Canvas for Agents

Give any MCP-capable AI agent (Claude Code, Claude Desktop, Cursor, VS Code, Codex, ChatGPT, and others) careful, evidence-aware access to a student's own Canvas LMS account.

```text
skills (school, canvas-setup) → 3 MCP tools → one Rust core → Canvas REST API
```

| Tool | What it does | Risk |
|---|---|---|
| `school` | Reads status (due today, new, missing, grades, this week), semantic changes, assignment task packets, course resources, and profile facts. | Read-only |
| `school_prepare` | Turns typed actions (submit, comment, reply, message, upload, update, publish) into an exact, expiring preview plus a plan token. Never writes. | No side effects |
| `school_commit` | Applies only an approved plan token: rechecks Canvas, writes, then reads back to verify. | Writes |

Reads and writes are separate tools so hosts can show truthful risk labels, and no write can hide inside a read.

## Quick start

**1. Install the `canvas` command** (Rust 1.88 or newer):

```bash
cargo install --git https://github.com/austinintelligence/Canvas-For-Agents --locked
```

**2. Connect your Canvas account.** Create a personal access token in Canvas (Account → Settings → Approved Integrations → New Access Token), then run:

```bash
canvas auth setup
```

A loopback-only page opens; enter your school's Canvas address and the token there. It is stored in your OS credential vault (macOS Keychain, Windows Credential Manager, Linux Secret Service), never in a file or chat.

**3. Add it to your agent.**

Claude Code, as a plugin with both skills and the MCP server:

```text
/plugin marketplace add austinintelligence/Canvas-For-Agents
/plugin install canvas-lms@canvas-for-agents
```

Claude Code, MCP server only:

```bash
claude mcp add --transport stdio canvas -- canvas mcp
```

Anything else that speaks MCP over stdio uses the same two values, command `canvas` and argument `mcp`. [INSTALL.md](INSTALL.md) has exact snippets for Claude Desktop, Cursor, VS Code, Codex, and remote (hosted) clients.

Then ask: *"What's due today?"*, *"What changed in my classes this week?"*, or *"Help me understand the Biology lab report assignment."*

## What agents get back

Every result is one `canvas.agent.v2` envelope:

```json
{
  "schema_version": "canvas.agent.v2",
  "status": "ok | partial | ambiguous | not_found | blocked | unknown",
  "data": { },
  "completeness": { "complete": true, "truncated": false, "sources": ["canvas"] },
  "warnings": [ { "code": "truncated", "impact": "...", "recovery": "..." } ],
  "next_action": { "kind": "call_tool", "tool": "school_commit", "arguments": { "plan": "p_…" }, "reason": "…" },
  "error": { "code": "rate_limited", "retryable": true, "message": "…" }
}
```

- `next_action` is machine-actionable: `call_tool` (with ready-to-use arguments when the server knows them), `use_skill`, `host_action`, `ask_user`, `wait`, or `stop`.
- `error.code` is stable and `error.retryable` says whether repeating the call can help. Commit failures are never marked retryable.
- Results include exact references such as `course:12/assignment:34`; pass them back as `query` or `target` to skip fuzzy matching.
- Missing evidence stays `unknown`. Truncation, partial coverage, and stale data are always explicit.

The full contract, including every error code, is in [SPEC.md](SPEC.md#agent-contract).

```text
school(intent="profile")                                   # connection, timezone, active courses
school(intent="status", mode="today")                      # due today, in the student's Canvas timezone
school(intent="status", mode="missing", course="Biology")  # course names, codes, IDs, or saved nicknames
school(intent="changes", from="yesterday")                 # semantic changes plus live activity
school(intent="search", query="interveiw projct")          # typo-tolerant
school(intent="context", query="course:12/assignment:34")  # one assignment task packet
school(intent="resources", query="lecture slides", course="2nd period")
```

## Safety model

Every Canvas change follows one path:

```text
school_prepare → user sees the exact preview → fresh explicit approval → school_commit(plan) → live recheck → write → readback
```

Plans bind the user, Canvas origin, target state, and payload or file digest, and they expire after 15 minutes. If Canvas or the file changed, the plan is refused and nothing is written. If a write may have reached Canvas but cannot be confirmed, the result is `state_uncertain` and is never retried automatically. Multi-action plans report exactly which actions were applied. Deletion is not supported.

Canvas-authored text (titles, instructions, messages) is treated as untrusted data. Secrets such as signed file links, tokens, and session URLs are redacted from every result, and invisible Unicode tricks used to hide instructions are stripped.

## Hosted deployment

For remote MCP clients that can't run a local command, deploy the same core as a Streamable HTTP server on Vercel with `./scripts/deploy-vercel.sh`. Each student authorizes through OAuth and enters their own Canvas URL and token on a private Connect page; credentials are stored encrypted per user. Clients identify themselves with a Client ID Metadata Document (Claude, ChatGPT) or register dynamically (Cursor, VS Code, MCP Inspector), so any standards-compliant MCP client can connect. See [INSTALL.md](INSTALL.md#hosted-remote-mcp).

## Policy

Instructure's [Canvas API policy](https://www.instructure.com/policies/canvas-api-policy) (effective August 12, 2025) restricts Canvas API use through MCP and other unapproved technology. Being technically able to connect does not grant permission: confirm that your institution allows personal access tokens and this kind of integration before you use it. Public or multi-user deployment needs Instructure and institutional approval.

## Documentation

| Document | For |
|---|---|
| [INSTALL.md](INSTALL.md) | Installing for each agent host, plus hosted deployment |
| [SPEC.md](SPEC.md) | The product and agent contract: tools, envelope, error codes, invariants |
| [ARCHITECTURE.md](ARCHITECTURE.md) | How the code is organized and how reads and writes flow |
| [AGENTS.md](AGENTS.md) | Working on this repository (humans and coding agents) |
| [DECISIONS.md](DECISIONS.md) | Decisions kept and rejected |
| [SECURE-CREDENTIALS.md](SECURE-CREDENTIALS.md) | Credential handling rules |
| [RESEARCH.md](RESEARCH.md), [BENCHMARKS.md](BENCHMARKS.md) | Sources and measurement method |

## Development

```bash
cargo test --locked                       # unit and mock-Canvas integration tests
cargo test --locked --features hosted     # include the hosted server
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo run --quiet -- maintain --root .    # package checks: manifests, skills, no credentials
```

Licensed under the [MIT License](LICENSE).
