#!/usr/bin/env python3
"""Proves a template: compares documents made from it with Chromium, and writes a template file.

    prove.py SAMPLES FILE [--work DIR] [--pdf-maker PROGRAM] [--image IMAGE] [--check]

SAMPLES holds documents of one or more templates as the product makes them, `NAME.html` or
`NAME.md`, with the request's options in `NAME.json`, and made-up data. Take the shortest and the
longest values, every block that may be left out, every script, and tables that end on, before and
after the end of a page: pdf-maker draws a document only within what the samples show.

Every sample is rendered by the Chromium worker and by pdf-maker, and compared as strictly as the
designs of this folder. FILE is written only when no sample that pdf-maker draws is different. Those
that it refuses are listed; what only they show is not in the file. So are those with a line that ends
within a pixel of the edge and elsewhere than in Chromium: their texts are refused. The file says what it was made
from: the samples, options, references, PDFs, the Chromium image, the engine and the comparison. With
`--check` it is not written, but must be there and say the same.
"""

import argparse
import hashlib
import json
import subprocess
import sys
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import compare

HERE = Path(__file__).parent


def close_lines(shape: dict) -> set[tuple]:
    """The texts of a sample with a line that ends close to the edge, with the kind of each."""
    paths: list[tuple] = []
    for kind in shape["kinds"]:
        paths.append((*(() if kind["parent"] is None else paths[kind["parent"]]), kind["label"]))
    return {(shape["frame"], paths[kind], text) for kind, text in shape["close"]}


def merged(shapes: list[dict]) -> list[dict]:
    """One shape for all with the same style sheets and options: all of their kinds, orders and
    crossings, and the largest of their numbers."""
    frames: dict[str, dict] = {}
    for shape in shapes:
        whole = frames.setdefault(
            shape["frame"],
            {
                "kinds": {},
                "order": set(),
                "runs": {},
                "texts": {},
                "pages": 0,
                "crossing": set(),
                "close": set(),
            },
        )
        same: list[int] = []
        for kind in shape["kinds"]:
            parent = None if kind["parent"] is None else same[kind["parent"]]
            same.append(whole["kinds"].setdefault((parent, kind["label"]), len(whole["kinds"])))

        def there(kind: int, same=same) -> int:
            return kind if kind < 0 else same[kind]

        whole["order"] |= {tuple(map(there, one)) for one in shape["order"]}
        whole["crossing"] |= {same[kind] for kind in shape["crossing"]}
        whole["close"] |= {(same[kind], text) for kind, text in shape["close"]}
        whole["pages"] = max(whole["pages"], shape["pages"])
        for kind, run in shape["runs"].items():
            at = same[int(kind)]
            whole["runs"][at] = max(run, whole["runs"].get(at, 0))
        for kind, texts in shape["texts"].items():
            known = whole["texts"].setdefault(same[int(kind)], {"word": 0, "length": 0, "scripts": set()})
            known["word"] = max(known["word"], texts["word"])
            known["length"] = max(known["length"], texts["length"])
            known["scripts"] |= set(texts["scripts"])
    return [
        {
            "frame": frame,
            "kinds": [{"parent": parent, "label": label} for parent, label in whole["kinds"]],
            "order": sorted(whole["order"]),
            "runs": {str(kind): run for kind, run in sorted(whole["runs"].items())},
            "texts": {
                str(kind): texts | {"scripts": sorted(texts["scripts"])}
                for kind, texts in sorted(whole["texts"].items())
            },
            "pages": whole["pages"],
            "crossing": sorted(whole["crossing"]),
            "close": sorted(whole["close"]),
        }
        for frame, whole in sorted(frames.items())
    ]


def look(job) -> tuple[str, list[str]]:
    name, reference, made = job
    return name, compare.problems(compare.compare(reference.read_bytes(), made.read_bytes()))


def combined(paths) -> str:
    """One hash of the names and contents of files."""
    sums = "".join(
        f"{path.name} {compare.digest(path)}\n" for path in sorted(paths, key=lambda one: one.name)
    )
    return hashlib.sha256(sums.encode()).hexdigest()


def lasting(file: dict) -> dict:
    """What a file says, without the hashes that no second run gives again."""
    proof = {name: value for name, value in file["proof"].items() if name not in ("references", "pdfs")}
    return file | {"proof": proof}


