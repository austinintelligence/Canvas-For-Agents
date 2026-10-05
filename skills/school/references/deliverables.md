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
5. Render all pages/slides when layout matters; reread the exact live Google file.
6. Return `DRAFT READY`, `NEEDS INPUT`, or `BLOCKED`, plus the artifact and short verification evidence. A draft is never submission evidence.

## Model routing

Use GPT-5.6 Luna high as coordinator. Simple text needs no subagent. Mechanical extraction/population may use one Luna low/medium worker; hard ambiguity or format preservation may use one Luna high worker. Use one independent Luna QA worker only when multiple prompts, sources, controls, or layout create real defect risk. Max is exceptional; Sol and Terra are out of scope.

Workers receive only assignment constraints, extracted prompts, necessary sources, output path, voice rule, and validation contract. Never send tokens, browser state, raw Canvas dumps, unrelated profile data, or the whole conversation.

Scheduled preparation may identify upcoming work and blockers, but must not draft graded work, launch assessments, edit external documents, or submit without an interactive request.

Measure calls, output bytes, turns, tokens, prompt coverage, and artifact defects before claiming efficiency gains. Extra tools, stores, routers, agents, dependencies, and speculative formats require evidence.
