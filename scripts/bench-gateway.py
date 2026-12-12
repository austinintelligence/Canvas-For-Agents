"""Loopback load test. Requires a debug build with the hosted feature."""
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
from http.client import HTTPConnection
from http.server import ThreadingHTTPServer
import json
import os
from pathlib import Path
import runpy
import secrets
import statistics
import subprocess
import sys
import tempfile
from threading import Thread
from time import perf_counter_ns, time

fixture = runpy.run_path(str(Path(__file__).with_name("bench-agent.py")))
Fake = fixture["Fake"]
class School(Fake):
    protocol_version = 'HTTP/1.0'
    calls = 0
    def answer(self, value):
        School.calls += 1
        user = self.headers["Authorization"].split("-")[-1]
        if isinstance(value,dict) and "time_zone" in value:
            value["id"] = user
        if isinstance(value,dict) and "data" in value:
            value = json.loads(json.dumps(value).replace("Lab ",f"User{user} Lab "))
        super().answer(value)

def run(exe,school,root):
    keys=[secrets.token_hex(32) for _ in range(8)]
    records=[dict(key_sha256=sha256(k.encode()).hexdigest(),origin=f"http://127.0.0.1:{school.server_port}",
                  subject=str(i+1),oauth_token=f"fake-token-{i+1}",expires_at=int(time())+180)
             for i,k in enumerate(keys)]
    path=Path(root)/"mock.json"
    path.write_text(json.dumps(records),encoding="utf8")
    path.chmod(0o600)
    env={k:v for k,v in os.environ.items() if not k.startswith("CANVAS_")}
    with subprocess.Popen([exe,"serve","--config",str(path),"--port","0"],stderr=subprocess.PIPE,env=env) as server:
        try:
            line=server.stderr.readline().decode()
            assert line.startswith("Listening on 127.0.0.1:"),"Use the debug hosted binary with test origins enabled"
            port=int(line.strip().split(":")[-1])
            def call(i):
                conn=HTTPConnection("127.0.0.1",port,timeout=30)
                body=json.dumps(dict(op="focus",view="due",days=30))
                start=perf_counter_ns()
                try:
                    conn.request("POST","/v1/read",body,{"Authorization":f"Bearer {keys[i]}","Content-Type":"application/json"})
                    response=conn.getresponse()
                    payload=response.read()
                    elapsed=(perf_counter_ns()-start)/1e6
                    assert response.status==200,response.status
                    v=json.loads(payload)
                    assert v["complete"] and v["total"]==315
                    assert all(item["title"].startswith(f"User{i+1} ") for item in v["items"])
                    return elapsed
                finally:
                    conn.close()
            with ThreadPoolExecutor(max_workers=len(keys)) as pool:
                list(pool.map(call,range(len(keys))))
                start=perf_counter_ns()
                before=School.calls
                samples=sorted(t for ts in pool.map(lambda i:[call(i) for _ in range(64)],range(len(keys))) for t in ts)
                duration=(perf_counter_ns()-start)/1e9
                assert before==School.calls
                print(f"8 principals, {len(samples)} reads, {len(samples)/duration:.1f} reads/s, "
                      f"median {statistics.median(samples):.2f} ms, p95 {samples[486]:.2f} ms, zero warm upstream calls")
        finally:
            server.terminate()

if __name__=="__main__":
    with ThreadingHTTPServer(("127.0.0.1",0),School) as school, tempfile.TemporaryDirectory() as root:
        Thread(target=school.serve_forever,daemon=True).start()
        try: run(sys.argv[1],school,root)
        finally: school.shutdown()
