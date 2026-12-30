#!/usr/bin/env python3
"""Finds out what pdf-maker shows as Chromium does.

    accept.py judge SAMPLES MADE REFERENCES     compare every sample, and write MADE/judged.json
    accept.py build SAMPLES MADE DESIGNS        put those that look the same into DESIGNS/accept-*
    accept.py list DESIGNS MADE REFERENCES      write src/render/accepted.txt

SAMPLES come from `samples.py`, MADE from `pdf-maker try`, and REFERENCES from `renew.sh`. A key is
accepted when a design that holds it looks the same in both. A sample that does not, although all of
its keys are accepted, is a conflict: a key says too little. Then `judge` and `list` fail.
"""

import json
import re
import sys
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import compare

HERE = Path(__file__).parent
ACCEPTED = HERE.parent / "src/render/accepted.txt"
# Not accepted although a sample with them looks the same: another one does not. A pattern each.
DOUBTED = {
    r"row opacity <part>": "The letters of a row are blended one by one, not as a group.",
    r"text U\+2026 in (?!open sans|manrope).*": "Chromium raises the dots where no letter is near.",
    r"text latin extended in (?!open sans|embedded|freesans).*": "Chromium builds some letters from two fonts.",
    r"rule in item first": "The number of an item stands elsewhere when the item starts with a line break.",
    r".*U\+20B9.* in serif.*": "The sign is a pixel wider.",
    r"\S+ word-spacing .*": "The check of line ends sets it.",
    r"many signs in one line": "It does not say which.",
    r"(block|inline|image|table|list|item|::\w+) display (table-row|table-cell|contents|list-item)": (
        "Parts of tables and lists outside of them break over pages in another way."
    ),
    r"row display (?!none|table-(header|footer)-group).*": "A row that is no row breaks over pages in another way.",
    r"row (page-)?break-(before|after) (?!auto).*": "Chromium ends the page elsewhere.",
    r"(cell|table) (padding|margin)(-\w+)? <percent>": "Chromium rounds it each time.",
    r"\S+ align-content .*": "Its lines are put on the next page in another way.",
    r"\S+ text-decoration(-style)? (wavy|dotted)": "The dots and waves have another rhythm.",
    r"list in item first.*": "The marker of the outer item is lost.",
    r"cell border in table with border attribute": "Chromium leaves some of its lines out.",
    r"\S+ font(-variant(-caps)?)? small-caps": "Its text cannot be read back from the PDF for certain.",
    r"text greek in (?!open sans|embedded|freesans).*": "Chromium builds some letters from two fonts.",
    r"text (thai|U\+2764) in serif.*": "Its width depends on the text around it.",
}
# About as many samples as fill twenty pages.
STACK = 150


def trusted(keys) -> set[str]:
    return {
        key for key in keys if "unknown" not in key and not any(re.fullmatch(doubt, key) for doubt in DOUBTED)
    }


def look(job) -> tuple[str, list[str]]:
    name, made, reference, limits = job
    if not made.exists() or not reference.exists():
        return name, ["no PDF"]
    result = compare.compare(reference.read_bytes(), made.read_bytes(), limits=limits)
    return name, compare.problems(result, limits)


def judged(made: Path, references: Path, expected: dict, before: Path | None = None) -> dict[str, dict]:
    """The keys of every document, and what is wrong with it. A PDF that `before` knows keeps its answer."""
    known = json.loads((made / "keys.json").read_text())
    old = json.loads(before.read_text()) if before and before.exists() else {}
    files = {name: compare.digest(made / f"{name}.pdf") for name, one in known.items() if not one["failure"]}
    found = {
        name: old[name]["problems"] for name, file in files.items() if old.get(name, {}).get("file") == file
    }
    jobs = [
        (name, made / f"{name}.pdf", references / f"{name}.pdf", expected.get(name, {}).get("limits"))
        for name, one in known.items()
        if not one["failure"] and name not in found
    ]
    with ProcessPoolExecutor(6) as pool:
        found |= dict(pool.map(look, jobs, chunksize=10))
    return {
        name: {
            "file": files.get(name),
            "keys": one["keys"],
            "problems": [one["failure"]] if one["failure"] else found[name],
        }
        for name, one in known.items()
    }


def conflicts(results: dict[str, dict], keys: set[str], names: dict[str, str]) -> int:
    """Samples that look different although nothing in them is refused."""
    count = 0
    for name, one in results.items():
        # What the check of the finished PDF refuses is refused for users too.
        refused = one["problems"] and one["problems"][0].startswith("NeedsBrowser")
        if one["problems"] and not refused and set(one["keys"]) <= keys:
            count += 1
            print(f"CONFLICT {name} {names.get(name, '')}: {one['problems']}")
    return count


