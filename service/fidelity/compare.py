#!/usr/bin/env python3
"""Compares the PDFs of pdf-maker with those of Chromium, letter by letter and page by page.

    compare.py URL [--designs DIR] [--references DIR] [--out DIR] [--only TEXT]

URL is a running pdf-maker without a browser worker. Every design (`NAME.html` or `NAME.md`, with the
request's options in `NAME.json`) is rendered through the HTTP API and compared with `NAME.pdf`
among the references, which `renew.sh` makes with the Chromium worker. Both PDFs are read and drawn
by PDFium. `expected.json` beside the designs names those that must be refused, the warnings a
design must have, and limits of its own with their reason. Any other result fails the run.
"""

import argparse
import ctypes
import hashlib
import json
import sys
import time
import urllib.error
import urllib.request
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

import numpy as np
import pypdfium2 as pdfium
import pypdfium2.raw as pdfium_c
import zxingcpp
from PIL import Image, ImageFilter

LIMITS = {
    # Words with a letter that only one of the two has, or that looks different there.
    "words": 0,
    # The furthest that a letter may move down or up, in points (1/72 inch): a CSS pixel is 0.75.
    "moved": 1.0,
    # The same to the side. The engine rounds a font size to 1/64 of a pixel, so that a long line
    # ends up to a CSS pixel earlier.
    "aside": 0.75,
    # How much of the ink of one letter may differ, as a share of all its ink.
    "letter": 0.3,
    # The same for a dot, a dash or a letter of one thin line: its smoothed edge is most of it.
    "thin": 0.5,
    # The same for each image.
    "image": 0.25,
    # The share of a square of six points that looks different, wherever on the page: a bullet, a
    # tick or a short line is too small to be seen in the numbers below.
    "spot": 0.25,
    # Pixels that look different, in percent of a page, on the page with the most.
    "visible": 0.15,
    # The same with every faint difference counted.
    "faint": 1.5,
}
SCALE = 3.0  # 216 dpi
BLUR = 2.4
VISIBLE = 40
FAINT = 10
# A letter not wider or not higher than this, in points, is thin.
THIN = 3
# A letter further away than this, in points, is another one.
LOST = 20
# Characters without a shape of their own, which only one of the two may write down.
IGNORED = "\u00ad\ufffe\u200b\u200c\u200d\u200e\u200f\ufe0e\ufe0f"


class Page:
    """A page as drawn, its letters with their places, and its images."""

    def __init__(self, page):
        self.width, self.height = page.get_size()
        self.image = page.render(scale=SCALE, may_draw_forms=True).to_pil().convert("RGB")
        self.soft = np.asarray(self.image.filter(ImageFilter.GaussianBlur(BLUR)), dtype=np.int16)
        self.letters = self._letters(page)
        self.images = [
            tuple(item.get_bounds())
            for item in page.get_objects(filter=[pdfium_c.FPDF_PAGEOBJ_IMAGE], max_depth=8)
        ]

    def _letters(self, page) -> list[tuple[str, float, float, tuple]]:
        """Every letter with its origin and its box, from the top left in points."""
        text = page.get_textpage()
        found = []
        x, y = ctypes.c_double(), ctypes.c_double()
        high = 0
        for index in range(text.count_chars()):
            code = pdfium_c.FPDFText_GetUnicode(text, index)
            # A character outside the basic plane comes in two halves.
            if 0xD800 <= code <= 0xDBFF:
                high = code
                continue
            if 0xDC00 <= code <= 0xDFFF:
                code = 0x10000 + ((high - 0xD800) << 10) + (code - 0xDC00) if high else 0xFFFD
            high = 0
            character = chr(code)
            if not code or character.isspace() or character in IGNORED:
                continue
            pdfium_c.FPDFText_GetCharOrigin(text, index, x, y)
            left, bottom, right, top = text.get_charbox(index)
            box = (left, self.height - top, right, self.height - bottom)
            at = (x.value, self.height - y.value)
            # PDFium gives a wrong origin for a letter that shares its glyph in a group.
            if not box[0] - LOST < at[0] < box[2] + LOST or not box[1] - LOST < at[1] < box[3] + LOST:
                at = (box[0], box[3])
            found.append((character, *at, box))
        return found

    def words(self) -> list[list[tuple]]:
        """The letters grouped by where they stand, read from left to right whatever their script."""
        found: list[list[tuple]] = []
        row, end, size = None, 0.0, 0.0
        for letter in sorted(self.letters, key=lambda one: (round(one[2]), one[1], one[0])):
            _, x, y, (_, top, right, bottom) = letter
            tall = bottom - top
            if row is None or round(y) - row > 1 or x - end > max(0.2 * max(size, tall), 1) or x < end - 50:
                found.append([])
                end, size = x, 0.0
            found[-1].append(letter)
            row, end, size = round(y), max(end, right), max(size, tall)
        return found

    def crop(self, box, shift=(0.0, 0.0), pad=1.0) -> np.ndarray:
        left, top, right, bottom = box
        x0 = int(round((left + shift[0] - pad) * SCALE))
        y0 = int(round((top + shift[1] - pad) * SCALE))
        w = max(int(round((right - left + 2 * pad) * SCALE)), 1)
        h = max(int(round((bottom - top + 2 * pad) * SCALE)), 1)
        out = np.full((h, w, 3), 255, dtype=np.int16)
        ys, xs = max(y0, 0), max(x0, 0)
        part = self.soft[ys : max(y0 + h, 0), xs : max(x0 + w, 0)]
        out[ys - y0 : ys - y0 + part.shape[0], xs - x0 : xs - x0 + part.shape[1]] = part
        return out


