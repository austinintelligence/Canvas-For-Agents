# Getting started

This takes about ten minutes. You will install the `canvas` command, connect your Canvas account, and ask your first question.

## Before you begin

- **Rust 1.88 or newer** ([rustup.rs](https://rustup.rs)).
- **Your Canvas address**, such as `https://your-school.instructure.com`. A link copied from a course page also works.
- **A personal access token.** In Canvas, open Account → Settings → Approved Integrations → **New Access Token**. If that option is missing, your school does not allow tokens, and this integration cannot be used.

## 1. Install

From a checkout of this repository:

```bash
scripts/install-local.sh            # Linux and macOS: installs canvas into ~/.local/bin
cargo install --path . --locked     # Windows, or any machine with cargo
```

Make sure the install folder is on your `PATH`. The script tells you if it is not.

## 2. Connect

```bash
canvas auth setup
```

A page opens on your own computer. Enter your Canvas address and token there, not in a terminal or chat. The token is saved to `~/.config/canvas-for-agents/credentials.json`, readable only by you. No keychain or password popup is involved. On a headless machine use `canvas auth setup --no-open` (open the printed link through an SSH tunnel) or `canvas auth login --url <address>`.

Check the connection:

```bash
canvas auth status
canvas agenda
```

`agenda` shows what is due today, in your Canvas timezone.

## 3. Try the commands

```bash
canvas agenda                              # due today
canvas review                              # due, missing, overdue, feedback, and graded work this week
canvas review --from 2026-10-01 --to 2026-10-07
canvas search "lab report"                 # typo-tolerant search
canvas context "Lab 4"                     # one assignment: instructions, rubric, dates, what it needs
```

Add `--format json` to any command for the full `canvas.agent.v2` result, including warnings, completeness, and `next_action`.

## 4. Connect an agent

Continue with the [agent quickstart](agents/quickstart.md) to let Claude Code, Codex, or Cursor use these tools.

## Changing Canvas

Commands never change Canvas by themselves. Changes go through a preview and an approval:

```bash
canvas plan --op comment --target "Week 3 discussion" --text "My reply"   # preview only; prints a plan token
canvas commit p_0123456789abcdef0123                                       # run only after you approve that preview
```

Nothing is written until the commit step, and the commit applies only the approved plan. See [Safety](../README.md#safety).