def first_difference(had, has, at: str = "") -> str:
    """Where two parts of a file first differ, as a path and both values."""
    if isinstance(had, dict) and isinstance(has, dict):
        for key in sorted(set(had) | set(has), key=str):
            if key not in had or key not in has:
                return f"{at}/{key}: only in {'the file' if key in had else 'this run'}"
            if found := first_difference(had[key], has[key], f"{at}/{key}"):
                return found
        return ""
    if isinstance(had, list) and isinstance(has, list):
        for number, (one, other) in enumerate(zip(had, has)):
            if found := first_difference(one, other, f"{at}/{number}"):
                return found
        return "" if len(had) == len(has) else f"{at}: {len(had)} items in the file, {len(has)} now"
    return "" if had == has else f"{at or '/'}: file {json.dumps(had)[:120]}, now {json.dumps(has)[:120]}"


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("samples", type=Path)
    parser.add_argument("file", type=Path)
    parser.add_argument("--work", type=Path, default=HERE / "out/prove")
    parser.add_argument("--references", type=Path, help="those of renew.sh, instead of making them")
    parser.add_argument("--pdf-maker", type=Path, default=HERE.parent / "target/release/pdf-maker")
    parser.add_argument("--image", default="")
    parser.add_argument("--jobs", type=int, default=6)
    parser.add_argument("--check", action="store_true")
    arguments = parser.parse_args()
    samples, made = arguments.samples, arguments.work / "made"
    references = arguments.references or arguments.work / "references"
    made.mkdir(parents=True, exist_ok=True)
    for old in made.iterdir():
        old.unlink()

    if not arguments.references:
        subprocess.run(["sh", HERE / "renew.sh", arguments.image, samples, references], check=True)
    if old := compare.stale(samples, references):
        sys.exit(f"these are not the files that renew.sh recorded: {', '.join(old[:10])}")
    subprocess.run([arguments.pdf_maker, "prove", samples, made], check=True)
    documents = json.loads((made / "keys.json").read_text())
    drawn = {name: one["shape"] for name, one in documents.items() if not one["failure"]}

    jobs = [(name, references / f"{name}.pdf", made / f"{name}.pdf") for name in drawn]
    with ProcessPoolExecutor(arguments.jobs) as pool:
        wrong = {name: found for name, found in pool.map(look, jobs, chunksize=4) if found}
    refused = {name: one["failure"] for name, one in documents.items() if one["failure"]}
    # A line that ends close to the edge may end elsewhere. A text with one does so each time that it
    # has the same width and style, so those of samples that are right are not to blame. If others are
    # left, no document with them is drawn, and the sample says nothing about the template.
    right = set().union(*(close_lines(shape) for name, shape in drawn.items() if name not in wrong))
    for name in list(wrong):
        if close_lines(drawn[name]) - right:
            del drawn[name]
            refused[name] = [
                {
                    "code": "line_end",
                    "detail": f"differs: {'; '.join(wrong.pop(name))[:200]}",
                }
            ]
    (arguments.work / "result.json").write_text(
        json.dumps(
            {"drawn": sorted(drawn), "refused": refused, "different": wrong},
            indent=1,
            ensure_ascii=False,
        )
    )
    for name, found in wrong.items():
        print(f"DIFFERENT {name}: {'; '.join(found)}")
    reasons: Counter = Counter()
    for failure in refused.values():
        said = (
            [failure] if isinstance(failure, str) else [f"{one['code']}: {one['detail']}" for one in failure]
        )
        reasons.update(said)
    for reason, count in reasons.most_common(40):
        print(f"REFUSED {count} {reason}")
    print(
        f"{len(documents)} samples: {len(drawn)} drawn, {len(wrong)} of them different, {len(refused)} refused"
    )
    if wrong or not drawn:
        print("No template file: every sample that is drawn must look as in Chromium.")
        return 1

    origin = json.loads((references / "origin.json").read_text())
    inputs = [path for path in samples.iterdir() if path.suffix in (".html", ".md", ".json")]
    file = {
        "engine": (made / "engine").read_text(),
        "proof": {
            "samples": len(documents),
            "drawn": len(drawn),
            "inputs": combined(inputs),
            "references": combined(references.glob("*.pdf")),
            "pdfs": combined(made.glob("*.pdf")),
            "chromium": origin["digest"],
            "comparison": combined([HERE / "compare.py", HERE / "prove.py", HERE / "requirements.txt"]),
        },
        "shapes": merged(list(drawn.values())),
    }
    text = json.dumps(file, separators=(",", ":"), ensure_ascii=False) + "\n"
    if arguments.check:
        # Each run of Chromium writes its own date, and a machine may round the last digit its way.
        committed = json.loads(arguments.file.read_text()) if arguments.file.exists() else {}
        found = first_difference(lasting(committed) if committed else {}, lasting(json.loads(text)))
        if found:
            print(f"{arguments.file} is not what these samples prove: {found}")
            (arguments.work / "proven.json").write_text(text)
            print(f"what they prove is in {arguments.work / 'proven.json'}")
            return 1
        print(f"{arguments.file} is as proven")
        return 0
    arguments.file.write_text(text)
    print(f"wrote {arguments.file}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