def build(samples: Path, results: dict[str, dict], names: dict[str, str], designs: Path) -> None:
    good = {
        name: set(one["keys"])
        for name, one in results.items()
        if not one["problems"] and len(trusted(one["keys"])) == len(one["keys"])
    }
    left = set().union(*good.values())
    # Each key once more, the samples with the most new ones first.
    chosen = []
    counts = Counter(key for keys in good.values() for key in keys)
    for name in sorted(
        good, key=lambda name: (min((counts[key] for key in good[name]), default=0), names[name])
    ):
        if good[name] & left:
            left -= good[name]
            chosen.append(name)
    stacked, alone = [], []
    for name in chosen:
        html = (samples / f"{name}.html").read_text()
        options = json.loads((samples / f"{name}.json").read_text())
        found = re.search(r"sans-serif\}(.*?)</style></head><body>(.*)</body></html>$", html, re.S)
        css, body = found.groups() if found else ("", "")
        own = f"n{len(stacked)}"
        generated = re.fullmatch(r"\.t(::\w+\{.*\})", css, re.S)
        simple = (
            found
            and options == {"preferCssPageSize": True}
            and html.startswith(
                '<!doctype html><html lang="en"><head><meta charset="utf-8"><title>Sample</title><style>'
            )
            and (not css or generated)
            and not re.search(
                r"position:|transform:|margin[^;>]*:-|float:|id=|align=\"(left|right)\"|<script|https://"
                # Goes over the line before it, or lies edge to edge with the image after it.
                r"|<span style=\"padding|display:(flex|grid)[^>]*><img",
                css + body,
            )
        )
        if simple:
            if generated:
                css, body = f".{own}{generated[1]}", body.replace('class="t"', f'class="{own}"')
            stacked.append((css, f"<div>{body}</div>"))
        else:
            alone.append(name)
    # Borders by attribute and by style in one document are doubted.
    kinds: tuple[list, list] = [], []
    for one in stacked:
        kinds['<table border="' in one[1]].append(one)
    parts = [kind[at : at + STACK] for kind in kinds for at in range(0, len(kind), STACK)]
    for old in designs.glob("accept-*"):
        old.unlink()
    for number, part in enumerate(parts, 1):
        page = (
            '<!doctype html>\n<html lang="en"><head><meta charset="utf-8"><title>Accepted</title><style>\n'
            'body{margin:20px;font:14px/1.5 "Open Sans",sans-serif}\n'
            + "div.p{break-before:page}\n"
            + "".join(f"{css}\n" for css, _ in part if css)
            + "</style></head><body>\n"
            + "\n".join(
                # A page of their own for a few, so that none stands where a page is just full.
                body.replace("<div>", '<div class="p">', 1) if place and place % 8 == 0 else body
                for place, (_, body) in enumerate(part)
            )
            + "\n</body></html>\n"
        )
        (designs / f"accept-{number:02}.html").write_text(page)
        (designs / f"accept-{number:02}.json").write_text('{"preferCssPageSize": true}\n')
    for name in alone:
        slug = re.sub(r"[^a-z0-9]+", "-", names[name].lower()).strip("-")[:48].strip("-")
        for end in ("html", "json"):
            (designs / f"accept-{slug}-{name[:4]}.{end}").write_text((samples / f"{name}.{end}").read_text())
    print(f"{len(good)} of {len(results)} samples look the same; {len(stacked)} stacked, {len(alone)} alone")


def main() -> int:
    what, first, made, third = sys.argv[1], *map(Path, sys.argv[2:5])
    if what == "list":
        if old := compare.stale(first, third):
            sys.exit(f"these are not the files that renew.sh recorded: {', '.join(old[:10])}")
        expected = json.loads((first / "expected.json").read_text())
        results = judged(made, third, expected)
        wrong = {
            name: one["problems"]
            for name, one in results.items()
            if one["problems"] and "refused" not in expected.get(name, {})
        }
        for name, problems in wrong.items():
            print(f"FAIL {name}: {problems}")
        if wrong:
            print("accepted.txt stays as it was")
            return 1
        keys = set().union(
            *(
                one["keys"]
                for name, one in results.items()
                if not one["problems"] and "refused" not in expected.get(name, {})
            )
        )
        keys = trusted(keys)
        ACCEPTED.write_text("".join(f"{key}\n" for key in sorted(keys)))
        print(f"{len(keys)} keys are accepted")
        return 0
    names = json.loads((first / "names.jsn").read_text())
    if what == "judge":
        results = judged(made, third, {}, made / "judged.json")
        (made / "judged.json").write_text(json.dumps(results, ensure_ascii=False))
        good = [set(one["keys"]) for one in results.values() if not one["problems"]]
        for name, one in results.items():
            if one["problems"]:
                print(f"{name} {names.get(name, '')}: {one['problems']}")
        return bool(conflicts(results, trusted(set().union(*good)), names))
    build(first, json.loads((made / "judged.json").read_text()), names, third)
    return 0


if __name__ == "__main__":
    sys.exit(main())
