# Canvas changes

Every change is two steps. `prepare` checks Canvas and saves a plan; `commit` applies exactly that plan.

| Goal | Prepare |
|---|---|
| Submit text | `canvas prepare submit a123 --text-file draft.md` (`-` reads stdin) |
| Submit a file | `canvas prepare submit a123 --file ./report.pdf` |
| Submit a link | `canvas prepare submit a123 --url https://…` |
| Comment on your submission | `canvas prepare comment a123 --text "…"` |
| Reply to a discussion | `canvas prepare reply d7 --text-file reply.md` (a graded discussion's `a123` works too) |
| Message teachers | `canvas prepare message --to teachers:BIO --subject "…" --text-file msg.md` |
| Mark done in the planner | `canvas prepare done a123`, or `undone` to reverse |
| Personal planner note | `canvas prepare note --date 2026-10-14 --title "Study for quiz"` |

## Rules

- **Show the whole preview.** Show the user the target, effect, attempt number, file name and size, and the text. Get a clear yes for that preview. A yes for an earlier or different preview does not count.
- **Run the commit line unchanged.** Run the printed `canvas commit p_… '<summary>'` once. The summary must match, so a host's approval prompt shows what is being approved.
- **Plans are single use.** They expire after 15 minutes and are tied to this user and profile. If the file, deadline, lock, or attempt count changes, the plan is invalid (exit 8). Prepare again and show the new preview.
- **Writes are off by default.** The user turns them on in their own terminal with `canvas config writes on`. Never try to turn them on yourself.
- **Uncertain means stop.** Exit 9 (`state_uncertain`) means the change may have reached Canvas. Do not retry. Run `canvas show <ref>`, then tell the user what you see.
- **Refused means nothing changed.** A refusal (exit 2, 4, or 7) means Canvas changed nothing, and the message says why.
- **Some things are never done.** This tool never deletes anything, never takes quizzes or tests, and never submits on its own initiative.
- **History.** `canvas history` lists every change this tool made, with its outcome.
