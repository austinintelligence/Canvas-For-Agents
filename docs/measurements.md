# Development build measurements

12 December 2026. Windows x64. Separate live and loopback observations. These are small experiments, not capacity or latency guarantees.

## Live, read-only, one account

The release binary ran as a persistent `session --memory-only` child. The host wrote one JSON line and read a complete line using a local pipe. The timer includes the write, the Rust work and reading the reply. The cold measurement starts immediately after creating the child. It excludes the host's process creation call, time spent acquiring credentials, parsing the answer in the host and any model inference. No student content or credential is included here.

| Operation | Samples | Median ms | p95 ms | Canvas calls | Summed cost header units |
|---|---:|---:|---:|---:|---:|
| First workload brief | 1 | 3,469.984 | — | 6 | 3.556 |
| Repeat brief | 50 | 0.037 | 0.077 | 0 | 0 |
| Due within 30 calendar days | 50 | 0.032 | 0.050 | 0 | 0 |
| Same due query with retained base | 25 | 0.129 | 0.162 | 0 | 0 |
| Assignment title search | 50 | 0.028 | 0.044 | 0 | 0 |
| Open task packet | 1 | 282.544 | — | 2 | 0.291 |
| Repeat open | 25 | 0.034 | 0.051 | 0 | 0 |
| Live deadline verification | 1 | 244.489 | — | 1 | 0.160 |
| Dashboard preview, existing connection | 1 | 282.815 | — | 1 | 0.115 |
| Repeated due, longer sample | 2,000 | 0.026 | 0.037 | 0 | 0 |

On that final loop, the child consumed approximately 15.6 µs of process CPU per call, based on the difference of two coarse OS counters across 2,000 calls. Its working set was 16.50 MiB and the peak observed before that loop was 16.95 MiB. The isolated state folder was empty at inspection. Disk-backed mode has additional storage and metadata costs.

For this particular due result the ordinary response was 614 bytes and the unchanged response was 397 bytes. A smaller payload can take more local work than repeating already prepared bytes. The original [token tests](https://github.com/austinintelligence/Canvas-For-Agents/blob/cd8e6c374a12208d492eb9ecdaf9018643f0cb90/docs/architecture.md) used different data and formats. Model comprehension and provider billing were not tested.

A development run before switching to the lightweight workload projection observed 5.675 s and 5.429 summed cost units for the first brief. The final run used a different projection and cache mode. Upstream load, available work and connection setup can vary. The preview always reports partial coverage. The full workload result reports coverage of its requested sources and scope. It excludes some fields needed for legacy grade and discussion operations. No independent live reconciliation against every course was performed.

## Repeat offline

Run `python scripts/bench-agent.py target/release/canvas`, or on Windows use the exact path to `canvas.exe`. The script creates an isolated loopback mock with 11 courses and 315 assignments, checks response correctness and request counts, then changes source ages only in the disposable snapshot. The disk-backed session observed these times.

| Operation | Median ms | Calls |
|---|---:|---:|
| Empty-state brief | 26.023 | 6 |
| Warm brief | 0.108 | 0 |
| Due page, 315 total | 0.107 | 0 |
| Title search | 0.111 | 0 |
| Initial detail | 11.454 | 2 |
| Cached detail | 0.109 | 0 |
| Aged work, inbox and planner | 38.810 | 3 |
| Warm after refresh | 0.117 | 0 |

The cold, initial detail and aged rows have one sample each. Each repeated path used 100 calls. These timings include no real school network, no pagination, and no live write. A full live stale refresh was deliberately omitted to limit traffic.

## Gateway

Run `cargo build --locked --features hosted` and `python scripts/bench-gateway.py target/debug/canvas`. Only the debug gateway accepts a loopback HTTP upstream. This drill provisions eight mock grants and checks the correct student label on every response. It measures 64 sequential requests per student with eight students in parallel, including local connection setup. Run against the mock only. A separate integration test covers expiry fencing on grant-file removal and rejected access.


In the Windows debug loopback test, 512 of 512 warm reads returned the expected student's rows. The eight clients together achieved 1,214.7 reads/s with 5.58 ms median and 10.36 ms p95 and zero additional upstream requests. This is a short synthetic check on one PC, without TLS or a reverse proxy. It cannot establish production throughput or tail latency.

## Verification scope

Both native build configurations passed unit and integration tests. The optional feature adds a gateway test. The manual CLI timing test was run separately. Clippy passed with warnings denied. The Linux x86-64 target passed Cargo checking including the hosted feature and tests using a cross C compiler for native dependencies. There was no Linux runtime test, macOS test, hosted school grant, real write or production deployment. Existing plugin validation passed with warnings. The benchmark scripts never use the supplied personal credential.