def ink(crop: np.ndarray) -> np.ndarray:
    """How far each pixel is from the color around the thing in the middle."""
    edge = np.concatenate([crop[0], crop[-1], crop[:, 0], crop[:, -1]])
    ground = np.median(edge, axis=0)
    return np.abs(crop - ground).max(axis=2)


def differs(first: Page, second: Page, box, shift) -> float:
    """The share of the ink inside a box that is not the same on the other page."""
    a = first.crop(box)
    ours = float(ink(a).sum())
    least = 1.0
    # A letter may stand half a pixel away on either side.
    for x in (0, -1, 1):
        for y in (0, -1, 1):
            b = second.crop(box, (shift[0] + x / SCALE, shift[1] + y / SCALE))
            amount = max(ours, float(ink(b).sum()))
            if amount < 60:
                # Neither shows anything there.
                return 0.0
            least = min(least, float(np.abs(a - b).max(axis=2).sum()) / amount)
            if least < 0.25:
                return least
    return least


def is_thin(box) -> bool:
    return min(box[2] - box[0], box[3] - box[1]) < THIN


def is_joined(letter: str) -> bool:
    """A letter of the scripts of India. Several of them share a shape, and a PDF gives them in
    the order of that shape's parts or more than once, each writer in its own way."""
    return 0x0900 <= ord(letter) <= 0x0DFF


def joined(first: Page, second: Page, limits: dict) -> tuple[list[str], float, float, float]:
    """The words of such scripts on the first page that the other one does not show in the same
    place, whatever its text says, with how far they are and their most different letter."""
    unlike, moved, aside, worst = [], 0.0, 0.0, 0.0
    steps = [0.0, -1 / SCALE, 1 / SCALE, -2 / SCALE, 2 / SCALE]
    for word in first.words():
        letters = [one for one in word if is_joined(one[0])]
        if not letters:
            continue
        boxes = np.array([one[3] for one in letters])
        whole = (*boxes[:, :2].min(axis=0), *boxes[:, 2:].max(axis=0))
        shift = min(
            ((x, y) for x in steps for y in steps),
            key=lambda shift: differs(first, second, whole, shift),
        )
        share = max(
            differs(first, second, one[3], shift)
            * (limits["letter"] / limits["thin"] if is_thin(one[3]) else 1)
            for one in letters
        )
        worst = max(worst, share)
        if share > limits["letter"]:
            unlike.append("".join(one[0] for one in word))
        else:
            aside = max(aside, abs(shift[0]))
            moved = max(moved, abs(shift[0]), abs(shift[1]))
    return unlike, moved, aside, worst


