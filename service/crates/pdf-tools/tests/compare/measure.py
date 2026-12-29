#!/usr/bin/env python3
"""Measures one operation of a worker over HTTP, from beside its container.

    measure.py PORT CGROUP CASE RUNS WARM_UP FOLDER

CGROUP is the directory of the container's control group, which counts its processor time and
memory with all its processes. measure.sh runs this for every case, each on a new container.
"""

import base64
import http.client
import json
import statistics
import sys
import threading
import time
from pathlib import Path

port, group, case, runs, warm_up, folder = sys.argv[1:]
group, folder = Path(group), Path(folder)


def files(*names):
    return [base64.b64encode((folder / name).read_bytes()).decode() for name in names]


def form(name):
    values = json.loads((folder / name).with_suffix(".json").read_text())
    return {"fields": values}


CASES = {
    "rotate, 4 pages": lambda: ("rotate", files("menu.pdf"), {"angle": 90}),
    "merge, 4 + 6 pages": lambda: ("merge", files("menu.pdf", "spa.pdf"), {}),
    "split, 15 pages": lambda: ("split", files("arxiv.pdf"), {"mode": "each"}),
    "watermark, 6 pages": lambda: ("watermark", files("spa.pdf"), {"text": "CONFIDENTIAL"}),
    "page numbers, 15 pages": lambda: ("page-numbers", files("arxiv.pdf"), {}),
    "fill a form, 2 pages": lambda: ("forms-fill", files("f1040.pdf"), form("f1040.pdf")),
    "flatten a form, 6 pages": lambda: ("forms-flatten", files("fw9.pdf"), {}),
    "text, 4 pages": lambda: ("extract-text", files("menu.pdf"), {}),
    "text, 15 pages": lambda: ("extract-text", files("arxiv.pdf"), {}),
    "images, 2 small": lambda: ("images-to-pdf", files("small.jpg", "small.png"), {}),
    "rotate, 492 pages": lambda: ("rotate", files("nist.pdf"), {"angle": 90}),
    "merge, 492 + 126 pages": lambda: ("merge", files("nist.pdf", "i1040gi.pdf"), {}),
    "extract, 246 of 492": lambda: (
        "extract-pages",
        files("nist.pdf"),
        {"pages": ",".join(str(page) for page in range(1, 493, 2))},
    ),
    "split, 126 pages": lambda: ("split", files("i1040gi.pdf"), {"mode": "each"}),
    "watermark, 492 pages": lambda: ("watermark", files("nist.pdf"), {"text": "CONFIDENTIAL"}),
    "text, 492 pages": lambda: ("extract-text", files("nist.pdf"), {}),
    "images, 4 of 12 MP": lambda: (
        "images-to-pdf",
        files("large.jpg", "large.png", "large.jpg", "large.png"),
        {},
    ),
}

if case == "list":
    print("\n".join(CASES))
    sys.exit()


def number(name, key=None):
    text = (group / name).read_text()
    if key is None:
        return int(text)
    return next(int(line.split()[1]) for line in text.splitlines() if line.split()[0] == key)


highest = 0
done = False


def watch():
    global highest
    while not done:
        highest = max(highest, number("memory.stat", "anon"))
        time.sleep(0.004)


operation, documents, options = CASES[case]()
body = json.dumps({"files": documents, "options": options}).encode()


def call():
    connection = http.client.HTTPConnection("127.0.0.1", int(port), timeout=600)
    began = time.perf_counter()
    headers = {"content-type": "application/json"}
    connection.request("POST", f"/v1/execute/{operation}", body, headers)
    response = connection.getresponse()
    data = response.read()
    wall = time.perf_counter() - began
    if response.status != 200:
        raise SystemExit(f"{case}: {response.status} {data[:300]}")
    return wall, len(data)


idle = number("memory.stat", "anon")
threading.Thread(target=watch, daemon=True).start()
first, size = call()
for _ in range(int(warm_up)):
    call()
# What a worker leaves for after its answer counts too.
time.sleep(0.3)
before = number("cpu.stat", "usage_usec")
walls = [call()[0] for _ in range(int(runs))]
time.sleep(0.3)
cpu = (number("cpu.stat", "usage_usec") - before) / int(runs) / 1000
done = True
MB = 1 << 20
print(
    json.dumps(
        {
            "case": case,
            "cpu_ms": round(cpu, 1),
            "wall_ms": round(statistics.median(walls) * 1000, 1),
            "first_ms": round(first * 1000, 1),
            "peak_mb": round(highest / MB),
            "idle_mb": round(idle / MB, 1),
            "answer_kb": size // 1024,
        }
    ),
    flush=True,
)
