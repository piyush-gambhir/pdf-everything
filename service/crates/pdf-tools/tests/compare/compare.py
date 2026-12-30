#!/usr/bin/env python3
"""Compares two workers page by page: what they answer, and how their PDFs look.

    compare.py OLD_URL NEW_URL REPORT.json [--images DIR] FILE.pdf ...

Runs every operation that returns PDFs on every file with both workers, draws the results with
Poppler and compares the pictures, the text and the structure (qpdf). Needs poppler-utils, qpdf and
numpy.
"""

import argparse
import base64
import json
import re
import subprocess
import tempfile
import urllib.error
import urllib.request
from pathlib import Path

import numpy

RESOLUTION = 60
# Of a large file, only so many pages are drawn.
MOST_PAGES = 12


def call(origin, operation, files, options):
    body = {"files": [base64.b64encode(file).decode() for file in files], "options": options}
    request = urllib.request.Request(
        f"{origin}/v1/execute/{operation}",
        json.dumps(body).encode(),
        {"content-type": "application/json"},
    )
    try:
        with urllib.request.urlopen(request, timeout=300) as response:
            return 200, json.load(response)
    except urllib.error.HTTPError as error:
        return error.code, json.load(error)


def run(*command):
    return subprocess.run(command, capture_output=True, check=False)


def page_count(path):
    found = re.search(rb"Pages:\s+(\d+)", run("pdfinfo", path).stdout)
    return int(found[1]) if found else 0


def picture(path, page):
    data = run("pdftoppm", "-r", str(RESOLUTION), "-f", str(page), "-l", str(page), path).stdout
    head = re.match(rb"P6\s+(\d+)\s+(\d+)\s+255\s", data)
    if not head:
        return None
    width, height = int(head[1]), int(head[2])
    return numpy.frombuffer(data, numpy.uint8, offset=head.end()).reshape(height, width, 3)


def difference(old, new):
    """The share of pixels that differ clearly, in percent."""
    if old is None or new is None:
        return 100.0
    if old.shape != new.shape:
        if abs(old.shape[0] - new.shape[0]) > 1 or abs(old.shape[1] - new.shape[1]) > 1:
            return 100.0
        height, width = min(old.shape[0], new.shape[0]), min(old.shape[1], new.shape[1])
        old, new = old[:height, :width], new[:height, :width]
    apart = numpy.abs(old.astype(int) - new.astype(int)).max(axis=2) > 8
    return round(float(apart.mean() * 100), 3)


def words(path):
    text = run("pdftotext", "-enc", "UTF-8", path, "-").stdout.decode("utf8", "replace")
    return [page.split() for page in text.split("\f")]


def save_side_by_side(old, new, path):
    if old is None or new is None:
        return
    height = max(old.shape[0], new.shape[0])
    fill = [
        numpy.pad(image, ((0, height - image.shape[0]), (0, 4), (0, 0)), constant_values=128)
        for image in (old, new)
    ]
    image = numpy.concatenate(fill, axis=1)
    path.write_bytes(b"P6 %d %d 255\n" % (image.shape[1], image.shape[0]) + image.tobytes())


