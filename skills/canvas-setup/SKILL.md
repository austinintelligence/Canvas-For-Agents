---
name: canvas-setup
description: "Set up or repair Canvas for Agents through a short conversational routine. Use after first install, when the Canvas school tool reports missing or invalid authentication, or when the user asks to connect, reconnect, verify, or change their Canvas school. Do not use for ordinary schoolwork after the connection is ready."
---

# Set Up Canvas

Guide the user through setup without asking them to paste a Canvas token, password, cookie, session link, or recovery code into chat. The only Canvas credential contract is the student's Canvas base URL plus their own personal access token, where their school permits one. Never substitute Canvas OAuth, password scraping, or browser-cookie import. Hosted MCP OAuth protects the app session only.

## Detect before onboarding

Keep setup conversational; do not dump the whole procedure at once.

1. Infer the environment when possible. Local Codex/desktop can use the installed `canvas` command. ChatGPT Work/web reaches the same engine only through the private Vercel `/mcp` endpoint. Never use a `canvas` binary found inside a ChatGPT cloud sandbox as proof of connection; it cannot access the student's device vault and is not the hosted app session.
2. Check existing state before asking questions:
   - On the student's actual local Codex/desktop host, run `canvas auth status`.
   - With MCP, call `school(intent="profile")`.
3. If the profile is ready, say which non-secret Canvas school/profile is connected, perform one small read-only check, and stop onboarding. Do not reconnect or rotate credentials merely because this is a new conversation.
4. If authentication is missing, invalid, or points at the wrong school, explain the exact state in one sentence and continue below.

## Connect securely

Ask only the next needed question. Help the user identify their normal Canvas base address, such as `https://school.instructure.com`; the address is not the token.

Explain how to create a personal access token in their own Canvas account: Account or profile settings → Approved Integrations → New Access Token. Labels can vary by institution. If that option is absent or blocked, report that the school's policy prevents this integration and stop; do not request a password or invent another auth method.

For a local installation:

- Prefer running `canvas auth setup` so the user enters the Canvas address and token in the loopback-only setup page outside chat.
- If the agent cannot launch local commands, ask the user to run `canvas auth setup` on the device hosting the plugin.
- Never read, transcribe, screenshot, log, or type the token for the user. Wait for them to say the secure page saved it.

For ChatGPT Work/web:

- Check whether the `school` tool is connected first. If it is absent, explain that the ZIP installs skills/source but ChatGPT still needs the deployed Server URL.
- Guide the user to run `./scripts/deploy-vercel.sh` from the package on a trusted computer. Deployment never asks for a Canvas token; each student enters it later in the private Connect page.
- In ChatGPT Work's New Plugin form use the deployment's plain `/mcp` Server URL and OAuth. ChatGPT discovers the authorization metadata and opens the Canvas for Agents Connect page.
- The Connect page, not chat, supplies two fields: Canvas URL and masked Canvas API token. The backend validates Canvas before saving the credential encrypted for that user. ChatGPT stores only the resulting app-session tokens.
- Upload `assets/canvas-icon.png`, name the app Canvas for Agents, keep it private to the intended workspace, and complete the custom-MCP risk acknowledgement only for the verified deployment.
- After a schema scan finds exactly `school`, `school_prepare`, and `school_commit`, run `profile` and a small read-only status call. Do not claim installation from the ZIP, deployment alone, or tool discovery alone.
- Never ask the user to paste the Canvas token into chat. The hosted setup page is the only token-entry surface for ChatGPT.

## Verify and personalize

After the secure save:

1. Recheck `canvas auth status` when available, then call `school(intent="profile")`.
2. Confirm the returned non-secret user, Canvas origin, timezone, and active-course count. Do not echo internal IDs unless needed to resolve ambiguity.
3. Run one small read-only call such as `school(intent="status", mode="today", limit=5)`. A timeout or partial result is not successful setup; distinguish credential success from Canvas/network availability.
4. Offer one optional question: whether the user wants class periods or familiar course nicknames remembered. Store only mappings they confirm through the local `canvas remember` workflow; remote Vercel MCP has no device-memory operation. Skip this without blocking setup.
5. Finish with two or three useful examples, then hand normal work back to the `school` skill.

If verification says unauthorized, check the Canvas origin, expired/revoked token, and institutional API policy in that order. Do not loop retries or rotate a credential without the user completing the secure step again.
