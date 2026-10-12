# Changes
| Goal | Prepare |
|---|---|
| Submit text/file/link | `canvas prepare submit a123 --text-file draft.md` · `--file ./r.pdf` · `--url https://…` (`-` = stdin) |
| Comment on submission | `canvas prepare comment a123 --text "…"` |
| Reply to discussion | `canvas prepare reply d7 --text-file r.md` (graded `a123` too) |
| Message teachers | `canvas prepare message --to teachers:BIO --subject "…" --text-file m.md` |
| Planner done / not | `canvas prepare done a123` · `undone` |
| Planner note | `canvas prepare note --date 2026-10-14 --title "Study"` |

- Show the whole preview (target, effect, attempt, file+size, text); get a yes for exactly it.
- Run the printed `canvas commit p_… '<summary>'` once, unchanged; the summary must match, so the host's approval prompt shows the action.
- Plans: single use, 15 min, this user/profile. Changed file/deadline/lock/attempt = exit 8: prepare again.
- Writes are off until the user runs `canvas config writes on`; never enable them yourself.
- Exit 9 `state_uncertain`: maybe applied; don't retry; `canvas show <ref>`, tell the user. Exit 2/4/7: refused, nothing changed.
- Never deletes; never takes quizzes/tests; never submits unasked. `canvas history` lists every change.
