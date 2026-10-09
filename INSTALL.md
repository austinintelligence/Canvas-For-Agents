# Install Canvas for Agents

There are two ways to run it:

- **Local (recommended).** The `canvas` command runs on the student's own computer and the agent starts it as a stdio MCP server. Works with any MCP host that can launch a local command.
- **Hosted.** A Streamable HTTP server on Vercel for remote clients that cannot launch local commands. Each student signs in with OAuth and enters their own Canvas token on a private Connect page.

Before either, confirm your school allows personal access tokens and this kind of integration (see the policy note in the [README](SECURITY.md#known-limits)).

## 1. Install the `canvas` command

Requires Rust 1.88 or newer ([rustup.rs](https://rustup.rs)). From a local checkout:

```bash
CANVAS_SIGN_IDENTITY="Apple Development: Your Name (TEAMID)" scripts/install-local.sh
```

On macOS the script signs the binary with a stable identity. Keychain approval is tied to that identity, so after you choose **Always Allow** once, rebuilds and reinstalls don't ask for your password again. Find your identity with `security find-identity -v -p codesigning`. Without `CANVAS_SIGN_IDENTITY` the script signs ad hoc and macOS will ask again after each install.

Without a checkout: `cargo install --git https://github.com/austinintelligence/Canvas-For-Agents --locked` (no stable signature, so expect keychain prompts after each install on macOS).

**Windows:** use the MSVC toolchain (`rustup default stable-x86_64-pc-windows-msvc`). If the build can't find a linker, install Visual Studio Build Tools with the "Desktop development with C++" workload. The command installs as `%USERPROFILE%\.cargo\bin\canvas.exe`; restart your terminal if that folder was just added to `PATH`.

## 2. Connect your Canvas account

1. In Canvas, open **Account → Settings → Approved Integrations → New Access Token**. Labels vary by school. If the option is missing, your school doesn't allow personal tokens and this integration can't be used.
2. Run:

   ```bash
   canvas auth setup
   ```

   A loopback-only page opens in your browser. Enter your school's Canvas address (for example `https://school.instructure.com`; a pasted course link also works) and the token. The token is stored in the OS credential vault.
3. Check it:

   ```bash
   canvas auth status
   ```

Never paste a token into chat, a file, or a URL. For headless use, `CANVAS_BASE_URL` and `CANVAS_ACCESS_TOKEN` in the MCP server's private environment also work. See [SECURE-CREDENTIALS.md](SECURE-CREDENTIALS.md).

## 3. Add it to your agent

Every host needs the same two values: command `canvas`, argument `mcp`.

> **GUI apps and `PATH`:** desktop apps often don't inherit your shell's `PATH`. If the server fails to start, replace `canvas` with the absolute path from `which canvas` (macOS/Linux) or `where canvas` (Windows).

### Claude Code

As a plugin, which adds the `school` and `canvas-setup` skills and the MCP server:

```text
/plugin marketplace add austinintelligence/Canvas-For-Agents
/plugin install canvas-lms@canvas-for-agents
```

Or the MCP server only:

```bash
claude mcp add --transport stdio canvas -- canvas mcp
```

### Claude Desktop

Edit `claude_desktop_config.json` (macOS: `~/Library/Application Support/Claude/`, Windows: `%APPDATA%\Claude\`), then fully quit and reopen the app:

```json
{
  "mcpServers": {
    "canvas": { "command": "canvas", "args": ["mcp"] }
  }
}
```

### Cursor

`~/.cursor/mcp.json` (all projects) or `.cursor/mcp.json` (one project):

```json
{
  "mcpServers": {
    "canvas": { "command": "canvas", "args": ["mcp"] }
  }
}
```

### VS Code (GitHub Copilot agent mode)

`.vscode/mcp.json`:

```json
{
  "servers": {
    "canvas": { "type": "stdio", "command": "canvas", "args": ["mcp"] }
  }
}
```

### OpenAI Codex

Install the bundled plugin from a marketplace that includes this repository (`codex plugin add canvas-lms@<marketplace>`), or add the server to `~/.codex/config.toml`:

```toml
[mcp_servers.canvas]
command = "canvas"
args = ["mcp"]
```

### Other MCP hosts

Configure a stdio server with command `canvas` and argument `mcp`. For hosts that support skills, copy `skills/school` and `skills/canvas-setup`. Otherwise the server's built-in instructions and tool descriptions are enough to use it.

## 4. Verify

Ask your agent for a small read-only check such as "What's due today?". It should call `school(intent="profile")` and then a status read. A saved profile proves only that credentials are stored; the live Canvas answer is the real connectivity check. If the agent reports `auth_required`, run `canvas auth setup` again. The running server picks up the new credentials without a restart.

Optional: remember class periods or nicknames so you can say "2nd period" or "bio":

```bash
canvas remember "AP Biology" --period "2nd period" --alias bio
```

## Hosted (remote MCP)

Use this only for clients that can't run a local command. Deploy from a trusted computer with Node.js and OpenSSL:

```bash
./scripts/deploy-vercel.sh
```

The script links a Vercel project, creates the credential-encryption key (once, as a sensitive variable), provisions Upstash Redis for encrypted per-user state, deploys, and verifies OAuth discovery and the MCP authentication challenge. Optional environment variables:

| Variable | Purpose |
|---|---|
| `PUBLIC_BASE_URL` | Public origin if you use a custom domain (default `https://<project>.vercel.app`) |
| `CANVAS_DEFAULT_BASE_URL` | Pre-fills the Canvas address on the Connect page; set it (even empty) to skip the prompt |
| `UPSTASH_INTEGRATION_NAME` | Name for the Upstash store (default `canvas-for-agents-state`) |

Add the printed `/mcp` URL to your client as a custom MCP connector with OAuth authentication. Claude (web, Desktop, Code) and ChatGPT identify themselves with a published Client ID Metadata Document; Cursor, VS Code, MCP Inspector, and other SDK clients register automatically at `/oauth/register` with loopback or app-scheme redirects. The client opens the Connect page, which shows which app is asking and where it will return; each student enters their own Canvas address and token there. Re-check a deployment at any time with `./scripts/check-hosted.sh https://your-deployment`.

A hosted server cannot read files on the student's device or open their browser, so file submissions and course nicknames are local-only. Keep deployments private to the people they are meant for.

## Packaging

`scripts/package.sh` (macOS/Linux) or `scripts/package.ps1` (Windows) builds a source bundle in `dist/`, runs the tests and `canvas maintain` against the staged copy, and writes SHA-256 checksums. Bundles never contain build output, `.git`, or credentials.

## Uninstall

```bash
canvas auth logout
cargo uninstall canvas-lms-agent
```

Then remove the server from your agent's configuration and revoke the token in Canvas.
