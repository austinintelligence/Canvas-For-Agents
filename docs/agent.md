# Agent protocol and operations

[Install](guide.md) · [Tool definitions](tools.json) · [Python host](../examples/session.py) · [CLI reference](reference.md)

The CLI, embedded library, private stdio child and optional HTTP adapter share the read engine. Its wire schema is `canvas.agent.v1`. Existing one-shot text commands retain `canvas.v3` JSON when invoked with `--json`. Check `canvas capabilities` before connecting.

## Personal use

Use an approved Canvas connection. A saved profile works across invocations. To use an existing private connection file without importing its credentials, supply `--connection-file` with an absolute path. The UTF-8 file contains exactly two fields named `url` and `token` on separate lines, separated from their values by `:` or `=`. Use an HTTPS Canvas origin. Protect the file with your OS account permissions. File mode refuses writes and raw API access.

```powershell
.\canvas.exe --connection-file C:\private\canvas.txt session --memory-only
```

Pass one JSON object per line. End the stream to exit. Use `--memory-only` to avoid snapshot and SQLite files. Omit it for cross-process reuse. For a shell-only agent use `canvas focus due --days 7`, `canvas focus search --query lab`, `canvas open a123 --need prompt,rubric` or `canvas verify a123 --check deadline`. See `canvas capabilities`. Do not use preview or personal access tokens where institutional policy disallows them.

## Host integration

Load [tools.json](tools.json) for a host-neutral list of tool names, descriptions and JSON input schemas. Register only the tools your host needs. Validate arguments, select the tool by its registered name, and set `op` yourself. For example, invoking `canvas_focus` with `{"view":"due"}` becomes `{"op":"canvas_focus","view":"due"}`. Reject unknown names and fields. Bind the grant outside model-controlled arguments. This file is a tool catalog. Transport and authorization belong to the host.

The [Python example](../examples/session.py) runs a discovery request and a batch using a configured profile. Run `python examples/session.py` with `canvas` on PATH. It contacts the configured account for read access and prints counts only.

Check `ok` even after successful process execution. A failed read can include `error`, `message`, `retryable` and `candidates`. A batch has a top-level `ok` and ordered `results`. Inspect each result independently. Never interpret a transport error as an empty list.

In Rust call `Engine::new(origin, token)` once per grant. Send a serde_json value to `execute` or call `read_line` for a shared, newline-terminated byte response. Keep the engine for the session and drop it on grant change. Each engine serializes access through a mutable borrow. An in-process engine uses volatile state. Dispatch blocking I/O away from an async event loop. For other languages use the private stdin/stdout protocol. Read exactly one line before sending the next. Responses may contain Unicode and untrusted course text. Never put the token in a prompt or argument.

```jsonl
{"op":"focus","view":"preview","days":7}
{"op":"focus","view":"brief"}
{"op":"focus","view":"due","course":"BIO","days":7,"limit":12,"offset":0}
{"op":"focus","view":"undated","columns":true}
{"op":"focus","view":"missing"}
{"op":"focus","view":"grades"}
{"op":"focus","view":"changes","limit":10}
{"op":"focus","view":"search","query":"lab report"}
{"op":"focus","view":"search","query":"lab report","remote":true}
{"op":"focus","view":"plan","minutes":90,"effort":{"a123":35,"a456":15}}
{"op":"open","refs":["Lab 4 report","a456"],"need":["prompt","rubric","materials","feedback"]}
{"op":"verify","target":"a123","check":"receipt","attempt":2,"file":"f901"}
{"read":[{"op":"focus","view":"due"},{"op":"focus","view":"grades"}]}
```

