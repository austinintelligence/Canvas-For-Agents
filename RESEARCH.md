# Current research record

Checked 2026-08-27. “Verified” means current first-party documentation or source; community items are implementation signals, not product authority.

| Source | Finding | Confidence | Implementation consequence |
|---|---|---:|---|
| [Canvas OAuth/API token docs](https://canvas.instructure.com/doc/api/file.oauth.html) | Users can create manual access tokens only where the account permits it; tokens are password-equivalent. Canvas recommends OAuth for multi-user Canvas clients. | Verified | Canvas for Agents still uses the student's own base URL + token where permitted; the hosted service isolates and encrypts each user's credential rather than sharing one token. |
| [Canvas API policy](https://www.instructure.com/policies/canvas-api-policy) | Current policy restricts unapproved MCP/API integrations and third-party use. | Verified | Installation requires institution/policy permission; code support is not authorization to deploy. |
| [Canvas session-token endpoint](https://canvas.instructure.com/doc/api/file.oauth_endpoints.html#method.login.session_token) and [Canvas source](https://github.com/instructure/canvas-lms/blob/master/app/controllers/login_controller.rb) | `GET /login/session_token` exchanges an API token for a time-limited browser URL and accepts a same-origin `return_to`. Current source signs a 30-second session token. | Verified | The URL stays inside the core/browser edge, is origin-validated and bounded, then immediately consumed and discarded. |
| [OpenAI remote MCP deployment](https://developers.openai.com/apps-sdk/deploy/connect-chatgpt) | ChatGPT connects to a stable public HTTPS Streamable HTTP or SSE MCP endpoint; a source ZIP is not a running connection. | Verified | Vercel exposes only JSON-RPC framing and reuses the exact `school` handler/schema. |
| [OpenAI MCP authentication](https://developers.openai.com/plugins/build/auth) | User-specific apps use OAuth 2.1 discovery, CIMD, PKCE, resource binding, bearer verification, and per-tool security schemes. ChatGPT does not define arbitrary plugin-setting fields for Canvas credentials. | Verified | Canvas for Agents implements a compact OAuth wrapper whose authorization page supplies the Canvas URL/token fields. This is MCP session auth, not Canvas OAuth; Canvas authentication remains the student token. |
| [Vercel Rust runtime](https://vercel.com/docs/functions/runtimes/rust) | Vercel's Rust runtime is available in beta on all plans and deploys `api/*.rs` functions. | Verified | `api/mcp.rs` is the thin hosted entry point; no TypeScript proxy or second engine exists. |
| [Vercel environment variables](https://vercel.com/docs/environment-variables) | Production secrets can be marked sensitive/non-readable and are encrypted at rest. | Verified | The credential-encryption key is added through a sensitive field and never written into deployment files; per-user Canvas tokens are entered only on the authorization page. |
| [Vercel Marketplace storage](https://vercel.com/docs/marketplace-storage) and [Upstash integration](https://upstash.com/docs/redis/howto/vercelintegration) | Marketplace storage works on all Vercel plans and injects REST credentials into the connected project. | Verified | Upstash stores sealed credentials/sessions plus the same plan records and atomic claims that local files store; hosted auth and writes fail closed without it. |
| [ChatGPT developer-mode custom apps](https://help.openai.com/en/articles/12584461-developer-mode-and-mcp-apps-in-chatgpt) | Full MCP is currently Business/Enterprise/Edu web; custom MCP apps are not currently mobile; admins control publishing and approved schemas are frozen until refresh. | Verified | Package claims architectural mobile readiness only. Work setup scans one stable `school` tool and requires admin/tunnel access. |
| [Apps in ChatGPT](https://help.openai.com/en/articles/11487775-apps-in-chatgpt) | Custom apps use MCP; Apps SDK is the recommended package path when a UI is useful. | Verified | No second dashboard/widget is included because chat plus one semantic tool covers the product. |
| [vishalsachdev/canvas-mcp](https://github.com/vishalsachdev/canvas-mcp) | Broad Canvas coverage uses dozens of tools/skills and optional code execution to manage catalog/token cost. | Community/source observation | Reuse coverage lessons, pagination, pooling, and student self-endpoints; reject the large public catalog and generic remote interpreter. |
| [MCP tools specification](https://modelcontextprotocol.io/specification/2025-06-18/server/tools) | Tool annotations and structured output schemas are attached per tool. | Verified | Split read, preview, and commit into three tools so host-visible risk metadata is truthful. |
| [Azure event-sourcing pattern](https://learn.microsoft.com/en-us/azure/architecture/patterns/event-sourcing) | Event sourcing adds replay, ordering, consistency, storage, and snapshot complexity. | Verified architectural reference | Use snapshot + fingerprint + semantic diff first; do not pay for a full event log until measured workflows require it. |
| [bruchris/canvas-lms-mcp](https://github.com/bruchris/canvas-lms-mcp) | Another implementation exposes 100+ operations and correctly treats student submission as consequential/two-step work. | Community/source observation | Keep semantic read discovery compact while separating typed prepare and token-only commit. |

## Historical workflow evidence

Observed school workflows repeatedly needed four distinctions the API wrapper framing missed:

- “Anything new” requires activity/to-do evidence, not only due dates.
- Period language such as “4th hour” comes from durable Calendar/course mapping, not literal Canvas search.
- Assignment work needs one task packet, then native research/document/browser tools.
- A created file, visible Google Doc, upload response, or submitting screen is not verified completion.

These observations drove the semantic read router, separate mutation tools, non-secret student context, task-oriented output, and explicit final-state checks.

## Known platform constraints

- MCP tool annotations are tool-level. `school` is read-only, `school_prepare` is non-destructive, and `school_commit` alone is destructive. Strict schemas prevent mutation-shaped fields from entering reads or commits from altering a preview.
- The hybrid Academic Core is a provisional engineering choice, not a benchmark-proven winner. The credential-free evaluator currently disqualifies every candidate under its strict quality gates; it measures deterministic fixture replay, not live Canvas, model selection, latency, load, or user outcomes.
- Snapshot + semantic diff is the durable default. Stateless live reads remain the privacy/no-store fallback. Full event sourcing and vector retrieval remain rejected until a measured workload proves they pay rent.
- Vercel/Upstash account approval, ChatGPT workspace permissions, and a registered app ID are external deployment state; they cannot be manufactured in a source archive.
- Native Windows/Linux builds are configured from the same source, but this Mac lacks those target toolchains, so cross-platform compilation must run in CI or on those hosts before claiming native proof.