def match(first: Page, second: Page, limits: dict) -> dict:
    """Pairs equal letters, the nearest first, and looks at each pair."""

    def by_letter(page: Page):
        places: dict[str, list] = {}
        for number, word in enumerate(page.words()):
            for letter, x, y, box in word:
                if is_joined(letter):
                    continue
                places.setdefault(letter, []).append((x, y, number, box))
        return places

    ours, theirs = by_letter(first), by_letter(second)
    lost, extra, unlike, furthest, aside, worst = set(), set(), set(), 0.0, 0.0, 0.0
    for letter in ours.keys() | theirs.keys():
        a, b = ours.get(letter, []), theirs.get(letter, [])
        apart = np.abs(
            np.array([spot[:2] for spot in a]).reshape(-1, 1, 2)
            - np.array([spot[:2] for spot in b]).reshape(1, -1, 2)
        ).max(axis=2)
        left, right = set(range(len(a))), set(range(len(b)))
        for flat in np.argsort(apart, axis=None, kind="stable"):
            i, j = divmod(int(flat), max(len(b), 1))
            if apart[i, j] > LOST or not left or not right:
                break
            if i in left and j in right:
                left.remove(i)
                right.remove(j)
                furthest = max(furthest, float(apart[i, j]))
                aside = max(aside, abs(b[j][0] - a[i][0]))
                shift = (b[j][0] - a[i][0], b[j][1] - a[i][1])
                share = differs(first, second, a[i][3], shift)
                share *= limits["letter"] / limits["thin"] if is_thin(a[i][3]) else 1
                worst = max(worst, share)
                if share > limits["letter"]:
                    unlike.add(a[i][2])
        lost |= {a[i][2] for i in left}
        extra |= {b[j][2] for j in right}

    def spell(page: Page, numbers):
        words = page.words()
        return ["".join(one[0] for one in words[number]) for number in sorted(numbers)]

    there, back = joined(first, second, limits), joined(second, first, limits)
    return {
        "missing": spell(first, lost),
        "added": spell(second, extra),
        "unlike": spell(first, unlike) + there[0] + back[0],
        "moved": round(max(furthest, there[1], back[1]), 2),
        "aside": round(max(aside, there[2], back[2]), 2),
        "letter": round(max(worst, there[3], back[3]), 2),
    }


def images(first: Page, second: Page) -> float:
    """The largest share of an image of the reference that is not the same."""
    worst = 0.0
    for left, bottom, right, top in first.images:
        box = (left, first.height - top, right, first.height - bottom)
        # A tenth of a pixel is not worth a look, nor is an image over the whole page.
        if (right - left) * (top - bottom) < 1:
            continue
        worst = max(worst, differs(first, second, box, (0.0, 0.0)))
    return round(worst, 3)


def codes(page: Page) -> list[str]:
    """What the bar and QR codes of a page say. A few wrong modules are little ink, but another code."""
    kinds = "QRCode|DataMatrix|Aztec|PDF417|Code128|EAN13|EAN8|UPCA"
    formats = zxingcpp.barcode_formats_from_str(kinds)
    found = zxingcpp.read_barcodes(np.asarray(page.image.convert("L")), formats=formats)
    return sorted(f"{one.format} {one.text}" for one in found)


