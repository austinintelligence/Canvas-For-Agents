---
name: canvas-setup
description: "Set up or repair Canvas for Agents through a short conversational routine. Use after first install, when a school tool result has error.code auth_required or setup_required, or when the user asks to connect, reconnect, verify, or change their Canvas school. Do not use for ordinary schoolwork after the connection is ready."
---

# Set Up Canvas

Guide the user through setup without ever asking them to paste a Canvas token, password, cookie, session link, or recovery code into chat. The only Canvas credential is the student's Canvas base URL plus their own personal access token, where their school permits one. Never substitute Canvas OAuth, password scraping, or browser-cookie import. Hosted MCP OAuth protects the app session only.

## Detect before onboarding

Keep setup conversational; do not dump the whole procedure at once.

1. Work out which kind of host you are:
   - **Local agent with a shell** (Claude Code, Codex CLI, Cursor, VS Code, Claude Desktop with a local MCP server, and similar): the `canvas` command runs on the student's own machine and keeps the token in an owner-only file there.
   - **Remote MCP client** (ChatGPT, Claude.ai custom connectors, and other web-hosted agents): the engine is reachable only through a deployed `/mcp` URL. A `canvas` binary inside a cloud sandbox is not the student's machine and is not proof of connection.
2. Check existing state before asking questions:
   - Local: run `canvas auth status`.
   - Any host with the MCP tools: call `school(intent="profile")`.
3. If the profile is ready, name the connected non-secret Canvas origin and user, do one small read-only check, and stop onboarding. Do not reconnect or rotate credentials just because this is a new conversation.
4. If authentication is missing, invalid, or for the wrong school, explain the exact state in one sentence and continue below.

## Connect securely

Ask only the next needed question. Help the user find their normal Canvas address, such as `https://school.instructure.com`. The address is not the token.

Explain how to create a personal access token in their own Canvas account: Account → Settings → Approved Integrations → **New Access Token**. Labels vary by institution. If the option is absent or blocked, say the school's policy prevents this integration and stop. Do not request a password or invent another auth method.

### Local agent

- Prefer running `canvas auth setup`. It opens a loopback-only page where the user enters the address and token outside chat, and saves the token to an owner-only file in the user's config folder. No keychain or password prompt is involved. Users who prefer a password manager can set `CANVAS_TOKEN_COMMAND` instead.
- If `canvas` is not installed, point to the install step in the project README (`cargo install --git https://github.com/austinintelligence/Canvas-For-Agents --locked`).
- If you cannot run local commands, ask the user to run `canvas auth setup` themselves on the machine running the MCP server.
- Never read, transcribe, screenshot, log, or type the token for the user. Wait for them to say the secure page saved it.

### Remote MCP client

- Check whether the `school` tool is already connected. If it is absent, explain that the client needs the URL of a deployed server; installing skills or source code alone does not connect anything.
- Whoever operates the deployment runs `./scripts/deploy-vercel.sh` on a trusted computer. Deployment never asks for a Canvas token; each student enters their own on the Connect page.
- In the client's custom-connector or custom-MCP settings, add the deployment's `/mcp` URL with OAuth authentication. The client discovers the authorization server and opens the Canvas for Agents Connect page.
- The Connect page, not chat, collects the Canvas URL and masked token. The server validates them against Canvas and stores them encrypted for that user. The client only ever holds app-session tokens.
- After the client lists exactly `school`, `school_prepare`, and `school_commit`, run `profile` and a small read-only status call. Do not claim setup from deployment or tool discovery alone.

## Verify and personalize

After the secure save:

1. Recheck `canvas auth status` when available, then call `school(intent="profile")`.
2. Confirm the returned Canvas origin, user, timezone, and active course count. Do not echo internal IDs unless needed to resolve ambiguity.
3. Run one small read-only call such as `school(intent="status", mode="today", limit=5)`. A timeout or `partial` status is not successful setup; distinguish credential success from Canvas or network availability.
4. Optionally ask whether the user wants class periods or course nicknames remembered (for example "2nd period" → Biology). Save only mappings they confirm, via `canvas remember <course> --alias <name>` or `--period <period>` on a local install. Remote deployments have no device memory. Skip this without blocking setup.
5. Finish with two or three example requests, then hand normal work back to the `school` skill.

If verification says unauthorized, check the Canvas origin, an expired or revoked token, and the institution's API policy, in that order. Do not loop retries or rotate a credential unless the user completes the secure step again.
