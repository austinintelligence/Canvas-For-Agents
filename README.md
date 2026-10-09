# Canvas for Agents

Canvas for Agents gives Codex, Claude, ChatGPT, Cursor, VS Code, and other MCP clients one compact, evidence-aware Canvas capability:

```text
school skills → 3 typed MCP tools → shared Rust core → Canvas REST
```

- `school` reads status, changes, assignment task packets, resources, profile data, and narrow same-origin API data.
- `school_prepare` resolves typed Canvas changes into an exact expiring preview. It cannot mutate Canvas.
- `school_commit` accepts only that plan token, rechecks live state, writes, and verifies Canvas afterward.

The split keeps read annotations truthful and prevents a mutation payload from hiding in a read call.

## Setup

For a complete local and Windows install path, see [INSTALL.md](INSTALL.md). This project never ships live credentials; [SECURE-CREDENTIALS.md](SECURE-CREDENTIALS.md) explains the supported vault and Connect flows.

Canvas uses the student's own personal access token where the institution permits one:

```text
CANVAS_BASE_URL + CANVAS_ACCESS_TOKEN
```

Local setup stores it in the OS credential vault:

```text
canvas auth login --url https://your-school.instructure.com
# or
canvas auth setup
```

Hosted MCP connections (Claude, ChatGPT, Cursor, VS Code, and other OAuth-capable clients) use the deployment's password-masked Connect form. The server validates the token against Canvas and stores encrypted, tenant-scoped credentials. Hosted MCP OAuth protects the app session; it does not replace Canvas authentication.

Never put a Canvas token in chat, source control, logs, URLs, or an archive. If the school disables personal tokens, this integration reports the limitation instead of scraping passwords or cookies.

## Agent calls

```text
school(intent="profile")
school(intent="status", mode="today", limit=20)
school(intent="status", mode="new", from="2026-08-20")
school(intent="changes", query="history rubric")
school(intent="context", query="Career Cluster", course="English")
school(intent="search", query="interveiw projct", course="2nd period")
school(intent="resources", query="lecture slides", course="Biology")
```

`context` returns one deterministic `canvas.assignment-task.v1` packet containing Canvas identity, instructions, rubric, dates, points, submission evidence, readiness, integrity boundary, module placement, stable resource references, accepted formats, missing inputs, and one host-facing route. It never downloads, opens a browser, drafts, or submits.

```text
school_prepare(actions=[
  {"op":"submit","target":"Biology Lab","file":"./lab.pdf"}
])
school_commit(plan="p_0123456789abcdefabcd")
```

Supported writes are `submit`, `comment`, `post`, `reply`, `message`, `upload`, `update`, and `publish`. Deletion is disabled. Hosted preparation rejects device-local file paths because a remote function cannot read the student's computer.

Every result uses `canvas.agent.v2` with typed status, normalized data, completeness, freshness/provenance, trust metadata, warnings, source references, next action, and artifacts. Canvas-authored content is always untrusted data.

## Truth and safety

The Academic Core normalizes Canvas into an unknown-safe IR, computes deterministic fingerprints and semantic diffs, performs bounded typo-tolerant search, and records source coverage. Missing evidence stays unknown. Partial or scoped refreshes cannot prove removal or replace a complete tenant-wide baseline.

Canvas writes always use:

```text
typed preview → fresh explicit approval → token-only commit → live recheck → write → readback
```

Plans bind the user, Canvas origin, target state, payload or file digest, and expiry. Changed identity, target, file, deadline, permission, attempt, or lock invalidates the plan. A write that may have reached Canvas is uncertain and is never retried automatically.

## Local and hosted edges

The CLI retains device operations that do not belong in hosted MCP:

```text
canvas agenda
canvas review --calendar
canvas context "Weekly reflection" --within "History"
canvas resources "lecture slides" --within "History" --to ./materials
canvas plan --op submit --target "Weekly reflection" --file ./reflection.pdf
canvas commit p_...
```

Local clients use `.mcp.json` over stdio. Remote clients use the Rust Vercel function at `/mcp` (Streamable HTTP, JSON responses); both hosts share the same dispatcher and schemas. Hosted student context is request-local, while encrypted credentials, OAuth grants, approval plans, and Academic snapshots use tenant-scoped storage.

For an authorized private deployment, run `./scripts/deploy-vercel.sh`, then add the printed `/mcp` URL as a custom connector or remote MCP server with OAuth in your client. Clients identify themselves with a Client ID Metadata Document (Claude, ChatGPT) or register dynamically at `/oauth/register` (Cursor, VS Code, MCP Inspector). The script preserves the encryption key, provisions Upstash when needed, deploys, and verifies the deployed URL. Production needs `PUBLIC_BASE_URL`, `CREDENTIAL_ENCRYPTION_KEY`, and either Vercel KV or Upstash Redis REST credentials; `CANVAS_DEFAULT_BASE_URL` is optional.

Instructure's API policy effective August 12, 2025 restricts Canvas API use through MCP and other unapproved technology. Technical support is not permission wearing a fake mustache: public or multi-user release remains blocked until Instructure and the institution approve it.

See [SPEC.md](SPEC.md), [ARCHITECTURE.md](ARCHITECTURE.md), [DECISIONS.md](DECISIONS.md), [RESEARCH.md](RESEARCH.md), [BENCHMARKS.md](BENCHMARKS.md), and the [school skill](skills/school/SKILL.md). Use `canvas remember <course> --alias <name>` or `--period <period>` to save a confirmed local course mapping.