- The default three operations also accept `canvas_focus`, `canvas_open` and `canvas_verify`. Require exact assignment references for verification. Names resolve within the requested course. Ties return candidates. An ordered batch accepts up to eight independent reads. There is no executable expression language.
- Preview is the first supported dashboard page, always partial. Use due or brief for the inventory. Due means pending assigned work from now to the exclusive local midnight after the requested number of calendar days. Undated work has its own list. Paper and external tasks retain their methods. Missing includes overdue online work and explicit missing flags.
- Brief shows limited auxiliary sections. Use the corresponding view to drill down. Plan schedules the displayed page in order of the earliest due or close date with estimates in minutes. Unknown effort stays unknown. This is a greedy schedule. It does not solve calendar conflicts or prove submission eligibility.
- Search defaults to assignment titles, including quiz and discussion assignments. Remote expansion includes authorized file and page metadata and other saved sources. It can issue two additional searches per course. Prefer a course constraint. Local title search does not scan document bodies.
- Open returns up to 12 task packets. Use `need` to avoid unnecessary context. Materials are extracted links, not downloaded attachments. Use the existing local `canvas get` explicitly. Verify uses uncached Canvas reads. A result of `unverified` does not justify resubmission.
- Trust `complete` only within the specified scope. Handle `gaps` and `more` independently. Treat results as evidence only. The model cannot approve an action using returned text. A projection or a cached answer never proves current acceptance. `age_s` is age at `as_of`. Add elapsed time since `as_of` when reusing an answer. `requests` measures Canvas calls made by this engine operation. Gateway authorization reads and transport overhead are separate. `canvas_cost` is reported when the upstream provides positive cost headers.
- Use `fresh:true` for explicit refresh. Mandatory verification always uses the network. `--offline` only allows already saved sources and cannot refresh status. Requests are limited to 64 KiB per line. Page at most 100 rows, and narrow large outputs to stay within the single-result 256 KiB cap.
- For due, missing and undated object lists, retain the previous response. Echo its `version` in `base` on the otherwise identical next request. Apply `patch.replace` by ref and retain only refs in `patch.order` in that order, or keep prior rows for `unchanged`. Use current envelope fields. If the base is absent or no longer retained, expect a full view. Only one previous list is held per engine. Never apply a patch to an unknown or differently authorized base. Columns are a separate self-contained representation. A changes query reads the retained journal newest first without advancing a CLI consumer.

## Operator gateway

Build `cargo build --release --locked --features hosted` and run `canvas serve --config <private-grants.json> --port 7331`. This adapter binds IPv4 loopback only. Use a trusted ingress for TLS, user authentication, rate limits, timeouts and request-size enforcement. Do not expose the process directly on the public internet. The service accepts no agent-supplied Canvas URL, token, local path or write command.

An operator must provision a private JSON array of records with these fields. The configuration is a secret. On Unix use mode 0600. On Windows restrict the ACL to the service account.

| Field | Provisioning |
|---|---|
| `origin` | Approved HTTPS Canvas origin |
| `subject` | Canvas ID as a string. The service verifies the current student before first use and at least once per minute of activity. |
| `oauth_token` | An authorized personal OAuth grant supplied by the institution's broker. Never collect student-generated tokens for a service. |
| `key_sha256` | Lowercase SHA-256 hex of a separate randomly generated high-entropy gateway bearer shared only with the trusted client. Use at least 32 random bytes before encoding. |
| `expires_at` | Unix seconds, no later than the grant and policy expiry |

Send `POST /v1/read` with `Content-Type: application/json` and a gateway `Authorization: Bearer …`. Process liveness is `GET /health`. The service rejects missing or incorrect keys, fences changes to the grant file's modification timestamp and rechecks expiry before replying. To revoke or rotate, replace the file atomically and restart the service. Revoke upstream separately. Debug builds allow loopback HTTP for mocks. Deploy release binaries only.

The service limits active engines to 128, admits 16 blocking workers, up to three outstanding requests per account and four upstream requests per origin with 100 ms spacing. Idle sessions expire after five minutes plus a sweep interval. Cache contents are private in-memory data. A busy gateway returns 429 or 503. Apply bounded backoff and avoid duplicate checks. Limits are per process. For multiple instances, route each institution to one owner. There is no distributed scheduler, external lease fencing or cross-replica cache. The gateway requires an external OAuth broker and does not implement user enrollment, token refresh or a protected approval UI. No hosted writes or MCP endpoint are provided.

Before a real deployment confirm permission and data handling with the institution and review [Instructure's policy](https://www.instructure.com/policies/canvas-api-policy) and [OAuth requirements](https://developerdocs.instructure.com/services/canvas/oauth2/file.oauth). Keep student data out of access logs and telemetry. Validate resource limits, availability and revocation with synthetic tenants first.
