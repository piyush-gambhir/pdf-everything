#!/usr/bin/env python3
"""Checks that pages look the same after other pages were taken out or moved.

    kept.py URL REPORT.json FILE.pdf ...

Runs split, extract, remove, reorder and merge on small files written here, which draw in all the
ways that lead to resources, and on the given files. Draws every page of the results (of a file with
more than 60 pages, some) with Poppler and compares it with the page in the source, exactly. Needs
poppler-utils and numpy.
"""

import base64
import json
import subprocess
import sys
import tempfile
import zlib
from pathlib import Path

import numpy

from compare import call, page_count, picture

FORM = "/Type/XObject/Subtype/Form/BBox[0 0 100 100]"
RED, BLUE, GREEN = "1 0 0 rg 0 0 60 60 re f", "0 0 1 rg 20 20 60 60 re f", "0 .6 0 rg 40 0 30 90 re f"
GLYPHS = (
    "<</Type/Font/Subtype/Type3/FontBBox[0 0 100 100]/FontMatrix[.01 0 0 .01 0 0]/FirstChar 97"
    "/LastChar 97/Widths[100]/Encoding<</Differences[97/a]>>/CharProcs<</a {0} 0 R>>{1}>>"
)


def stream(entries, data):
    data = data.encode() if isinstance(data, str) else data
    return b"<<%s/Length %d>>\nstream\n%s\nendstream" % (entries.encode(), len(data), data)


