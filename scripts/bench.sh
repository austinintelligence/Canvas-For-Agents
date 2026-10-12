#!/bin/sh
# Read-only benchmarks: startup; live brief/due/grades when a profile exists. Never writes Canvas.
set -eu
b=${1:-target/release/canvas}; [ -x "$b" ] || { cargo build --release --locked -q; b=target/release/canvas; }
python3 -I - "$b" <<'PY'
import os,subprocess as sp,sys,statistics as st,tempfile,time
b=sys.argv[1]
def t(a,e=None,n=1):
    r=[]
    for _ in range(n):
        s=time.perf_counter();p=sp.run([b]+a,capture_output=True,env=e);r.append((time.perf_counter()-s)*1000)
    return st.median(r),p
m,_=t(["--version"],n=40);print(f"startup  --version   {m:8.1f} ms  (binary {os.path.getsize(b)/1e6:.2f} MB)")
if "missing" in sp.run([b,"auth","status"],capture_output=True,text=True).stdout or "Not set up" in sp.run([b,"auth","status"],capture_output=True,text=True).stdout:sys.exit(print("live     skipped: run `canvas auth setup`"))
e=dict(os.environ,CANVAS_TRACE="1",XDG_STATE_HOME=tempfile.mkdtemp())
for l,a in[("cold     brief",["brief","--peek"]),("warm     brief",["brief","--peek"]),("refresh  brief",["brief","--peek","--fresh"]),("warm     due",["due","--days","14"]),("warm     grades",["grades"])]:
    m,p=t(a,e);print(f"{l:<16}{m:9.1f} ms  {p.stderr.decode().count('canvas: '):2d} requests  {len(p.stdout):6d} B  exit {p.returncode}")
PY
