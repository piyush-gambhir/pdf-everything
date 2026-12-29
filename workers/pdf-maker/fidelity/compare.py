#!/usr/bin/env python3
"""Compares the PDFs of pdf-maker with those of Chromium, page by page.

    compare.py URL [--designs DIR] [--references DIR] [--out DIR] [--only TEXT]

URL is a running pdf-maker. Every design (`NAME.html` or `NAME.md`, with the request's options in
`NAME.json` if it has any) is rendered through the HTTP API and compared with `NAME.pdf` among the
references, which `renew.sh` makes with the Chromium worker. Both PDFs are read and drawn by PDFium.
Any difference over a limit fails the run. `limits.json` beside the designs may set other limits for
one design, each with its reason.
"""

import argparse
import ctypes
import json
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

import numpy as np
import pypdfium2 as pdfium
import pypdfium2.raw as pdfium_c
from PIL import Image, ImageFilter

# How far apart the two may be, for every design that has no limits of its own.
LIMITS = {
    # Words that only one of the two has.
    "words": 0,
    # The furthest that a word may move, in points (1/72 inch).
    "moved": 1.0,
    # Pixels that look different, in percent of a page, on the page with the most.
    "visible": 0.1,
    # The same with every faint difference counted, such as a hairline that one of the two lacks.
    "faint": 1.0,
}
DPI = 96
BLUR = 1.5
# How far a color channel (0 to 255) must differ after the blur to count as visible.
VISIBLE = 40
FAINT = 10
# A letter further away than this, in points, is another one.
LOST = 20
# Characters without a shape of their own, which only one of the two may write down.
IGNORED = "\u00ad\ufffe\u200b\u200c\u200d\u200e\u200f\ufe0e\ufe0f"


def words(page) -> list[list[tuple[str, float, float]]]:
    """The letters of a page with the start of each on its baseline, in points from the top left.

    They are grouped into words by where they stand and read from left to right whatever their
    script: the order of the text in a PDF and the spaces in it are each engine's own.
    """
    height = page.get_height()
    text = page.get_textpage()
    letters = []
    x, y = ctypes.c_double(), ctypes.c_double()
    for index in range(text.count_chars()):
        character = text.get_text_range(index, 1)
        if not character or character.isspace() or character in IGNORED:
            continue
        pdfium_c.FPDFText_GetCharOrigin(text, index, x, y)
        _, bottom, right, top = text.get_charbox(index)
        baseline = height - y.value
        letters.append((round(baseline), x.value, character, right, top - bottom, baseline))
    letters.sort()
    found: list[list[tuple[str, float, float]]] = []
    row, end, size = None, 0.0, 0.0
    for line, left, character, right, tall, baseline in letters:
        if row is None or line - row > 1 or left - end > max(0.2 * max(size, tall), 1) or left < end - 50:
            found.append([])
            end, size = left, 0.0
        found[-1].append((character, left, baseline))
        row, end, size = line, max(end, right), max(size, tall)
    return found


def match(reference, candidate) -> tuple[list[str], list[str], float]:
    """Pairs equal letters, the nearest first. Returns the words with a letter that has no partner,
    on either side, and the longest distance of a pair."""

    def by_letter(page):
        places: dict[str, list] = {}
        for number, word in enumerate(page):
            for letter, x, y in word:
                places.setdefault(letter, []).append((x, y, number))
        return places

    ours, theirs = by_letter(reference), by_letter(candidate)
    lost, extra, furthest = set(), set(), 0.0
    for letter in ours.keys() | theirs.keys():
        first, second = ours.get(letter, []), theirs.get(letter, [])
        a = np.array([spot[:2] for spot in first]).reshape(-1, 1, 2)
        b = np.array([spot[:2] for spot in second]).reshape(1, -1, 2)
        apart = np.abs(a - b).max(axis=2)
        left, right = set(range(len(first))), set(range(len(second)))
        for flat in np.argsort(apart, axis=None, kind="stable"):
            i, j = divmod(int(flat), max(len(second), 1))
            if apart[i, j] > LOST:
                break
            if i in left and j in right:
                left.remove(i)
                right.remove(j)
                furthest = max(furthest, float(apart[i, j]))
                if not left or not right:
                    break
        lost |= {first[i][2] for i in left}
        extra |= {second[j][2] for j in right}

    def spell(page, numbers):
        return ["".join(letter for letter, _, _ in page[number]) for number in sorted(numbers)]

    return spell(reference, lost), spell(candidate, extra), furthest


def picture(page, size=None) -> Image.Image:
    image = page.render(scale=DPI / 72, may_draw_forms=True).to_pil().convert("RGB")
    return image.resize(size) if size and image.size != size else image


def visible(first: Image.Image, second: Image.Image) -> tuple[float, float, np.ndarray]:
    soft = [
        np.asarray(image.filter(ImageFilter.GaussianBlur(BLUR)), dtype=np.int16)
        for image in (first, second)
    ]
    apart = np.abs(soft[0] - soft[1]).max(axis=2)
    return float((apart > VISIBLE).mean() * 100), float((apart > FAINT).mean() * 100), apart > FAINT