def fixture(first, resources, more, page="", catalog=""):
    """Three pages with one list of resources. The first draws `first`; `more` starts at object 20."""
    objects = {
        1: f"<</Type/Catalog/Pages 2 0 R{catalog}>>",
        2: "<</Type/Pages/Count 3/Kids[3 0 R 4 0 R 5 0 R]/MediaBox[0 0 300 300]/Resources 6 0 R>>",
        3: f"<</Type/Page/Parent 2 0 R/Contents 7 0 R{page}>>",
        4: "<</Type/Page/Parent 2 0 R/Contents 8 0 R>>",
        5: "<</Type/Page/Parent 2 0 R/Contents[9 0 R 8 0 R]>>",
        6: "<</XObject<</Red 10 0 R/Blue 11 0 R/Nested 12 0 R/Green 13 0 R>>/Font<</H 14 0 R>>%s>>" % resources,
        7: first if isinstance(first, bytes) else stream("", first),
        8: stream("", "1 0 0 1 100 100 cm /Green Do BT /H 20 Tf (second) Tj ET"),
        9: stream("", "/Blue Do"),
        10: stream(FORM, RED),
        11: stream(FORM, BLUE),
        # Without a list of its own it uses that of the page.
        12: stream(FORM, "/Red Do 1 0 0 1 30 30 cm /Blue Do"),
        13: stream(FORM, GREEN),
        14: "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    }
    objects.update({20 + index: body for index, body in enumerate(more)})
    file, places = b"%PDF-1.7\n", {}
    for number, body in objects.items():
        places[number] = len(file)
        body = body.encode() if isinstance(body, str) else body
        file += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start = len(file)
    last = max(objects)
    file += b"xref\n0 %d\n0000000000 65535 f \n" % (last + 1)
    for number in range(1, last + 1):
        file += b"%010d 00000 %s \n" % (places.get(number, 0), b"n" if number in places else b"f")
    return file + b"trailer\n<</Size %d/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF" % (last + 1, start)


def fixtures():
    move = "1 0 0 1 50 50 cm "
    pattern = "/Type/Pattern/PatternType {}/PaintType 1/TilingType 1/BBox[0 0 100 100]/XStep 100/YStep 100"
    colors = "/Function<</FunctionType 2/Domain[0 1]/C0[1 0 0]/C1[0 0 1]/N 1>>"
    hidden = "/S gs 0 0 1 rg 0 0 200 200 re f"
    letters = "BT /T 100 Tf 50 50 Td (aa) Tj ET"
    yield "nested forms", fixture(move + "/Nested Do", "", [])
    yield "forms one after the other", fixture("/Nested Do " + move + "/Red Do", "", [])
    yield "Type 3 with the list of the page", fixture(
        letters, "/Font<</T 20 0 R/H 14 0 R>>", [GLYPHS.format(21, ""), stream("", "100 0 d0 /Nested Do")]
    )
    yield "Type 3 with a list", fixture(
        letters,
        "/Font<</T 20 0 R/H 14 0 R>>",
        [GLYPHS.format(21, "/Resources<</XObject<</X 11 0 R/Y 13 0 R>>>>"), stream("", "100 0 d0 /X Do")],
    )
    yield "Type 3 of a graphics state", fixture(
        "BT /S gs 50 50 Td (a) Tj ET",
        "/ExtGState<</S<</Font[20 0 R 100]>>>>",
        [GLYPHS.format(21, ""), stream("", "100 0 d0 /Nested Do")],
    )
    for name, entries in (("without", ""), ("with", "/Resources<</XObject<</Nested 13 0 R>>>>")):
        yield f"a pattern {name} a list", fixture(
            "/Pattern cs /P scn 0 0 250 250 re f",
            "/Pattern<</P 20 0 R>>",
            [stream(pattern.format(1) + entries, "/Nested Do")],
        )
    yield "shadings", fixture(
        "/Pattern cs /P scn 0 0 100 100 re f 100 100 100 100 re W n /G sh",
        "/Pattern<</P<</Type/Pattern/PatternType 2/Shading 20 0 R>>>>/Shading<</G 21 0 R/Other 21 0 R>>",
        [
            f"<</ShadingType 2/ColorSpace/DeviceRGB/Coords[0 0 100 0]{colors}/Extend[true true]>>",
            f"<</ShadingType 3/ColorSpace/DeviceRGB/Coords[150 150 0 150 150 60]{colors}>>",
        ],
    )
    for kind in ("Alpha", "Luminosity"):
        yield f"a mask by {kind}", fixture(
            hidden,
            f"/ExtGState<</S<</SMask<</S/{kind}/G 20 0 R>>>>>>",
            [stream(FORM + "/Group<</S/Transparency/CS/DeviceRGB>>", "/Nested Do")],
        )
    yield "colours with a name", fixture(
        "/C cs 1 scn 0 0 90 90 re f BI /W 1 /H 1 /BPC 8 /CS /I /F /AHx ID 01> EI /Red Do",
        "/ColorSpace<</C[/Separation/Ink/DeviceCMYK<</FunctionType 2/Domain[0 1]/C0[0 0 0 0]/C1[0 1 1 0]/N 1>>]/I[/Indexed/DeviceRGB 1<ff0000 00ff00>]>>",
        [],
    )
    data = bytes([0, 255, 10, 69, 73, 32] * 2)
    image = b"q 100 0 0 100 20 150 cm BI /W 2 /H 2 /BPC 8 /CS /RGB "
    for name, entries, packed in (
        ("plain", b"", data),
        ("deflated", b"/F/Fl ", zlib.compress(data)),
        ("in hex", b"/F[/AHx] ", data.hex().encode() + b">"),
    ):
        yield f"an image in the drawing, {name}", fixture(
            stream("", image + entries + b"ID " + packed + b"\nEI Q /Nested Do"), "", []
        )
    yield "a filter by reference", fixture(
        stream("/Filter 20 0 R", b"/Nested Do".hex() + ">"), "", ["/ASCIIHexDecode"]
    )
    yield "a filter with parameters by reference", fixture(
        stream("/Filter[/FlateDecode]/DecodeParms[20 0 R]", zlib.compress(b"\0/Nested\0 Do    ")),
        "",
        ["<</Predictor 12/Columns 21 0 R>>", "7"],
    )
    look = "/Type/Annot/Subtype/Stamp/Rect[50 50 250 250]/AP<</N 21 0 R>>"
    yield "the look of a comment", fixture(
        "/Red Do", "", [f"<<{look}>>", stream(FORM + "/Resources<</XObject<</Nested 13 0 R>>>>", "/Nested Do")], "/Annots[20 0 R]"
    )
    yield "a field that uses the list of the form", fixture(
        "/Red Do",
        "",
        [
            "<</Type/Annot/Subtype/Widget/FT/Btn/Ff 65536/T(b)/Rect[50 50 250 250]/AP<</N 21 0 R>>>>",
            stream(FORM + "/Resources<</XObject<</X 22 0 R>>>>", "/X Do"),
            stream(FORM, GREEN),
        ],
        "/Annots[20 0 R]",
        "/AcroForm<</Fields[20 0 R]/DR 6 0 R>>",
    )
    layers = "/OCProperties<</OCGs[20 0 R 21 0 R]/D<</OFF[20 0 R]/Order[20 0 R 21 0 R]>>>>"
    yield "layers", fixture(
        "/OC /L0 BDC /Red Do EMC /OC /L1 BDC /Blue Do EMC",
        "/Properties<</L0 20 0 R/L1 21 0 R>>",
        ["<</Type/OCG/Name(off)>>", "<</Type/OCG/Name(on)>>"],
        "",
        layers,
    )


def results(url, file, pages):
    """Each result with the pages of the source that it should have."""

    def pdf(operation, files, options):
        status, answer = call(url, operation, files, options)
        if status != 200:
            raise ValueError(f"{operation}: {status} {answer}")
        return answer["data"]

    half = (pages + 1) // 2
    yield "extract", pdf("extract-pages", [file], {"pages": f"1-{half}"}), range(1, half + 1)
    if pages > 1:
        rest = [page for page in range(1, pages + 1) if page % 2]
        gone = ",".join(str(page) for page in range(2, pages + 1, 2))
        yield "remove", pdf("remove-pages", [file], {"pages": gone}), rest
    back = list(range(pages, 0, -1))
    yield "reorder", pdf("reorder", [file], {"order": back}), back
    yield "merge", pdf("merge", [file, file], {}), [*range(1, pages + 1)] * 2
    parts = pdf("split", [file], {"mode": "each"})
    step = max(1, pages // 12)
    for page in range(1, pages + 1, step):
        yield f"split {page}", parts[page - 1], [page]


def main():
    url, report, *files = sys.argv[1:]
    rows = []
    with tempfile.TemporaryDirectory() as folder:
        source, result = Path(folder, "source.pdf"), Path(folder, "result.pdf")
        for name, file in [*fixtures(), *((Path(file).name, Path(file).read_bytes()) for file in files)]:
            source.write_bytes(file)
            pages = page_count(source)
            step = 1 if pages <= 60 else pages // 20
            drawn = {}
            blank = 0
            for way, data, expected in results(url, file, pages):
                result.write_bytes(base64.b64decode(data))
                row = {"file": name, "way": way, "pages": 0, "different": []}
                if page_count(result) != len(expected):
                    row["different"].append("the number of pages")
                for at, page in list(enumerate(expected, 1))[::step]:
                    if page not in drawn:
                        drawn[page] = picture(source, page)
                    before, after = drawn[page], picture(result, at)
                    row["pages"] += 1
                    if before is None or after is None or not numpy.array_equal(before, after):
                        row["different"].append(page)
                rows.append(row)
            blank = sum(1 for image in drawn.values() if image is None or (image == 255).all())
            bad = [(row["way"], row["different"][:5]) for row in rows if row["file"] == name and row["different"]]
            count = sum(row["pages"] for row in rows if row["file"] == name)
            print(f"{name}: {count} pages compared, {blank} blank in the source, different: {bad or 'none'}", flush=True)
    Path(report).write_text(json.dumps(rows, indent=1))
    sys.exit(any(row["different"] for row in rows))


if __name__ == "__main__":
    subprocess.run(["pdftoppm", "-v"], capture_output=True, check=True)
    main()
