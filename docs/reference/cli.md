# CLI reference

`canvas` is the same engine the MCP server uses. Every command accepts `--format text` (default, for people) or `--format json` (a `canvas.agent.v2` envelope, for scripts and agents).

Run `canvas <command> --help` for the complete flag list.

## Connection

| Command | What it does |
| --- | --- |
| `canvas auth setup` | Opens a local page on this computer to enter the Canvas address and token. The token is saved to `~/.config/canvas-for-agents/credentials.json` (`0600`). |
| `canvas auth status` | Shows the active profile, the Canvas address, and whether the token is available. |
| `canvas auth list` | Lists saved profiles. |
| `canvas auth use <profile>` | Makes a saved profile the default. |
| `canvas auth logout [profile]` | Removes a profile and its stored token. Revoke the token in Canvas too. |
| `canvas auth login --url <address>` | Saves a token typed into this terminal. Prefer `setup`. |
| `canvas mcp` | Runs the MCP server over stdio. This is what agent hosts launch. |

## Reading

| Command | What it does |
| --- | --- |
| `canvas agenda [--date YYYY-MM-DD] [--within <course>] [--calendar] [--include-completed] [--limit N]` | What is due on one day. Defaults to today in your Canvas timezone. |
| `canvas review [--from DATE] [--to DATE] [--within <course>] [--calendar] [--limit N]` | Due, missing, overdue, feedback, and graded work for a range. Defaults to this week. |
| `canvas search <query> [--within <course>] [--kind K] [--state S] [--from DATE] [--to DATE] [--limit N]` | Typo-tolerant search across assignments, pages, files, modules, and activity. |
| `canvas read <target>... [--within <course>] [--view brief\|detail\|context\|full] [--select a,b] [--limit N]` | Reads one or more items by reference, link, or title. |
| `canvas context <target> [--within <course>] [--depth 0\|1]` | One assignment's task packet: instructions, rubric, dates, submission state, and the format it needs. |
| `canvas resources [query] [--within <course>] [--limit N]` | Finds course files, pages, and modules. |
| `canvas api <path> [--param k=v]... [--select a,b] [--limit N]` | Read-only GET of a Canvas `/api/` path. An escape hatch for uncommon reads. |

## Saving local copies

| Command | What it does |
| --- | --- |
| `canvas save <target>... [--to DIR] [--mode auto\|files\|snapshot] [--conflict rename\|skip\|replace]` | Saves items to a local folder. Nothing is saved outside the folder you name. |
| `canvas resources <query> --to DIR` | Finds and saves matching resources in one step. |

## Changing Canvas

Changes always take two steps. Nothing is written by `plan`.

| Command | What it does |
| --- | --- |
| `canvas plan --op <op> --target <ref> [--text T] [--file PATH] [--url U] [--recipient ID]... [--set k=v]... [--actions-file FILE]` | Resolves the target, checks readiness, and prints a preview and a plan token that expires in 15 minutes. |
| `canvas commit <plan-token>` | Applies an approved plan: rechecks Canvas, writes, and reads back to verify. |

Operations are `submit`, `comment`, `post`, `reply`, `message`, `upload`, `update`, and `publish`. Deletion is not supported.

## Remembering your courses

| Command | What it does |
| --- | --- |
| `canvas remember <course> --period "2nd period"` | Saves a class period for a course, so later requests can say "2nd period". |
| `canvas remember <course> --alias bio` | Saves a short nickname for a course. |

Saved mappings are stored locally and contain no credentials.

## Package checks

| Command | What it does |
| --- | --- |
| `canvas maintain [--root DIR]` | Checks plugin manifests, skills, the MCP entry, stray generated files, and Canvas tokens in package text. Exits 1 on failure. |

## Exit codes

- `0`: success. A `partial` answer still exits 0; read its `completeness` and `warnings`.
- `1`: a package check failed (`maintain`).
- `2`: the command failed. With `--format json`, the failure is printed as an error envelope with `error.code` and `error.retryable`.
