"""Offline read benchmark. Synthetic Canvas on loopback, never contacts a school."""
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import tempfile
from threading import Thread
from time import perf_counter_ns
from urllib.parse import urlsplit

now = datetime.now(timezone.utc)
courses = [dict(id=str(i), name=f"Course {i}", course_code=f"C{i}") for i in range(1,12)]
groups = []
for course in courses:
    rows = [dict(_id=str(i),name=f"Lab {i}",dueAt=(now+timedelta(hours=i)).isoformat(),
                 published=True,submissionTypes=["online_upload"]) for i in range(int(course["id"]),316,11)]
    def connection(nodes):
        return dict(nodes=nodes,pageInfo=dict(hasNextPage=False))
    groups.append(dict(_id=course["id"],assignmentsConnection=connection(rows),
                       assignmentGroupsConnection=connection([]),
                       submissionsConnection=connection([dict(assignmentId=a["_id"],state="unsubmitted") for a in rows])))
class Fake(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self,*args): pass
    def do_POST(self):
        assert self.path == "/api/graphql"
        self.rfile.read(int(self.headers["content-length"]))
        self.answer(dict(data=dict(courses=groups)))
    def do_GET(self):
        route = urlsplit(self.path).path
        if route.endswith("profile"): data=dict(id="7",time_zone="UTC")
        elif route.endswith("courses"): data=courses
        elif route.endswith("unread_count"): data=dict(unread_count=0)
        elif route.endswith("assignments/1"): data=dict(id="1",name="Lab 1",description="Synthetic task.")
        elif route.endswith("submissions/self"): data=dict(attempt=0,workflow_state="unsubmitted")
        else: data=[]
        self.answer(data)
    def answer(self,value):
        body=json.dumps(value).encode()
        self.send_response(200)
        self.send_header("Content-Type","application/json")
        self.send_header("Content-Length",str(len(body)))
        self.end_headers()
        self.wfile.write(body)

def run(home,port):
    exe=sys.argv[1] if len(sys.argv)>1 else "target/release/canvas"
    env={k:v for k,v in os.environ.items() if not k.startswith("CANVAS_") and k!="CODEX_SANDBOX_NETWORK_DISABLED"}
    env.update(CANVAS_HOME=home,CANVAS_BASE_URL=f"http://127.0.0.1:{port}",CANVAS_ACCESS_TOKEN="fake",CANVAS_READ_ONLY="1")
    def read(label,req,n,expected):
        wall=[]
        for i in range(n):
            payload=json.dumps(req).encode()+b"\n"
            t=perf_counter_ns()
            p.stdin.write(payload)
            p.stdin.flush()
            line=p.stdout.readline()
            wall.append((perf_counter_ns()-t)/1e6)
            v=json.loads(line)
            assert v["ok"] and v["complete"] and v["requests"]==expected, (label,v)
        print(f"{label:18} n={n:4} p50={statistics.median(wall):8.3f} ms p95={sorted(wall)[(95*n-1)//100]:8.3f} ms requests={expected}")
        return v
    brief=dict(op="focus",view="brief")
    due=dict(op="focus",view="due",days=30)
    with subprocess.Popen([exe,"session"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,env=env) as p:
        assert read("cold brief",brief,1,6)["total"]>0
        read("warm brief",brief,100,0)
        assert read("due",due,100,0)["total"]==315
        read("title search",dict(op="focus",view="search",query="lab"),100,0)
        read("detail",dict(op="open",refs=["a1"]),1,2)
        read("warm detail",dict(op="open",refs=["a1"]),100,0)
        p.stdin.close()
    path=next(Path(home).rglob("snapshot.json"))
    saved=json.loads(path.read_bytes())
    for k in ("work","inbox","planner"):
        saved["src"][k]["at"]-=301
    path.write_text(json.dumps(saved),encoding="utf8")
    with subprocess.Popen([exe,"session"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,env=env) as p:
        read("aged brief",brief,1,3)
        read("refreshed brief",brief,100,0)
        p.stdin.close()

if __name__=="__main__":
    with ThreadingHTTPServer(("127.0.0.1",0),Fake) as school, tempfile.TemporaryDirectory() as home:
        Thread(target=school.serve_forever,daemon=True).start()
        try: run(home,school.server_port)
        finally: school.shutdown()
