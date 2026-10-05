---
name: austin-school
description: "Use for local-first school operations across Canvas, Drive, Docs, Calendar, files, paper evidence, and assignment artifacts."
---

# Austin School

Use the installed `school` runtime for cheap local lookup before refreshing a
remote source. It returns compact task-facing JSON backed by SQLite/FTS5.

- `school now|today|tomorrow|week` — local work projection.
- `school find QUERY` — deterministic lookup.
- `school task TARGET [--mode brief|detail|work|full]` — bounded packet with provider/reality/workflow state, instructions, rubric, artifacts, provenance, conflicts, and next action.
- `school draft TARGET` — prepare a source-grounded local drafting packet; it does not submit.
- `school verify ARTIFACT` — hash-check a local artifact against its recorded lineage.
- `school repair` / `school recipes` — rebuild local search state or list artifact recipes.
- `school changes`, `missing`, `grades`, `resources`, `reality`, `artifact` — bounded views.
- `school sync` — missing-evidence tickets; fetch with the owning connector, then ingest.
- `school import` / `school migrate` — idempotent legacy migration import.
- `school link` / `school prepare` → exact preview → fresh approval → `school commit` for local claims/links.

Canvas owns Canvas dates, grades, feedback, resources, and submission state.
Drive/Docs own live file contents; the local filesystem owns bytes/hashes;
confirmed paper or teacher-collected work is a separate claim. Never overwrite
a Canvas observation with a draft or paper claim. Preserve provenance,
revisions, conflicts, and `unknown`/partial evidence.

For school drafts, retrieve the task packet, preserve the teacher template,
use Austin's plain school-formal voice, and verify content, source, voice,
render, and lineage before showing it. Read the Unslop contract when rewriting.

The existing Canvas adapter remains responsible for Canvas authentication,
provider retrieval, same-origin checks, remote prepare/commit, uncertainty, and
readback. Do not submit or edit a remote provider from the local runtime.
