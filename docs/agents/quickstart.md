# Agent quickstart

Canvas for Agents exposes three MCP tools and two skills. Any agent that speaks MCP over stdio can use it.

## Claude Code (plugin)

```text
/plugin marketplace add austinintelligence/Canvas-For-Agents
/plugin install canvas-lms@canvas-for-agents
```

The plugin adds the `school` and `canvas-setup` skills and starts the `canvas mcp` server. You still need the `canvas` command installed and connected (see [Getting started](../getting-started.md)).

## Other MCP clients

Run this server:

```console
canvas mcp
```

Configure it as a stdio server with command `canvas` and argument `mcp`. Exact snippets for Claude Desktop, Cursor, VS Code, and Codex are in [INSTALL.md](../../INSTALL.md#3-add-it-to-your-agent).

Desktop apps often do not see your shell's `PATH`. If the server fails to start, use the absolute path from `which canvas`.

## How an agent should use it

1. Call `school(intent="profile")` once when connection state is unknown. It returns the connected Canvas origin, your timezone, and your active courses with references. Use those course names and references to scope later calls.
2. Read with `school`: `status` for lists (`today`, `new`, `grades`, `missing`, `overdue`, `week`, `unfinished`), `context` for one assignment, `search`, `changes`, and `resources`.
3. Read `status` and `completeness` first. A `partial` answer names the sources that were incomplete. Do not present partial data as complete.
4. Follow `next_action` when it is present. `use_skill canvas-setup` means the connection needs attention. `wait` means retry later. `stop` means report the outcome and do not retry.
5. For any change, call `school_prepare`, show the preview to the student, and call `school_commit` with only the plan token, and only after explicit approval of that preview. Never retry a commit that returned `state_uncertain` or `partial_write`.

The full contract, including every error code and its retry rule, is in [the tool reference](../reference/tools.md).

## Ask your agent to set it up

```text
Set up Canvas for Agents from this repository. Build and install the canvas command, keeping my
existing settings. Do not ask me to paste my Canvas token in chat: run `canvas auth setup` and
wait until I confirm it saved. Then configure the MCP server (command `canvas`, argument `mcp`),
and verify with `school(intent="profile")` followed by one small read-only status call. Never
call school_prepare or school_commit unless I explicitly approve a specific preview.
```
