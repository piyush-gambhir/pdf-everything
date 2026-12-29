#!/usr/bin/env python3
"""Builds the font set of pdf-maker from the fonts the Chromium worker installs.

    build.py SYSTEM_FONTS MANROPE OUTPUT

SYSTEM_FONTS is /usr/share/fonts of an Alpine with the packages the Chromium image has. The fonts
stay as they are, with two additions:

- `latin/`: the characters of Noto CJK KR (Chromium's default font in that image) that are not
  Chinese, Japanese or Korean, so that an ordinary document does not load 20 MB files. Outlines,
  widths and line heights are those of the full fonts, which replace these when a document needs
  them.
- `fallback/`: copies under names of their own of the fonts Chromium falls back to. It takes the
  regular face of a fallback font and thickens it for bold text; under the fonts' own names the
  engine would pick their bold faces.
"""

import shutil
import sys
from pathlib import Path

from fontTools import subset
from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen
from fontTools.ttLib import TTFont

SYSTEM, MANROPE, OUTPUT = (Path(argument) for argument in sys.argv[1:4])
KOREAN = 1
KOREAN_MONO = 6

# Keep in step with `is_cjk` in src/render/text.rs.
CJK = [
    (0x1100, 0x11FF),
    (0x2E80, 0xA4CF),
    (0xA960, 0xA97F),
    (0xAC00, 0xD7FF),
    (0xF900, 0xFAFF),
    (0xFE10, 0xFE1F),
    (0xFE30, 0xFE4F),
    (0xFF00, 0xFFEF),
    (0x1F100, 0x1F2FF),
    (0x20000, 0x3FFFF),
]


def is_cjk(code: int) -> bool:
    return any(first <= code <= last for first, last in CJK)


def save(font: TTFont, path: Path) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    font.save(path, reorderTables=None)


def latin(collection: str, number: int, name: str) -> None:
    font = TTFont(SYSTEM / "noto" / collection, fontNumber=number, recalcTimestamp=False)
    options = subset.Options()
    options.layout_features = ["*"]
    options.name_IDs = ["*"]
    options.name_languages = ["*"]
    options.notdef_outline = True
    options.recalc_average_width = False
    options.recalc_max_context = False
    options.recalc_bounds = False
    subsetter = subset.Subsetter(options)
    subsetter.populate(unicodes=[code for code in font.getBestCmap() if not is_cjk(code)])
    subsetter.subset(font)
    save(font, OUTPUT / "latin" / name)


def fallback(source: Path, family: str) -> None:
    font = TTFont(source, recalcTimestamp=False)
    names = font["name"]
    names.names = [record for record in names.names if record.nameID not in (1, 16, 21)]
    names.setName(family, 1, 3, 1, 0x409)
    save(font, OUTPUT / "fallback" / source.name)


for weight in ("Regular", "Bold"):
    latin(f"NotoSansCJK-{weight}.ttc", KOREAN, f"NotoSansCJKkr-{weight}.otf")
    latin(f"NotoSansCJK-{weight}.ttc", KOREAN_MONO, f"NotoSansMonoCJKkr-{weight}.otf")
    latin(f"NotoSerifCJK-{weight}.ttc", KOREAN, f"NotoSerifCJKkr-{weight}.otf")

fallback(SYSTEM / "freefont/FreeSans.otf", "PDF Fallback Sans")
fallback(SYSTEM / "freefont/FreeSansBold.otf", "PDF Fallback Sans Bold")
fallback(SYSTEM / "freefont/FreeMono.otf", "PDF Fallback Mono")
fallback(SYSTEM / "freefont/FreeSerif.otf", "PDF Fallback Serif")
fallback(MANROPE / "manrope-latin-ext-wght-normal.ttf", "PDF Fallback Manrope")


def no_inter() -> None:
    """A font named Inter with no characters. The engine has an Inter built in, which the Chromium
    image has not: with this one in its place, a list that starts with Inter goes on to its next
    family as it does there."""
    like = TTFont(OUTPUT / "latin/NotoSansCJKkr-Regular.otf")
    builder = FontBuilder(like["head"].unitsPerEm, isTTF=True)
    builder.setupGlyphOrder([".notdef"])
    builder.setupCharacterMap({0x10FFFD: ".notdef"})
    builder.setupGlyf({".notdef": TTGlyphPen(None).glyph()})
    builder.setupHorizontalMetrics({".notdef": (0, 0)})
    builder.setupHorizontalHeader(ascent=like["hhea"].ascent, descent=like["hhea"].descent)
    builder.setupNameTable({"familyName": "Inter", "styleName": "Regular", "psName": "NoInter"})
    builder.setupOS2(
        sTypoAscender=like["OS/2"].sTypoAscender,
        sTypoDescender=like["OS/2"].sTypoDescender,
        usWinAscent=like["OS/2"].usWinAscent,
        usWinDescent=like["OS/2"].usWinDescent,
    )
    builder.setupPost()
    builder.updateHead(created=0, modified=0)
    builder.font.recalcTimestamp = False
    builder.save(OUTPUT / "fallback/NoInter.otf")


no_inter()

for directory, pattern in (("noto", "*.tt[cf]"), ("freefont", "*.otf"), ("opensans", "*.ttf")):
    (OUTPUT / directory).mkdir(parents=True, exist_ok=True)
    for file in sorted((SYSTEM / directory).glob(pattern)):
        shutil.copyfile(file, OUTPUT / directory / file.name)

# Chromium does not join the unicode subsets of an installed family: the Latin one is what a
# document that names Manrope gets.
(OUTPUT / "manrope").mkdir(parents=True, exist_ok=True)
shutil.copyfile(MANROPE / "manrope-latin-wght-normal.ttf", OUTPUT / "manrope/manrope-latin-wght-normal.ttf")
