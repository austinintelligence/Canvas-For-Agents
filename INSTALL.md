# Install Canvas for Agents

This bundle contains the Codex plugin, the `school` and `canvas-setup` skills, the shared Rust MCP server, and the hosted deployment files. It intentionally does not contain build output, `.git`, cached dependencies, or credentials.

## 1. Install the local command

Rust 1.88 or newer is required. From the unzipped bundle:

### macOS or Linux

```sh
cargo install --path . --locked --force
canvas auth setup
```

### Windows PowerShell

Use the MSVC Rust toolchain. If Rust is already installed:

```powershell
rustup default stable-x86_64-pc-windows-msvc
cargo install --path . --locked --force
canvas.exe auth setup
```

If the build cannot find a linker, install Visual Studio Build Tools with the Desktop development with C++ workload, then rerun the `cargo install` command. Rust installs `canvas.exe` in `%USERPROFILE%\.cargo\bin`; restart PowerShell if that directory was just added to `PATH`.

The setup page is loopback-only and opens with the native browser launcher on macOS, Linux, and Windows. Enter the Canvas URL and token there, never in chat or a file.

## 2. Install the Codex plugin

For the local Personal marketplace already configured on this computer:

```text
codex plugin add canvas-lms@personal
```

If you are using another marketplace, add its marketplace first, then install the `canvas-lms` plugin from that marketplace. Restart Codex or open a new task after installation so the skills are reloaded.

## 3. Verify

```text
canvas auth status
```

Then ask Codex for a small read-only check, such as “what is due today?” A saved profile proves only local credential setup; the live Canvas result is the separate connectivity check.

## Hosted MCP (Claude, ChatGPT, Cursor, VS Code)

The hosted path is separate from the local command. On a trusted machine, use `scripts/deploy-vercel.sh` (or the same steps from WSL/Git Bash on Windows), keep the deployment private, and add its `/mcp` URL to your MCP client as a remote server with OAuth. Canvas credentials are entered only on the masked Connect page and are stored encrypted per user.

## Windows support

The application uses Windows Credential Manager through `keyring`, `%LOCALAPPDATA%` application data through `directories`, UTF-16-safe atomic file replacement, and `explorer.exe` for browser setup. The CI matrix compiles, tests, and lints Windows alongside macOS and Linux. `scripts/package.ps1` creates the same condensed bundle without requiring a Unix shell.

## Never archive credentials

Do not put `CANVAS_ACCESS_TOKEN`, Canvas cookies, passwords, recovery codes, or hosted encryption keys in a zip. Use `canvas auth setup`, the OS credential vault, or the hosted Connect form. See [SECURE-CREDENTIALS.md](SECURE-CREDENTIALS.md).
