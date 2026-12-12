"""Check local links, tool drift, agent examples and skill setup without school access."""

import json
import os
from pathlib import Path
import re
import runpy
import subprocess
import sys
import tempfile
from threading import Thread
from http.server import ThreadingHTTPServer


root = Path(__file__).resolve().parents[1]
exe = Path(sys.argv[1]).resolve(strict=True)
os.chdir(root)


def text(path):
    return Path(path).read_text(encoding="utf-8")


def check_links():
    files = [*root.glob("*.md"), root / "llms.txt"]
    for directory in ["docs", "skills", ".github", "commands"]:
        files.extend((root / directory).rglob("*.md"))
    for page in files:
        for url in re.findall(r'(?:\]\(|(?:href|src|srcset)=")([^)"]+)', text(page)):
            if "://" in url:
                continue
            path, _, anchor = url.partition("#")
            dest = (page.parent / path).resolve() if path else page
            assert dest.is_relative_to(root) and dest.is_file(), (page, url)
            if anchor:
                headings = re.findall(r"^#+ (.+)$", text(dest), flags=re.M)
                ids = [re.sub(r"[^\w -]", "", h.lower()).replace(" ", "-") for h in headings]
                assert anchor in ids, (page, url)
    print("Checked local links in", len(files), "documents")


def check_tools():
    caps = json.loads(subprocess.check_output([exe, "capabilities"]))
    assert caps["read_only"] and caps["schema"] == "canvas.agent.v1"
    tools = {tool["name"]: tool["inputSchema"] for tool in json.loads(text("docs/tools.json"))}
    assert set(tools) == {"canvas_" + op for op in caps["operations"]}
    for name, field in [("focus", "view"), ("open", "need"), ("verify", "check")]:
        schema = tools["canvas_" + name]
        assert schema["additionalProperties"] is False
        props = schema["properties"]
        assert set(schema["required"]) <= set(props)
        choices = props[field].get("items", props[field])["enum"]
        assert choices == caps["operations"][name], name
    assert tools["canvas_open"]["properties"]["refs"]["maxItems"] == caps["max_refs"]
    assert tools["canvas_focus"]["properties"]["limit"]["maximum"] == caps["max_rows"]


def check_examples():
    fake = runpy.run_path("scripts/bench-agent.py")["Fake"]
    with tempfile.TemporaryDirectory() as home, ThreadingHTTPServer(("127.0.0.1", 0), fake) as school:
        env = {k: v for k, v in os.environ.items()
               if not k.startswith("CANVAS_") and k != "CODEX_SANDBOX_NETWORK_DISABLED"}
        env.update(CANVAS_HOME=home, HOME=home, USERPROFILE=home, CODEX_HOME=home,
                   OPENCLAW_STATE_DIR=home, CANVAS_ACCESS_TOKEN="fixture",
                   CANVAS_BASE_URL=f"http://127.0.0.1:{school.server_port}",
                   CANVAS_READ_ONLY="1", PATH=str(exe.parent) + os.pathsep + env["PATH"])
        Thread(target=school.serve_forever, daemon=True).start()
        try:
            for host in ("codex", "claude", "openclaw"):
                subprocess.check_output([exe, "integrate", host, "--skill-only", "--dry-run"], env=env)
            out = subprocess.check_output([sys.executable, "examples/session.py"], env=env, timeout=30)
            assert b"due " in out and b"missing " in out and b"unknown" not in out, out
            requests = [
                {"op": "canvas_focus", "view": "due"},
                {"op": "canvas_open", "refs": ["a1"], "need": ["prompt"]},
                {"op": "canvas_verify", "target": "a1", "check": "receipt"},
            ]
            data = b"".join(json.dumps(item).encode() + b"\n" for item in requests)
            out = subprocess.check_output([exe, "session", "--memory-only"], input=data, env=env, timeout=30)
            replies = [json.loads(line) for line in out.splitlines()]
            assert len(replies) == 3 and all(r["ok"] for r in replies), replies
            assert replies[-1]["status"] == "unverified"
        finally:
            school.shutdown()
    print("Verified agent tool catalog, dry runs, Python session and read aliases")


if __name__ == "__main__":
    check_links()
    check_tools()
    check_examples()
