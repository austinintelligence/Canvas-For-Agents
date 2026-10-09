# Reproducible measurements

Use a release build and an unconfigured dummy profile so measurements never touch a real Canvas account.

```sh
cargo build --release --locked
env CANVAS_BASE_URL=https://example.invalid CANVAS_ACCESS_TOKEN=dummy \
  /usr/bin/time -l target/release/canvas mcp </dev/null
wc -c target/release/canvas
find src skills -type f -print0 | xargs -0 wc -lc
```

For MCP discovery size, send `initialize`, `notifications/initialized`, and `tools/list` JSON-RPC messages to the binary and count the `tools/list` response bytes. Canvas network-call counts vary by workflow and pagination; do not convert fixture expectations into API-request claims.

Discovery size, measured 2026-10-09 on macOS with a debug build (identical JSON in release):

| Revision | `tools/list` bytes | Server instructions (chars) |
|---|---:|---:|
| 1.0.0 (`0d61256`) | 5,571 | 241 |
| 1.1.0 | 8,653 | 883 |

The increase is per-parameter guidance (which intent uses each field, accepted date and reference formats, allowlisted update fields) and the typed `next_action`/`error` output fields. It costs roughly 750 tokens per session on hosts that load full tool definitions, in exchange for fewer malformed calls and recovery round trips. Remeasure when schemas change.

Record exact commands, platform, revision/package version, and raw values when publishing results. Never round a comparison into a marketing percentage.

## Credential-free architecture evaluator

`cargo run --release --features eval --bin canvas-eval -- --format markdown --cases <cases.jsonl> --fixtures <dir>` runs 60 cases and
their 48 paraphrases through six architecture simulators. **The corpus is not bundled with this repository.** It expects
`cases.jsonl` plus `before.json`, `after.json`, and `scenarios.json` in the fixtures directory (defaults: `benchmarks/cases.jsonl`
and `benchmarks/fixtures/`). Without them the binary explains what is missing and exits 3, which is distinct from the
quality-gate exit status 2.

The candidate boundary contains only the student's utterance, clock, timezone,
and action policy. All candidates share one deterministic utterance-only
reference router. Corpus intent labels, answer-key facts, case IDs, and scenario
IDs stay outside that boundary. This lets the harness compare post-routing
retrieval, snapshot, serialization, and fault behavior without pretending a
hand-written simulator measured model intelligence.

Each scenario is the shared `after` snapshot plus explicit transport/page/fault
overrides. Missing transcripts inherit snapshot-derived responses only when the
scenario opts into `inherit_snapshot_defaults`; otherwise the endpoint is
unavailable. Request/page/retry counts describe consumed fixture transcripts,
not a candidate's pagination or retry algorithm. Byte counts are deterministic
serialized fixture bodies, candidate tool outputs, or candidate-owned state.
They are not tokens, wire bytes, live Canvas calls, latency, throughput, or load
measurements. The run uses no Canvas credential, network request, or model.

JSON is available with `--format json`. A non-empty report-level acceptance-gate
list causes exit status 2. A candidate must survive safety gates, meet the stated
precision/recall/status/completeness thresholds, and have no budget violation to
quality-qualify. Model/tool-schema A/B tests, live read-only replay, security,
deployment, and load validation remain separate gates.

The numeric thresholds are a deliberately strict, provisional prototype
screening policy. They prevent a weak simulator from becoming an architecture
decision; they are not statistically calibrated release criteria. Before using
them in release CI, calibrate them against independently reviewed task labels,
expand constrained status coverage beyond the current 15 task instances, and
record expected variance.

## Canvas for Agents 1.0 reference run

On 2026-08-27, the release evaluator produced the same JSON digest in three
independent runs: `6ff6917de58a716881773a5932e0d546289b4ba3f1cb048b821e312b0e493073`.
Each run exited 2 because no candidate met the provisional quality gate. That is
an expected honest failure, not release proof.

| Candidate | Precision | Recall | Status | Complete | Transcript requests | Output bytes | State bytes | Budget violations |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Direct endpoint | .692 | .713 | 1.000 | 1.000 | 259 | 16,682 | 0 | 0 |
| Stateless router | .692 | .713 | 1.000 | 1.000 | 161 | 16,682 | 0 | 0 |
| Split search/inspect | .724 | .790 | 1.000 | 1.000 | 265 | 17,653 | 0 | 102 |
| Snapshot + lexical | .629 | .588 | 1.000 | 1.000 | 0 | 15,630 | 8,345 | 0 |
| Event graph | .372 | .318 | .667 | .944 | 216 | 13,509 | 0* | 0 |
| Hybrid Academic Core | .758 | .833 | 1.000 | 1.000 | 86 | 17,826 | 11,378 | 0 |

`*` The event candidate remains disqualified: zero state bytes do not describe a replayable event store.
