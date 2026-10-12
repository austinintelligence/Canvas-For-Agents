#!/bin/sh
# Read-only benchmarks. Startup always; live Canvas timings only when a profile is set up.
# Never writes to Canvas. Usage: scripts/bench.sh [path/to/canvas]
set -eu
bin=${1:-target/release/canvas}
[ -x "$bin" ] || { cargo build --release --locked --quiet; bin=target/release/canvas; }

python3 -I - "$bin" <<'PY'
import os, subprocess, sys, statistics, tempfile, time
bin = sys.argv[1]

def timed(args, env=None, n=1):
    times, out, err = [], b"", b""
    for _ in range(n):
        t = time.perf_counter()
        p = subprocess.run([bin] + args, capture_output=True, env=env)
        times.append((time.perf_counter() - t) * 1000)
        out, err = p.stdout, p.stderr
    return statistics.median(times), out, err, p.returncode

med, *_ = timed(["--version"], n=40)
print(f"startup  --version            {med:7.1f} ms  (binary {os.path.getsize(bin)/1e6:.2f} MB)")

status = subprocess.run([bin, "auth", "status"], capture_output=True, text=True).stdout
if "Token: missing" in status or "not set up" in status:
    print("live     skipped: run `canvas auth setup` first")
    sys.exit(0)

env = dict(os.environ, CANVAS_TRACE="1")
cold_state = tempfile.mkdtemp(prefix="canvas-bench-")
cold_env = dict(env, XDG_STATE_HOME=cold_state)
for label, args, e in [
    ("cold     brief (empty cache)", ["brief", "--peek"], cold_env),
    ("warm     brief (fresh cache)", ["brief", "--peek"], cold_env),
    ("refresh  brief --fresh      ", ["brief", "--peek", "--fresh"], cold_env),
    ("warm     due --days 14      ", ["due", "--days", "14"], cold_env),
    ("warm     grades             ", ["grades"], cold_env),
]:
    ms, out, err, rc = timed(args, e)
    requests = err.decode().count("canvas: ")
    print(f"{label} {ms:7.1f} ms  {requests:2d} requests  {len(out):6d} B out  exit {rc}")
PY
