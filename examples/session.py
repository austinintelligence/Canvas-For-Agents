"""A private Canvas for Agents child. This example prints counts only."""

import json
import subprocess


def read(child, request):
    payload = json.dumps(request, separators=(",", ":")).encode("utf-8") + b"\n"
    if len(payload) > 65536:
        raise ValueError("Request exceeds the session limit")
    child.stdin.write(payload)
    child.stdin.flush()
    line = child.stdout.readline()
    if not line:
        raise RuntimeError("Canvas session closed. Check the local profile.")
    return json.loads(line)


def main():
    with subprocess.Popen(
        ["canvas", "session", "--memory-only"],
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
    ) as child:
        try:
            caps = read(child, {"op": "capabilities"})
            if caps.get("schema") != "canvas.agent.v1" or not caps.get("read_only"):
                raise RuntimeError("Unsupported agent protocol")
            batch = read(child, {"read": [
                {"op": "focus", "view": "due", "days": 7},
                {"op": "focus", "view": "missing"},
            ]})
            if "results" not in batch:
                raise RuntimeError("No results. Check the connection.")
            for view, result in zip(("due", "missing"), batch["results"]):
                if not result.get("ok") or not result.get("complete"):
                    print(view, "unknown or partial")
                    continue
                print(view, result["total"], "more pages" if result.get("more") else "")
        finally:
            child.stdin.close()


if __name__ == "__main__":
    main()
