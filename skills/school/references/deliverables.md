# Draft deliverables

Start after one exact `school(intent="context", query=...)` call. The task packet is routing guidance; it does not authorize browser actions or Canvas mutations.

## Routes

- `assessment_help`: explain or study; never complete a quiz, test, proctored, or locked assessment.
- `external_template`: open the exact authenticated assignment, verify account/course/title, and acquire the external instructions or template.
- `fill_pdf`, `fill_docx`, `slides`, `sheet`: preserve the original, populate a collision-safe draft, and render it.
- `canvas_text`, `url`, `handwritten`: prepare a compact reviewable response directly.
- `local_document`: create one draft in an accepted format and render when layout matters.
- `unknown`: resolve only the named missing input; do not guess the deliverable.

## One pass

```text
context once → acquire named resources → extract prompts once → draft once → QA → handoff
```

1. Map every prompt, rubric item, source rule, control, and format constraint.
2. Preserve originals and use a unique draft filename.
3. Reuse stable references and local digests; never pass expiring URLs to workers.
4. Check every answer, claim, citation, control, link, filename, and accepted format.
5. Render all pages/slides when layout matters; reread the exact live file after editing a cloud document.
6. Return `DRAFT READY`, `NEEDS INPUT`, or `BLOCKED`, plus the artifact and short verification evidence. A draft is never submission evidence.

## Voice

Write in the student's own voice. Infer it from writing the student has shared in this conversation or asks you to match; otherwise use plain, clear, grade-appropriate prose. Never imitate a teacher's or classmate's work.

## Delegation

Simple text needs no subagent. If your host supports subagents, delegate only mechanical extraction or template population, and add one independent QA pass only when multiple prompts, sources, controls, or layout create real defect risk. Use whatever models your host provides; this skill does not depend on a specific one.

Workers receive only assignment constraints, extracted prompts, necessary sources, output path, voice rule, and validation contract. Never send tokens, browser state, raw Canvas dumps, unrelated profile data, or the whole conversation.

Scheduled preparation may identify upcoming work and blockers, but must not draft graded work, launch assessments, edit external documents, or submit without an interactive request.

Measure calls, output bytes, turns, tokens, prompt coverage, and artifact defects before claiming efficiency gains. Extra tools, stores, routers, agents, dependencies, and speculative formats require evidence.
