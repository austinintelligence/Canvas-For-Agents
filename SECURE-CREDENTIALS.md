# Secure credential setup

There is deliberately no credential backup in this project or its release bundles. `canvas maintain` and the packaging scripts fail if a token-shaped value appears in package text. A Canvas token is a live bearer credential; putting one in an archive creates a second copy that can leak through backups, sync, email, or file history.

Use one of these supported paths instead:

- Local macOS, Linux, or Windows: run `canvas auth setup` and enter the Canvas URL and token in the loopback-only page. The token is stored in the OS credential vault. Windows uses Credential Manager; macOS uses Keychain.
- Local non-interactive setup: provide `CANVAS_BASE_URL` and `CANVAS_ACCESS_TOKEN` only in the private process environment. Do not save that environment or paste it into chat.
- Hosted (remote MCP clients such as ChatGPT or Claude custom connectors): enter the Canvas URL and masked token on the private Connect page. The hosted service validates it and stores encrypted tenant-scoped credentials.

To move a setup to another computer, create a fresh token there and revoke the old one in Canvas. Do not copy a token archive between machines. If a token may have been exposed, revoke it immediately and create a replacement.