def spots(first: Page, second: Page) -> tuple[float, tuple[int, int]]:
    """The square that is least the same, and where it is, in points. It may stand a CSS pixel aside."""
    size = int(6 * SCALE)
    h = min(first.soft.shape[0], second.soft.shape[0]) // size * size
    w = min(first.soft.shape[1], second.soft.shape[1]) // size * size
    apart = np.abs(first.soft[:h, :w] - second.soft[:h, :w]).max(axis=2) > VISIBLE
    share = apart.reshape(h // size, size, w // size, size).mean(axis=(1, 3))
    worst, where = 0.0, (0, 0)
    for row, column in np.argwhere(share > LIMITS["spot"]):
        y, x = row * size, column * size
        ours = first.soft[y : y + size, x : x + size]
        least = float(share[row, column])
        for down in range(-3, 4):
            for aside in range(-3, 4):
                top, left = y + down, x + aside
                theirs = second.soft[max(top, 0) : top + size, max(left, 0) : left + size]
                if theirs.shape == ours.shape:
                    least = min(least, float((np.abs(ours - theirs).max(axis=2) > VISIBLE).mean()))
        if least > worst:
            worst, where = least, (int(x / SCALE), int(y / SCALE))
    return round(worst, 2), where


def side_by_side(first, second, different, path: Path) -> None:
    marked = np.asarray(second).copy()
    marked[different] = (255, 0, 120)
    sheet = Image.new("RGB", (first.width * 3 + 20, first.height), "gray")
    for place, image in enumerate((first, second, Image.fromarray(marked))):
        sheet.paste(image, (place * (first.width + 10), 0))
    sheet.save(path)


def compare(reference: bytes, candidate: bytes, name="", out: Path | None = None, limits=None) -> dict:
    limits = LIMITS | (limits or {})
    first, second = pdfium.PdfDocument(reference), pdfium.PdfDocument(candidate)
    result = {
        "name": name,
        "pages": [len(first), len(second)],
        "size": 0.0,
        "missing": [],
        "added": [],
        "unlike": [],
        "codes": [],
        "moved": 0.0,
        "aside": 0.0,
        "letter": 0.0,
        "image": 0.0,
        "spot": 0.0,
        "visible": [],
        "faint": [],
        "by_page": [],
    }
    for number in range(min(len(first), len(second))):
        a, b = Page(first[number]), Page(second[number])
        size = max(abs(a.width - b.width), abs(a.height - b.height))
        spot, where = spots(a, b)
        found = match(a, b, limits) | {"image": images(a, b), "size": size, "spot": spot, "where": where}
        said = codes(a), codes(b)
        found["codes"] = [] if said[0] == said[1] else [f"page {number + 1}: {said[0]} and {said[1]}"]
        result["size"] = max(result["size"], size)
        for key in ("missing", "added", "unlike", "codes"):
            result[key] += found[key]
        for key in ("moved", "aside", "letter", "image", "spot"):
            result[key] = max(result[key], found[key])
        h, w = min(a.soft.shape[0], b.soft.shape[0]), min(a.soft.shape[1], b.soft.shape[1])
        apart = np.abs(a.soft[:h, :w] - b.soft[:h, :w]).max(axis=2)
        found["visible"] = round(float((apart > VISIBLE).mean() * 100), 3)
        found["faint"] = round(float((apart > FAINT).mean() * 100), 3)
        result["visible"].append(found["visible"])
        result["faint"].append(found["faint"])
        result["by_page"].append(found)
        if out:
            side_by_side(
                a.image.crop((0, 0, w, h)),
                b.image.crop((0, 0, w, h)),
                apart > FAINT,
                out / f"{name}-{number + 1}.png",
            )
    return result


def problems(result: dict, limits=None) -> list[str]:
    limits = LIMITS | (limits or {})
    found = []
    if result["pages"][0] != result["pages"][1]:
        found.append(f"{result['pages'][1]} pages, not {result['pages'][0]}")
    if result["size"] > 1:
        found.append(f"a page size differs by {result['size']:.1f} pt")
    apart = max(len(result["missing"]), len(result["added"]))
    if apart > limits["words"]:
        found.append(f"{apart} words differ ({', '.join((result['missing'] + result['added'])[:6])})")
    if len(result["unlike"]) > limits["words"]:
        found.append(f"{len(result['unlike'])} words look different ({', '.join(result['unlike'][:6])})")
    if result["codes"]:
        found.append(f"a bar code reads differently ({'; '.join(result['codes'])})")
    if result["moved"] > limits["moved"]:
        found.append(f"a letter is {result['moved']} pt away")
    if result["aside"] > limits["aside"]:
        found.append(f"a letter is {result['aside']} pt aside")
    if result["image"] > limits["image"]:
        found.append(f"{result['image'] * 100:.0f}% of an image differs")
    if result["spot"] > limits["spot"]:
        page = max(range(len(result["by_page"])), key=lambda number: result["by_page"][number]["spot"])
        at = result["by_page"][page]["where"]
        found.append(f"{result['spot'] * 100:.0f}% of a spot differs, on page {page + 1} at {at}")
    if max(result["visible"], default=0) > limits["visible"]:
        found.append(f"{max(result['visible'])}% of a page looks different")
    if max(result["faint"], default=0) > limits["faint"]:
        found.append(f"{max(result['faint'])}% of a page looks slightly different")
    return found


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def stale(designs: Path, references: Path) -> list[str]:
    """Designs and references that are not those `renew.sh` recorded."""
    recorded = json.loads((references / "origin.json").read_text())
    found = []
    for path in sorted(designs.iterdir()):
        if path.suffix in (".html", ".md", ".json") and path.name != "expected.json":
            if recorded["files"].get(path.name) != digest(path):
                found.append(path.name)
    for path in sorted(references.glob("*.pdf")):
        if recorded["files"].get(path.name) != digest(path):
            found.append(path.name)
    return found


def render(url: str, design: Path):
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
    while True:
        began = time.perf_counter()
        try:
            with urllib.request.urlopen(request) as response:
                return response.read(), response.headers, time.perf_counter() - began
        except urllib.error.HTTPError as error:
            # The service takes a few at once.
            if error.code != 503:
                raise
            time.sleep(0.05)


def test(url: str, design: Path, references: Path, out: Path, wanted: dict) -> dict:
    """One design through the service, and what is not as expected."""
    name = design.stem
    limits = wanted.get("limits", {})
    try:
        candidate, headers, seconds = render(url, design)
    except urllib.error.HTTPError as error:
        answer = json.loads(error.read())
        reasons = [f"{one['code']}: {one['detail']}" for one in answer.get("reasons", [])]
        right = answer["error"] == "needs_browser" and wanted.get("refused") in reasons
        said = "; ".join(reasons) or str(answer)
        return {"name": name, "refused": reasons, "problems": [] if right else [f"refused: {said[:300]}"]}
    (out / f"{name}.pdf").write_bytes(candidate)
    result = compare((references / f"{name}.pdf").read_bytes(), candidate, name, out, limits)
    result["ms"] = round(seconds * 1000, 1)
    found = problems(result, limits)
    if "refused" in wanted:
        found.append("it should have been refused")
    if headers.get("x-pdf-renderer") != "fagus":
        found.append(f"made by {headers.get('x-pdf-renderer')}")
    if headers.get("x-pdf-warnings", "") != wanted.get("warnings", ""):
        found.append(f"warnings: {headers.get('x-pdf-warnings', 'none')}")
    return result | {"problems": found}


def main() -> int:
    here = Path(__file__).parent
    parser = argparse.ArgumentParser()
    parser.add_argument("url")
    parser.add_argument("--designs", type=Path, default=here / "designs")
    parser.add_argument("--references", type=Path, default=here / "references")
    parser.add_argument("--out", type=Path, default=here / "out")
    parser.add_argument("--only", default="")
    parser.add_argument("--jobs", type=int, default=3)
    arguments = parser.parse_args()
    arguments.out.mkdir(parents=True, exist_ok=True)
    expected = json.loads((arguments.designs / "expected.json").read_text())

    old = stale(arguments.designs, arguments.references)
    for name in old:
        print(f"FAIL {name} is not the file that renew.sh recorded")
    designs = sorted(
        path
        for path in arguments.designs.iterdir()
        if path.suffix in (".html", ".md") and arguments.only in path.name
    )
    if not designs:
        sys.exit("no designs")
    results = []
    with ProcessPoolExecutor(arguments.jobs) as pool:
        waiting = [
            pool.submit(
                test,
                arguments.url.rstrip("/"),
                design,
                arguments.references,
                arguments.out,
                expected.get(design.stem, {}),
            )
            for design in designs
        ]
        for result in (one.result() for one in waiting):
            results.append(result)
            if "refused" in result:
                about = "refused"
            else:
                about = (
                    f"pages {result['pages'][0]}/{result['pages'][1]} moved {result['moved']}pt"
                    f" letter {result['letter']} image {result['image']}"
                    f" visible {max(result['visible'], default=0)}% faint {max(result['faint'], default=0)}%"
                )
            state = "FAIL" if result["problems"] else "ok  "
            print(f"{state} {result['name']:52} {about}", flush=True)
            for problem in result["problems"]:
                print(f"       {problem}")
    (arguments.out / "results.json").write_text(json.dumps(results, indent=1, ensure_ascii=False))
    failed = sum(bool(result["problems"]) for result in results)
    print(f"{len(results) - failed} of {len(results)} designs are as expected")
    return 1 if failed or old else 0


if __name__ == "__main__":
    sys.exit(main())