def cases(file, pages, fields):
    half = max(1, pages // 2)
    yield "merge", [file, file], {}
    yield "split", [file], {"mode": "ranges", "ranges": [f"1-{half}", f"{pages}"]}
    yield "rotate", [file], {"angle": 90}
    if pages > 1:
        yield "remove-pages", [file], {"pages": f"{half + 1}-{pages}"}
    yield "extract-pages", [file], {"pages": f"{pages},1"}
    yield "reorder", [file], {"order": list(range(pages, 0, -1))}
    yield "crop", [file], {"marginPoints": {"top": 50, "left": 30}}
    yield "watermark", [file], {"text": "DRAFT copy", "position": "top-left", "rotation": 0}
    yield "watermark", [file], {"text": "CONFIDENTIAL", "position": "bottom-right", "rotation": 30}
    yield "watermark", [file], {"text": "CONFIDENTIAL"}
    yield "page-numbers", [file], {}
    yield "page-numbers", [file], {"position": "top-right", "format": "n_of_m", "startNumber": 9}
    yield "metadata", [file], {"title": "New title", "keywords": ["a", "b"]}
    yield "resize-pages", [file], {"scale": 0.7}
    yield "page-size-convert", [file], {"targetSize": "a5"}
    yield "page-size-convert", [file], {"targetSize": "a3", "fitMode": "box-only"}
    if fields:
        values = {}
        for index, field in enumerate(fields):
            if field["type"] == "text":
                values[field["name"]] = str(index % 10)
            elif field["type"] == "checkbox":
                values[field["name"]] = index % 2 == 0
            elif field["type"] in ("radio-group", "dropdown") and field.get("options"):
                values[field["name"]] = field["options"][-1]
        yield "forms-fill", [file], {"fields": values}
        yield "forms-fill", [file], {"fields": values, "flatten": True}
    yield "forms-flatten", [file], {}


def compare(name, operation, options, answers, folder, images):
    (old_status, old), (new_status, new) = answers
    row = {
        "file": name,
        "operation": operation,
        "options": json.dumps(options)[:120],
        "status": [old_status, new_status],
    }
    if old_status != 200 or new_status != 200:
        row["errors"] = [
            None if status == 200 else f"{body.get('error')}: {body.get('message')}"[:200]
            for status, body in ((old_status, old), (new_status, new))
        ]
        return row
    if old.get("meta") != new.get("meta"):
        row["meta"] = "differs"
    parts = [body["data"] if isinstance(body["data"], list) else [body["data"]] for body in (old, new)]
    row["files"] = [len(part) for part in parts]
    row["bytes"] = [sum(len(data) * 3 // 4 for data in part) for part in parts]
    row["pages"], row["different"], row["text"], row["qpdf"] = [], [], True, 0
    if len(parts[0]) != len(parts[1]):
        row["different"].append(["the number of files differs", 0, 100.0])
        return row
    for index, (old_data, new_data) in enumerate(zip(*parts)):
        paths = [str(folder / "old.pdf"), str(folder / "new.pdf")]
        for path, data in zip(paths, (old_data, new_data)):
            Path(path).write_bytes(base64.b64decode(data))
        counts = [page_count(path) for path in paths]
        row["pages"].append(counts)
        row["qpdf"] = max(row["qpdf"], run("qpdf", "--check", paths[1]).returncode)
        row["text"] = row["text"] and words(paths[0]) == words(paths[1])
        if counts[0] != counts[1] or not counts[1]:
            row["different"].append([index, "the number of pages", 100.0])
            continue
        step = max(1, counts[1] // MOST_PAGES)
        for page in range(1, counts[1] + 1, step):
            pictures = [picture(path, page) for path in paths]
            apart = difference(*pictures)
            if apart > 0:
                row["different"].append([index, page, apart])
                if images:
                    label = re.sub(r"\W+", "-", f"{name}-{operation}-{options}")[:90]
                    save_side_by_side(*pictures, images / f"{label}-{index}-{page}.ppm")
    return row


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("old")
    parser.add_argument("new")
    parser.add_argument("report", type=Path)
    parser.add_argument("--images", type=Path)
    parser.add_argument("files", nargs="+", type=Path)
    arguments = parser.parse_args()
    if arguments.images:
        arguments.images.mkdir(parents=True, exist_ok=True)
    rows = []
    with tempfile.TemporaryDirectory() as folder:
        for path in arguments.files:
            file = path.read_bytes()
            fields = [
                call(origin, "forms-extract", [file], {}) for origin in (arguments.old, arguments.new)
            ]
            known = fields[0][1].get("value") if fields[0][0] == 200 else None
            rows.append(
                {
                    "file": path.name,
                    "operation": "forms-extract",
                    "status": [status for status, _ in fields],
                    "same": known == fields[1][1].get("value"),
                }
            )
            if not rows[-1]["same"]:
                rows[-1]["answers"] = [json.dumps(body)[:300] for _, body in fields]
            print(json.dumps(rows[-1]), flush=True)
            pages = page_count(str(path))
            if not pages:
                continue
            for operation, files, options in cases(file, pages, known):
                answers = [
                    call(origin, operation, files, options)
                    for origin in (arguments.old, arguments.new)
                ]
                row = compare(path.name, operation, options, answers, Path(folder), arguments.images)
                rows.append(row)
                print(json.dumps(row), flush=True)
    arguments.report.write_text(json.dumps(rows, indent=1))


if __name__ == "__main__":
    main()