def side_by_side(first, second, different, path: Path) -> None:
    marked = np.asarray(second).copy()
    marked[different] = (255, 0, 120)
    sheet = Image.new("RGB", (first.width * 3 + 20, first.height), "gray")
    for place, image in enumerate((first, second, Image.fromarray(marked))):
        sheet.paste(image, (place * (first.width + 10), 0))
    sheet.save(path)


def compare(reference: bytes, candidate: bytes, name: str, out: Path) -> dict:
    first, second = pdfium.PdfDocument(reference), pdfium.PdfDocument(candidate)
    result = {
        "name": name,
        "pages": [len(first), len(second)],
        "size": 0.0,
        "missing": [],
        "added": [],
        "moved": 0.0,
        "visible": [],
        "faint": [],
    }
    for number in range(min(len(first), len(second))):
        a, b = first[number], second[number]
        result["size"] = max(
            result["size"],
            abs(a.get_width() - b.get_width()),
            abs(a.get_height() - b.get_height()),
        )
        missing, added, moved = match(words(a), words(b))
        result["missing"] += missing
        result["added"] += added
        result["moved"] = max(result["moved"], round(moved, 2))
        left = picture(a)
        right = picture(b, left.size)
        share, faint, different = visible(left, right)
        result["visible"].append(round(share, 3))
        result["faint"].append(round(faint, 3))
        side_by_side(left, right, different, out / f"{name}-{number + 1}.png")
    return result


def problems(result: dict, limits: dict) -> list[str]:
    found = []
    if result["pages"][0] != result["pages"][1]:
        found.append(f"{result['pages'][1]} pages, not {result['pages'][0]}")
    if result["size"] > 1:
        found.append(f"a page size differs by {result['size']:.1f} pt")
    words_apart = max(len(result["missing"]), len(result["added"]))
    if words_apart > limits["words"]:
        examples = ", ".join((result["missing"] + result["added"])[:6])
        found.append(f"{words_apart} words differ ({examples})")
    if result["moved"] > limits["moved"]:
        found.append(f"a word is {result['moved']} pt away")
    if max(result["visible"], default=0) > limits["visible"]:
        found.append(f"{max(result['visible'])}% of a page looks different")
    if max(result["faint"], default=0) > limits["faint"]:
        found.append(f"{max(result['faint'])}% of a page looks slightly different")
    return found


def render(url: str, design: Path) -> tuple[bytes, str, float]:
    options = design.with_suffix(".json")
    kind = "markdown" if design.suffix == ".md" else "html"
    body = {kind: design.read_text()}
    if options.exists():
        body["options"] = json.loads(options.read_text())
    request = urllib.request.Request(
        f"{url}/v1/render/{kind}",
        json.dumps(body).encode(),
        {"content-type": "application/json"},
    )
    began = time.perf_counter()
    with urllib.request.urlopen(request) as response:
        return response.read(), response.headers.get("x-pdf-warnings", ""), time.perf_counter() - began


def main() -> int:
    here = Path(__file__).parent
    parser = argparse.ArgumentParser()
    parser.add_argument("url")
    parser.add_argument("--designs", type=Path, default=here / "designs")
    parser.add_argument("--references", type=Path, default=here / "references")
    parser.add_argument("--out", type=Path, default=here / "out")
    parser.add_argument("--only", default="")
    arguments = parser.parse_args()
    arguments.out.mkdir(parents=True, exist_ok=True)
    own = arguments.designs / "limits.json"
    own_limits = json.loads(own.read_text()) if own.exists() else {}

    designs = sorted(
        path
        for path in arguments.designs.iterdir()
        if path.suffix in (".html", ".md") and arguments.only in path.name
    )
    if not designs:
        sys.exit("no designs")
    results, failed = [], 0
    for design in designs:
        name = design.stem
        limits = LIMITS | {
            key: value for key, value in own_limits.get(name, {}).items() if key != "reason"
        }
        reference = (arguments.references / f"{name}.pdf").read_bytes()
        try:
            candidate, warnings, seconds = render(arguments.url.rstrip("/"), design)
        except urllib.error.HTTPError as error:
            answer = error.read().decode()[:300]
            results.append({"name": name, "problems": [answer]})
            print(f"FAIL {name:44} {error.code} {answer}")
            failed += 1
            continue
        (arguments.out / f"{name}.pdf").write_bytes(candidate)
        result = compare(reference, candidate, name, arguments.out)
        result |= {"warnings": warnings, "ms": round(seconds * 1000, 1)}
        result["problems"] = problems(result, limits)
        failed += bool(result["problems"])
        results.append(result)
        print(
            f"{'FAIL' if result['problems'] else 'ok  '} {name:44} pages {result['pages'][0]}/{result['pages'][1]}"
            f" words -{len(result['missing'])}+{len(result['added'])} moved {result['moved']}pt"
            f" visible {max(result['visible'], default=0)}% faint {max(result['faint'], default=0)}%"
            + "".join(f"\n       {problem}" for problem in result["problems"])
        )
    (arguments.out / "results.json").write_text(json.dumps(results, indent=1, ensure_ascii=False))
    print(f"{len(results) - failed} of {len(results)} designs are within the limits")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
