#!/usr/bin/env python3
"""Writes one small document for each property, value, element and attribute that invoices, tickets,
receipts and payslips commonly use.

    samples.py OUT

`accept.py` compares each with Chromium. One that looks the same becomes a page of a design in
`designs/accept-*.html`, and only then does `src/render/accepted.txt` get its keys.
"""

import base64
import hashlib
import io
import json
import re
import sys
from pathlib import Path

from PIL import Image, ImageDraw


def picture(kind: str) -> str:
    image = Image.new("RGB", (60, 40), (20, 90, 160))
    draw = ImageDraw.Draw(image)
    draw.ellipse((8, 6, 34, 32), fill=(240, 190, 60))
    draw.rectangle((38, 10, 54, 30), fill=(200, 40, 40))
    if kind == "png-alpha":
        image = image.convert("RGBA")
        image.putalpha(Image.linear_gradient("L").resize((60, 40)))
    if kind == "png-palette":
        image = image.quantize(16)
    if kind == "png-gray":
        image = image.convert("L")
    if kind == "webp-srgb":
        image = image.convert("RGBA")
        image.putalpha(Image.linear_gradient("L").resize((60, 40)))
    out = io.BytesIO()
    form = {"jpeg": "JPEG", "webp": "WEBP", "webp-srgb": "WEBP", "gif": "GIF"}.get(kind, "PNG")
    more = {"quality": 90} if form in ("JPEG", "WEBP") else {}
    if kind == "webp-srgb":
        more["icc_profile"] = (Path(__file__).parent.parent / "src/render/srgb.icc").read_bytes()
    image.save(out, form, **more)
    return f"data:image/{form.lower()};base64,{base64.b64encode(out.getvalue()).decode()}"


PNG = picture("png")
SVG = (
    '<svg xmlns="http://www.w3.org/2000/svg" width="120" height="40" viewBox="0 0 120 40">'
    '<rect x="2" y="2" width="36" height="36" rx="6" fill="#14508c"/><circle cx="20" cy="20" r="9" fill="#f0be3c"/>'
    '<path d="M48 10h60v6H48zM48 22h40v6H48z" fill="#333"/></svg>'
)
SIGNS = "€£¥₹₩₽₺₫₪₦₱฿¢₿«»·§¶©®°±×÷¼½ªº←→↑↓↔⇒➜▶◀►▲▼△■□●○◆★☆✓✔✗✘☑☐☎✈✉✂–—‘’“”„…•†‡⅓№℃‰′″≤≥≠≈∞√∑−∙①②⑩Ⅳ⁴₂─│┌┐└┘═█░™‹›‐‑⚠⌛⏱ⓘ➔➤◉▪▫◦❤♦⋅⁄ℹ⇄⟶"
LONG = "Invoice 2026-0417 for two seats on flight 704, paid in full on 3 March."

# Words of each script.
SCRIPTS = {
    "latin": "Łódź żółć čćžšđ ľščťž ąčęė",
    "greek": "Σύνολο",
    "cyrillic": "Итого Їжак",
    "hebrew": "סך הכל",
    "arabic": "المبلغ",
    "devanagari": "कुल राशि क्षेत्र",
    "bengali": "মোট",
    "tamil": "மொத்த",
    "gujarati": "કુલ",
    "gurmukhi": "ਕੁੱਲ",
    "thai": "ยอดรวม",
    "kana": "カタカナ ひらがな",
    "han": "合計 总 發",
    "forms": "总计：一百。（甲）、",
    "japanese": "合計：百円。「甲」、カナ",
    "hangul": "총 금액",
    "marks": "e\u0301 n\u0303",
    "emoji": "😀 🎫 ❤️ ✅",
    "vietnamese": "Tổng cộng tiền",
}

# How a declaration is tried on each group of elements: `@` is where it goes.
GROUPS = {
    "block": f'<div style="@">{LONG}</div><p>after 42</p>',
    "inline": f'<p>Total <span style="@">due 1,250.00</span> on receipt. {LONG}</p>',
    "cell": '<table border="1" width="300"><tr><td style="@">Seat 14C</td><td>USD 310.00</td></tr><tr><td>Bag</td><td>USD 45.00<br>paid</td></tr></table>',
    "plain cell": '<table width="300" style="border-collapse:collapse"><tr><td style="@">Seat 14C</td><td>USD 310.00</td></tr><tr><td>Bag</td><td style="@">USD 45.00</td></tr></table>',
    "loose cell": '<table width="300"><tr><td style="@">Seat 14C</td><td>USD 310.00</td></tr><tr><td>Bag</td><td style="@">USD 45.00</td></tr></table>',
    "row": '<table width="300"><tr style="@"><td>Seat 14C</td><td>USD 310.00</td></tr><tr><td>Bag</td><td>USD 45.00</td></tr></table>',
    "table": '<table style="@"><tr><td>Seat 14C</td><td>USD 310.00</td></tr><tr><td>Bag</td><td>USD 45.00</td></tr></table><p>after 42</p>',
    "image": f'<p>Logo <img src="{PNG}" width="60" height="40" alt="Logo" style="@"> beside text</p>',
    "item": '<ul><li style="@">First 1</li><li>Second 2</li></ul>',
    "list": '<ul style="@"><li>First 1</li><li>Second 2</li></ul><p>after 42</p>',
    "rule": '<p>above</p><hr style="@"><p>below 42</p>',
    "body": None,
    "::before": None,
    "::after": None,
}
TEXT = ["block", "inline", "cell", "row", "table", "item", "list", "body", "::before", "::after"]
BOX = ["block", "inline", "cell", "table", "image", "item", "list", "rule", "body", "::before", "::after"]
FLOW = ["block", "table", "list", "item", "row", "cell", "image", "rule"]

SPACE = ["0", "12px", "9pt", "3mm", "0.2in", "1cm", "1.2em", "0.5rem", "5%"]
SIDES = ["top", "right", "bottom", "left"]
BORDERS = [
    "1px solid #333",
    "2px dashed #a33",
    "3px dotted #06c",
    "4px double #222",
    "0",
    "none",
    "1px solid",
    "1pt solid black",
    "1px solid rgba(0,0,0,.3)",
    "thin solid red",
    "medium solid #333",
    "1px solid transparent",
    "1px solid currentcolor",
    "0.1em solid #333",
    "0.5px solid #333",
    "1.5px solid #333",
    "0.75pt solid #333",
    "12px solid #cde",
]
COLORS = [
    "#1a2b3c",
    "#a33",
    "red",
    "rgb(20,120,60)",
    "rgba(20,60,120,.6)",
    "#1a2b3c99",
    "inherit",
    "currentcolor",
    "hsl(210, 60%, 40%)",
    "rgb(20 120 60 / 50%)",
]


def rules() -> list[tuple[list[str], list[str]]]:
    """Groups and the declarations to try on them."""
    all_text, all_box = TEXT, BOX
    found = [
        (all_text, [f"color:{c}" for c in COLORS]),
        (all_box + ["row"], [f"background:{c}" for c in [*COLORS, "transparent", "none"]]),
        (all_box + ["row"], [f"background-color:{c}" for c in [*COLORS, "transparent"]]),
        (
            ["block", "cell", "table", "body", "::before"],
            [
                "background:linear-gradient(#fff,#9bd)",
                "background:linear-gradient(90deg,#1062d3,#62a7fa)",
                "background:linear-gradient(to right,#1062d3 0%,#62a7fa 60%,#fff 100%)",
                "background-image:linear-gradient(135deg,rgba(0,0,0,.2),#9bd)",
                f"background:url({PNG})",
                f"background:url({PNG}) no-repeat",
                f"background:#eee url({PNG}) no-repeat center",
                f"background-image:url({PNG});background-repeat:no-repeat;background-position:right top;background-size:30px 20px",
                f"background-image:url({PNG});background-repeat:repeat-x;background-size:contain",
                f"background-image:url({PNG});background-size:cover;background-position:50% 50%",
            ],
        ),
        (
            BOX,
            [f"padding:{s}" for s in SPACE]
            + ["padding:4px 12px", "padding:4px 12px 8px", "padding:2px 4px 6px 8px"],
        ),
        (BOX, [f"padding-{side}:{s}" for side in SIDES for s in ["0", "12px", "9pt", "1.2em", "5%"]]),
        (
            ["block", "inline", "table", "image", "item", "list", "rule", "body", "::before", "::after"],
            [f"margin:{s}" for s in SPACE]
            + [
                "margin:4px 12px",
                "margin:4px 12px 8px",
                "margin:2px 4px 6px 8px",
                "margin:0 auto",
                "margin:auto",
                "margin:-4px 0 0 6px",
                "margin:1em 0",
            ],
        ),
        (
            ["block", "inline", "table", "image", "item", "list", "rule", "body", "::before", "::after"],
            [
                f"margin-{side}:{s}"
                for side in SIDES
                for s in ["0", "12px", "9pt", "1.2em", "auto", "-5px", "5%"]
            ],
        ),
        (BOX, [f"border:{b}" for b in BORDERS]),
        (["plain cell", "loose cell"], [f"border:{b}" for b in BORDERS]),
        (["plain cell", "loose cell"], [f"border-{side}:{b}" for side in SIDES for b in BORDERS]),
        (BOX, [f"border-{side}:{b}" for side in SIDES for b in BORDERS[:8]]),
        (
            ["block", "cell", "plain cell", "table", "image", "inline"],
            [
                "border-width:2px;border-style:solid;border-color:#a33",
                "border-width:1px 2px 3px 4px;border-style:solid dashed;border-color:red #333",
                "border:1px solid #333;border-bottom-width:3px;border-bottom-color:#a33;border-bottom-style:dashed",
                "border:1px solid #333;border-top-width:3px;border-top-color:#a33;border-top-style:dotted",
                "border:1px solid #333;border-left-width:3px;border-left-color:#a33;border-left-style:solid",
                "border:1px solid #333;border-right-width:3px;border-right-color:#a33;border-right-style:none",
            ],
        ),
        (
            ["block", "cell", "table", "image", "inline", "::before"],
            [
                f"background:#cde;border:1px solid #333;border-radius:{r}"
                for r in ["6px", "50%", "999px", "0.5em", "4px 12px", "0", "6pt"]
            ]
            + [
                "background:#cde;border-top-left-radius:12px;border-top-right-radius:4px;border-bottom-left-radius:8px;border-bottom-right-radius:20px"
            ],
        ),
        (
            ["block", "cell", "table", "image", "rule", "::before", "inline"],
            [
                f"width:{w}"
                for w in [
                    "150px",
                    "60%",
                    "10em",
                    "40mm",
                    "auto",
                    "2in",
                    "100%",
                    "120pt",
                    "fit-content",
                    "max-content",
                    "min-content",
                ]
            ]
            + [f"max-width:{w}" for w in ["150px", "60%", "10em", "none", "100%"]]
            + [f"min-width:{w}" for w in ["150px", "60%", "10em", "0"]],
        ),
        (
            ["block", "cell", "row", "table", "image", "rule", "::before"],
            [f"height:{h}" for h in ["40px", "3em", "auto", "15mm", "50%", "100%"]]
            + [f"min-height:{h}" for h in ["40px", "3em", "0"]]
            + [f"max-height:{h}" for h in ["200px", "none"]],
        ),
        (
            ["block", "table", "cell", "image", "body"],
            [
                "box-sizing:border-box;width:200px;padding:10px;border:3px solid #333",
                "box-sizing:content-box;width:200px;padding:10px",
            ],
        ),
        (
            all_text,
            [
                f"font-size:{s}"
                for s in [
                    "18px",
                    "11pt",
                    "1.3em",
                    "0.9rem",
                    "120%",
                    "small",
                    "large",
                    "x-small",
                    "medium",
                    "larger",
                    "smaller",
                    "xx-large",
                    "4mm",
                ]
            ],
        ),
        (
            all_text,
            [f"font-weight:{w}" for w in ["bold", "normal", "300", "600", "900", "bolder", "lighter"]],
        ),
        (
            all_text,
            [
                "font-style:italic",
                "font-style:normal",
                "font-style:oblique",
                "font-variant-numeric:tabular-nums",
                "font-variant:small-caps",
                "font-variant:normal",
                "font-variant:tabular-nums",
                "font-variant-caps:small-caps",
                "font-feature-settings:'tnum'",
                "font-kerning:none",
                "font-stretch:normal",
            ],
        ),
        (
            all_text,
            [
                f"font-family:{f}"
                for f in [
                    "Arial, Helvetica, sans-serif",
                    "Georgia, serif",
                    "'Courier New', monospace",
                    "system-ui, sans-serif",
                    "Inter, sans-serif",
                    "Manrope, sans-serif",
                    "FreeSans",
                    "FreeSerif",
                    "FreeMono",
                    "-apple-system, BlinkMacSystemFont, 'Segoe UI', sans-serif",
                    "'Open Sans'",
                    "ui-monospace, Menlo, monospace",
                    "cursive",
                    "fantasy",
                    "inherit",
                ]
            ],
        ),
        (
            all_text,
            [
                "font:16px Arial",
                "font:bold 14px/1.4 'Open Sans', sans-serif",
                "font:italic 700 12pt/18pt serif",
                "font:700 16px -apple-system,Manrope",
                "font:small-caps 1.2em monospace",
                "font:inherit",
            ],
        ),
        (all_text, [f"line-height:{h}" for h in ["1", "1.6", "24px", "18pt", "1.4em", "150%", "normal"]]),
        (
            all_text,
            [f"letter-spacing:{h}" for h in ["2px", "0.1em", "-0.3px", "normal", "1pt", "0"]]
            + ["word-spacing:4px", "word-spacing:0.3em"],
        ),
        (
            ["block", "cell", "row", "table", "item", "list", "body"],
            [f"text-align:{a}" for a in ["left", "right", "center", "justify", "start", "end"]],
        ),
        (all_text, [f"text-transform:{t}" for t in ["uppercase", "lowercase", "capitalize", "none"]]),
        (
            ["block", "inline", "cell", "item", "body", "::before"],
            [
                f"text-decoration:{t}"
                for t in [
                    "underline",
                    "line-through",
                    "none",
                    "overline",
                    "underline dotted",
                    "underline #a33",
                    "underline 2px",
                    "underline wavy red",
                ]
            ]
            + [
                "text-decoration-line:underline;text-decoration-color:#a33;text-decoration-style:dashed",
                "text-decoration:underline;text-decoration-thickness:2px",
                "text-decoration:underline;text-underline-offset:3px",
            ],
        ),
        (["block", "cell", "item", "body"], ["text-indent:24px", "text-indent:2em", "text-indent:0"]),
        (
            ["block", "inline", "cell", "body", "item", "row", "table"],
            [f"white-space:{w}" for w in ["normal", "nowrap", "pre", "pre-wrap", "pre-line"]],
        ),
        (
            ["block", "cell", "inline", "body", "table"],
            [
                f"width:120px;{w}"
                for w in [
                    "word-break:break-all",
                    "word-break:break-word",
                    "word-break:normal",
                    "word-break:keep-all",
                    "overflow-wrap:break-word",
                    "overflow-wrap:anywhere",
                    "word-wrap:break-word",
                    "overflow-wrap:normal",
                    "text-wrap:balance",
                    "text-wrap:pretty",
                    "hyphens:none",
                    "hyphens:manual",
                    "line-break:auto",
                ]
            ],
        ),
        (
            ["cell", "row", "inline", "image"],
            [
                f"vertical-align:{v}"
                for v in [
                    "top",
                    "middle",
                    "bottom",
                    "baseline",
                    "sub",
                    "super",
                    "text-top",
                    "text-bottom",
                    "4px",
                    "-2px",
                ]
            ],
        ),
        (["block", "cell", "inline", "body", "table"], ["direction:rtl", "direction:ltr"]),
        (
            ["block", "inline", "image", "table", "list", "item", "::before", "cell", "row"],
            [
                f"display:{d}"
                for d in [
                    "block",
                    "inline",
                    "inline-block",
                    "flex",
                    "grid",
                    "inline-flex",
                    "none",
                    "table",
                    "table-cell",
                    "table-row",
                    "contents",
                    "flow-root",
                    "list-item",
                ]
            ],
        ),
        (
            ["block", "image", "table", "inline", "list", "::before"],
            ["float:left", "float:right", "float:none"],
        ),
        (["block", "table", "rule"], ["clear:both", "clear:left", "clear:right", "clear:none"]),
        (
            ["block", "inline", "table", "image", "cell", "row"],
            [
                "position:relative",
                "position:relative;top:4px;left:6px",
                "position:relative;bottom:4px;right:6px",
                "position:static",
            ],
        ),
        (
            ["block", "inline", "image", "::before", "table"],
            [
                "position:absolute;top:20px;left:30px",
                "position:absolute;bottom:20px;right:10mm",
                "position:absolute;top:50%;left:50%;transform:translate(-50%,-50%)",
                "position:absolute;top:0;right:0;z-index:2",
                "position:absolute;left:2em;top:1em;z-index:-1",
                "position:absolute;inset:10px auto auto 10px",
            ],
        ),
        (["block"], ["position:fixed;bottom:10px;left:10px", "position:fixed;top:0;right:0"]),
        (
            ["block", "cell", "table", "list"],
            [
                "overflow:hidden",
                "overflow:visible",
                "overflow:auto",
                "overflow:hidden;height:200px",
                "overflow-x:auto",
                "overflow-x:hidden",
            ],
        ),
        (
            ["block"],
            [
                "width:160px;overflow:hidden;white-space:nowrap;text-overflow:ellipsis",
                "width:160px;text-overflow:clip",
            ],
        ),
        (
            ["table"],
            [
                "border-collapse:collapse",
                "border-collapse:separate",
                "border-spacing:0",
                "border-spacing:6px",
                "border-spacing:4px 8px",
                "table-layout:fixed;width:300px",
                "table-layout:auto",
                "caption-side:bottom",
            ],
        ),
        (["cell"], ["empty-cells:hide", "empty-cells:show"]),
        (
            ["list", "item"],
            [
                f"list-style:{s}"
                for s in ["none", "disc", "circle", "square", "decimal", "decimal inside", "none outside"]
            ]
            + [
                f"list-style-type:{s}"
                for s in [
                    "none",
                    "disc",
                    "circle",
                    "square",
                    "decimal",
                    "lower-alpha",
                    "upper-alpha",
                    "lower-roman",
                    "upper-roman",
                    "decimal-leading-zero",
                ]
            ]
            + ["list-style-position:inside", "list-style-position:outside"],
        ),
        (
            FLOW + ["::before"],
            [f"{p}:{v}" for p in ["break-inside", "page-break-inside"] for v in ["avoid", "auto"]],
        ),
        (
            ["block", "table", "list", "item", "row"],
            [f"{p}:{v}" for p in ["break-before", "break-after"] for v in ["page", "avoid", "auto"]]
            + [
                f"{p}:{v}"
                for p in ["page-break-before", "page-break-after"]
                for v in ["always", "avoid", "auto"]
            ],
        ),
        (["block", "body", "cell"], ["orphans:3", "widows:3"]),
        (
            ["block", "inline", "image", "cell", "row", "table"],
            ["opacity:.4", "opacity:1", "opacity:0.85", "visibility:hidden", "visibility:visible"],
        ),
        (
            ["block", "image", "table"],
            [
                "transform:rotate(8deg)",
                "transform:rotate(-90deg)",
                "transform:scale(.8)",
                "transform:translate(10px,4px)",
                "transform:translateX(10px)",
                "transform:translateY(-50%)",
                "transform:none",
                "transform:rotate(12deg) scale(.9)",
                "transform:rotate(8deg);transform-origin:left top",
                "transform:rotate(8deg);transform-origin:0 0",
            ],
        ),
        (
            ["block", "table", "image", "cell"],
            [
                "box-shadow:0 2px 6px rgba(0,0,0,.3)",
                "box-shadow:0 1px 2px #999",
                "box-shadow:0 0 0 2px #06c",
                "box-shadow:none",
                "box-shadow:inset 0 0 4px #333",
                "outline:1px solid #333",
                "outline:none",
                "outline:0",
            ],
        ),
        (["block", "inline"], ["text-shadow:1px 1px 2px #888", "text-shadow:none"]),
        (
            ["image"],
            [
                "width:100px;height:40px;object-fit:contain",
                "width:100px;height:40px;object-fit:cover",
                "width:100px;height:40px;object-fit:fill",
                "width:100px;height:40px;object-fit:contain;object-position:left",
                "max-width:100%;height:auto",
                "width:80px;height:auto",
            ],
        ),
        (["block"], ["column-count:2", "columns:2;column-gap:20px", "columns:2;column-rule:1px solid #999"]),
        (
            ["block", "body", "table", "cell", "inline"],
            [
                "-webkit-print-color-adjust:exact",
                "print-color-adjust:exact",
                "-webkit-text-size-adjust:100%",
                "-webkit-font-smoothing:antialiased",
                "-moz-osx-font-smoothing:grayscale",
                "text-rendering:optimizeLegibility",
                "cursor:pointer",
                "user-select:none",
                "-webkit-user-select:none",
                "zoom:1.4",
                "text-size-adjust:100%",
            ],
        ),
        (
            ["block", "cell", "inline", "table", "image"],
            ["margin:initial", "padding:inherit", "color:unset", "border:inherit"],
        ),
    ]
    return found


def place(group: str, declaration: str) -> tuple[str, str]:
    """The style sheet and the body of a try."""
    if group == "body":
        return f"body{{{declaration}}}", f"<p>{LONG}</p><p>after 42</p>"
    if group.startswith("::"):
        return f'.t{group}{{content:"No. 7";{declaration}}}', f'<p class="t">{LONG}</p><p>after 42</p>'
    # PDFium does not find the place of "fl", which shares a glyph, in a group.
    body = (
        GROUPS[group].replace("flight", "train")
        if re.match("opacity|transform", declaration)
        else GROUPS[group]
    )
    return "", body.replace("@", declaration)


ITEMS = "".join(f"<div>Part {n}{' with a longer text' if n == 2 else ''}</div>" for n in range(1, 5))


def structures() -> dict[str, str | tuple[str, str]]:
    """Whole bodies, or a style sheet and a body."""
    found: dict[str, str | tuple[str, str]] = {}
    flex = [
        "",
        "flex-direction:row",
        "flex-direction:column",
        "flex-direction:row-reverse",
        "flex-wrap:wrap",
        "flex-wrap:nowrap",
        "gap:12px",
        "gap:1em",
        "gap:4px 16px",
        "column-gap:10px",
        "row-gap:10px",
        "flex-flow:row wrap",
        *[
            f"justify-content:{j}"
            for j in [
                "space-between",
                "space-around",
                "space-evenly",
                "center",
                "flex-start",
                "flex-end",
                "start",
                "end",
            ]
        ],
        *[
            f"align-items:{a}"
            for a in ["center", "flex-start", "flex-end", "stretch", "baseline", "start", "end"]
        ],
        "height:120px;flex-wrap:wrap;align-content:center",
    ]
    for style in flex:
        found[f"flex {style}"] = f'<div style="display:flex;{style}">{ITEMS}</div><p>after 42</p>'
        found[f"inline flex {style}"] = (
            f'<div style="display:flex;{style}"><span>One 1</span><b>Two 2</b><span>Three 3</span></div>'
        )
    for style in [
        "flex:1",
        "flex:0 0 40%",
        "flex:1 1 auto",
        "flex:1 1 0",
        "flex:none",
        "flex:auto",
        "flex:2 1 100px",
        "flex-grow:1",
        "flex-shrink:0",
        "flex-basis:120px",
        "flex-basis:50%",
        "flex-basis:auto",
        "align-self:flex-end",
        "align-self:center",
        "order:2",
        "margin-left:auto",
        "min-width:0;flex:1",
        "width:50%",
        "flex-shrink:0;width:200px",
        "text-align:right",
        "flex:0 0 120px",
    ]:
        found[f"flex child {style}"] = (
            f'<div style="display:flex;height:70px"><div style="{style}">Child 9</div>{ITEMS}</div>'
        )
    for style in [
        "grid-template-columns:1fr 1fr",
        "grid-template-columns:120px auto",
        "grid-template-columns:200px 1fr 1fr",
        "grid-template-columns:repeat(3,1fr)",
        "grid-template-columns:repeat(2,minmax(0,1fr))",
        "grid-template-columns:30% 70%",
        "grid-template-columns:repeat(auto-fit,minmax(120px,1fr))",
        "grid-template-columns:repeat(auto-fill,minmax(120px,1fr))",
        "grid-template-columns:max-content 1fr",
        "grid-template-columns:1fr 1fr;gap:12px",
        "grid-template-columns:1fr 1fr;grid-gap:12px",
        "grid-template-columns:1fr 1fr;row-gap:12px;column-gap:4px",
        "grid-template-columns:1fr 1fr;grid-template-rows:40px auto",
        "grid-template-columns:1fr 1fr;justify-items:end;align-items:center",
        "grid-template-columns:1fr 1fr;place-items:center",
        "grid-template-columns:100px 100px;justify-content:space-between",
        "grid-auto-flow:column",
        "grid-template-columns:1fr 1fr;grid-auto-rows:50px",
    ]:
        found[f"grid {style}"] = f'<div style="display:grid;{style}">{ITEMS}</div><p>after 42</p>'
        found[f"inline grid {style}"] = (
            f'<div style="display:grid;{style}"><span>One 1</span><b>Two 2</b><span>Three 3</span></div>'
        )
    for style in [
        "grid-column:span 2",
        "grid-column:1 / 3",
        "grid-column:1 / -1",
        "grid-row:span 2",
        "grid-row:1 / 3",
        "grid-column:2",
        "justify-self:end",
        "align-self:end",
        "place-self:center",
    ]:
        found[f"grid child {style}"] = (
            f'<div style="display:grid;grid-template-columns:1fr 1fr 1fr;gap:6px"><div style="{style}">Child 9</div>{ITEMS}</div>'
        )
    # What stands in what.
    table = "<table><tr><td>Seat 14C</td><td>USD 310.00</td></tr></table>"
    listed = "<ul><li>First 1</li><li>Second 2</li></ul>"
    image = f'<img src="{PNG}" width="60" height="40" alt="">'
    inner = {
        "text": "Text 7",
        "div": "<div>Block 7</div>",
        "p": "<p>Paragraph 7</p>",
        "span": "<span>Inline 7</span>",
        "table": table,
        "list": listed,
        "image": image,
        "hr": "<hr>",
        "br": "Line 1<br>Line 2",
        "flex": f'<div style="display:flex">{ITEMS}</div>',
        "grid": f'<div style="display:grid;grid-template-columns:1fr 1fr">{ITEMS}</div>',
        "svg": SVG,
        "h2": "<h2>Heading 7</h2>",
        "pre": "<pre>code  7\n  next</pre>",
    }
    outer = {
        "div": "<div>%s</div>",
        "td": '<table width="300"><tr><td>%s</td><td>Side 3</td></tr></table>',
        "li": "<ol><li>%s</li><li>Second 2</li></ol>",
        "flex": '<div style="display:flex;gap:8px">%s<div>Side 3</div></div>',
        "grid": '<div style="display:grid;grid-template-columns:1fr 1fr">%s<div>Side 3</div></div>',
        "body": "%s",
        "span": "<p><span>%s</span> after</p>",
    }
    for a, wrap in outer.items():
        for b, content in inner.items():
            if a == "span" and b not in ("text", "span", "image", "br", "svg"):
                continue
            found[f"{b} in {a}"] = wrap % content
    tags = {
        tag: f"<{tag}>{LONG}</{tag}><p>after 42</p>"
        for tag in "p div h1 h2 h3 h4 h5 h6 blockquote pre address section article header footer main nav aside center figure".split()
    }
    tags |= {
        tag: f"<p>Total <{tag}>due 1,250.00</{tag}> on receipt</p>"
        for tag in "a b strong em i u s del ins small sub sup span code kbd samp var cite abbr time mark q label bdi dfn big tt strike".split()
    }
    tags |= {
        "dl": "<dl><dt>Seat</dt><dd>14C</dd><dt>Gate</dt><dd>B22</dd></dl>",
        "ol": "<ol><li>One<ol><li>Inner</li></ol></li><li>Two</li></ol>",
        "ul": "<ul><li>One<ul><li>Inner<ul><li>Third</li></ul></li></ul></li><li>Two</li></ul>",
        "caption": "<table><caption>Fares</caption><tr><td>Seat</td><td>310</td></tr></table>",
        "colgroup": '<table border="1"><colgroup><col width="120"><col style="width:200px"></colgroup><tr><td>Seat</td><td>310</td></tr></table>',
        "tfoot": '<table border="1"><thead><tr><th>Item</th><th>Price</th></tr></thead><tfoot><tr><td>Total</td><td>355</td></tr></tfoot><tbody><tr><td>Seat</td><td>310</td></tr></tbody></table>',
        "figure": f"<figure>{image}<figcaption>Figure 1</figcaption></figure>",
        "hr": "<p>above</p><hr><p>below</p>",
        "wbr": "<p>very<wbr>long</p>",
        "comment": "<p>before<!-- hidden --> after</p>",
        "script": "<p>before</p><script>document.write('x')</script><p>after</p>",
        "checkbox": '<p><input type="checkbox" checked disabled> Paid <input type="checkbox" disabled> Open</p>',
        "link": '<p><a href="https://example.com/">Pay</a> <a href="#x">Jump</a> <a href="mailto:a@example.com">Mail</a></p><h2 id="x">Target</h2>',
        "empty": "<table><tr><td></td><td>1</td></tr></table><div></div><p></p><p>after</p>",
    }
    found |= {f"element {tag}": body for tag, body in tags.items()}
    rows = "<tr><td @>Seat 14C</td><td>USD 310.00</td></tr><tr><td>Bag</td><td>USD 45.00</td></tr>"
    for text in [
        'align="left"',
        'align="right"',
        'align="center"',
        'align="justify"',
        'valign="top"',
        'valign="middle"',
        'valign="bottom"',
        'valign="baseline"',
        'bgcolor="#eef"',
        'bgcolor="yellow"',
        'width="120"',
        'width="40%"',
        'height="50"',
        "nowrap",
        'colspan="2"',
        'rowspan="2"',
        'colspan="1"',
        'scope="row"',
    ]:
        found[f"attribute td {text}"] = f'<table border="1" width="300">{rows.replace("@", text)}</table>'
        if "span" not in text:
            found[f"attribute th {text}"] = (
                f'<table border="1" width="300">{rows.replace("<td @", "<th " + text).replace("Seat 14C</td>", "Seat 14C</th>")}</table>'
            )
            found[f"attribute tr {text}"] = (
                f'<table border="1" width="300">{rows.replace(" @", "").replace("<tr>", f"<tr {text}>", 1)}</table>'
            )
    for text in [
        'border="0"',
        'border="1"',
        'border="3"',
        'cellpadding="8"',
        'cellspacing="0"',
        'cellspacing="6"',
        'cellpadding="0"',
        'width="100%"',
        'width="250"',
        'align="center"',
        'align="right"',
        'align="left"',
        'bgcolor="#eef"',
        'height="100"',
        'border="1" bordercolor="#a33"',
        'border="1" rules="all"',
        'border="1" frame="box"',
        'border="1" rules="rows"',
        'role="presentation"',
        'summary="Fares"',
    ]:
        found[f"attribute table {text}"] = f"<table {text}>{rows.replace(' @', '')}</table><p>after 42</p>"
    for text in [
        'width="30"',
        'height="60"',
        'width="50%"',
        'border="0"',
        'border="2"',
        'align="left"',
        'align="right"',
        'align="middle"',
        'hspace="10"',
        'vspace="10"',
        'loading="lazy"',
        'alt="Logo"',
        'decoding="async"',
    ]:
        found[f"attribute img {text}"] = f'<p>Before <img src="{PNG}" {text}> after 42</p>'
    for tag in ["p", "div", "h1", "h2", "h3"]:
        for side in ["left", "right", "center", "justify"]:
            found[f"attribute {tag} align={side}"] = f'<{tag} align="{side}">{LONG}</{tag}>'
    for text in [
        'size="5"',
        'size="2"',
        'size="+1"',
        'color="#a33"',
        'color="red"',
        'face="Arial, sans-serif"',
        'face="Open Sans"',
    ]:
        found[f"attribute font {text}"] = f"<p>Total <font {text}>due 1,250.00</font></p>"
    for text in ['start="4"', 'type="a"', 'type="I"', 'type="1"', "reversed"]:
        found[f"attribute ol {text}"] = f"<ol {text}><li>One</li><li>Two</li></ol>"
    for text in ['size="3"', 'width="50%"', "noshade", 'color="#a33"', 'align="left" width="100"']:
        found[f"attribute hr {text}"] = f"<p>above</p><hr {text}><p>below</p>"
    found |= {
        "attribute li value": '<ol><li value="7">Seven</li><li>Eight</li></ol>',
        "attribute ul type": '<ul type="square"><li>One</li></ul>',
        "attribute br clear": f'<img src="{PNG}" align="left">Text<br clear="all">below',
        "attribute hidden": "<p hidden>secret</p><p>shown</p>",
        "attribute dir": '<p dir="rtl">Total 42</p><p dir="ltr">Total 42</p><p dir="auto">Total 42</p>',
        "attribute col": '<table border="1"><col width="80"><col align="right"><tr><td>1</td><td>2</td></tr></table>',
        "attribute col span": '<table border="1"><colgroup><col span="2" width="90"></colgroup><tr><td>1</td><td>2</td></tr></table>',
        "attribute body": ("", "<p>x</p>"),
    }
    # Selectors.
    base = '<table class="f"><thead><tr><th>Item</th><th class="n">Price</th></tr></thead><tbody><tr class="r"><td>Seat</td><td class="n">310</td></tr><tr><td id="i">Bag</td><td class="n" data-k="v">45</td></tr><tr><td>Meal</td><td>12</td></tr></tbody></table><p>One</p><p>Two <b>three</b></p>'
    for selector in [
        "td",
        "*",
        ".n",
        "#i",
        "td.n",
        ".f td",
        ".f > tbody",
        "tr + tr",
        "p ~ p",
        "td:first-child",
        "td:last-child",
        "tr:nth-child(even)",
        "tr:nth-child(odd) td",
        "tr:nth-child(3n+1)",
        "td:nth-child(2)",
        "b:only-child",
        "[data-k]",
        '[data-k="v"]',
        "td, th",
        "tr:not(.r)",
        "p:first-of-type",
        "p:last-of-type",
        "tr:nth-of-type(2)",
        "tr:nth-last-child(1)",
        "td:empty",
        ":root",
        "html",
        "body",
        "tbody tr:last-child td",
        '[class^="n"]',
        '[class*="n"]',
        "p::first-line",
        "p::first-letter",
        ":is(td,th)",
        ":where(td)",
    ]:
        found[f"selector {selector}"] = (f"{selector}{{color:#a33;font-weight:bold}}", base)
    found |= {
        "important": (".a{color:red!important}#b{color:blue}", '<p class="a" id="b">x 1</p>'),
        "order": (".a{color:red}.b{color:blue}p{color:green}", '<p class="b a">x 1</p>'),
        "print": ("@media print{p{color:#a33}}@media screen{p{display:none}}", "<p>Paid 1</p>"),
        "print and screen": ("@media screen, print{p{color:#a33}}@media all{p{margin:0}}", "<p>Paid 1</p>"),
        "counter": (
            'ol{counter-reset:s;list-style:none}li{counter-increment:s}li::before{content:counter(s) ". "}',
            "<ol><li>One</li><li>Two</li></ol>",
        ),
        "counters": (
            'ol{counter-reset:s;list-style:none}li::before{counter-increment:s;content:counters(s,".") " "}',
            "<ol><li>One<ol><li>Inner</li></ol></li><li>Two</li></ol>",
        ),
        "after": (
            'p::after{content:""}b::after{content:" \\2014  end"}i:before{content:\'x\'}',
            "<p>One <b>two</b> <i>three</i></p>",
        ),
        "attr": ("p::after{content:attr(title)}", '<p title="shown">One</p>'),
        "none": ("p::before{content:none}", "<p>One</p>"),
        "quotes": ("p::before{content:open-quote}p::after{content:close-quote}", "<p>One</p>"),
        "clearfix": (
            '.c::after{content:"";display:table;clear:both}.l{float:left}',
            '<div class="c"><div class="l">left 1</div></div><p>below</p>',
        ),
        "clearfix block": (
            '.c::after{content:"";display:block;clear:both}.l{float:left;width:50%}',
            '<div class="c"><div class="l">left 1</div><div class="l">right 2</div></div><p>below</p>',
        ),
        "sticky head": (
            "thead{display:table-header-group}tfoot{display:table-footer-group}tr{page-break-inside:avoid}td{padding:9px;border:1px solid #999}",
            "<table><thead><tr><th>No.</th><th>Item</th></tr></thead><tbody>"
            + "".join(f"<tr><td>{n}</td><td>Item {n}</td></tr>" for n in range(1, 60))
            + "</tbody></table>",
        ),
        "long text": "".join(f"<p>{n}. {LONG * 3}</p>" for n in range(1, 40)),
        "long list": "<ul>" + "".join(f"<li>{n}. {LONG}</li>" for n in range(1, 70)) + "</ul>",
        "long blocks": "".join(
            f'<div style="page-break-inside:avoid;border:1px solid #333;padding:20px;margin:10px 0"><h3>Leg {n}</h3><p>{LONG}</p></div>'
            for n in range(1, 14)
        ),
        "watermark": '<div style="position:relative"><div style="position:absolute;top:80px;left:60px;transform:rotate(-30deg);font-size:60px;color:rgba(0,0,0,.1)">PAID</div>'
        + f"<p>{LONG}</p>" * 4
        + "</div>",
        "address": '<div style="display:flex;justify-content:space-between;align-items:flex-start"><div><strong>Bill to</strong><br>Ada Example<br>1 Main Street</div><div style="text-align:right"><h1 style="margin:0">INVOICE</h1><p>#0417</p></div></div>',
        "wide table": '<table border="1"><tr>'
        + "".join(f"<td>Column {n} 1,250.00</td>" for n in range(1, 14))
        + "</tr></table>",
        "long word": '<table border="1"><tr><td>' + "X" * 70 + "</td><td>$200.00</td></tr></table>",
        "wide block": '<div style="width:1000px;background:#eef">Left 1<div style="text-align:right">Right 2</div></div>',
    }
    # Images and drawings.
    for kind in ["png", "png-alpha", "png-palette", "png-gray", "jpeg", "webp", "webp-srgb", "gif"]:
        found[f"image {kind}"] = f'<img src="{picture(kind)}" width="120" height="80" alt=""><p>after</p>'
    coded = base64.b64encode(SVG.encode()).decode()
    found |= {
        "image svg": f'<img src="data:image/svg+xml;base64,{coded}" width="120" alt="">',
        "image svg text": '<img src="data:image/svg+xml;utf8,'
        + SVG.replace('"', "'")
        .replace("#", "%23")
        .replace("</svg>", "<text x='48' y='38' font-family='Arial' font-size='9'>Acme 1</text></svg>")
        + '" alt="">',
        "image network": '<p><img src="https://images.example.com/a.png" alt="Logo"> after</p><p><img src="https://images.example.com/a.png" width="80" height="30" alt="Logo"> after</p><p><img src="https://images.example.com/b.png"> after</p>',
        "image display": f'<div><img src="{PNG}" style="display:block;margin:0 auto" alt=""></div><p>after</p>',
        "svg shapes": '<svg width="300" height="120" viewBox="0 0 300 120"><rect x="5" y="5" width="60" height="40" fill="#cde" stroke="#333" stroke-width="2"/><rect x="75" y="5" width="60" height="40" rx="8" fill="none" stroke="#a33"/><circle cx="170" cy="25" r="20" fill="#7c5"/><ellipse cx="230" cy="25" rx="28" ry="16" fill="#fc0"/><line x1="5" y1="70" x2="290" y2="70" stroke="#333" stroke-width="1"/><polyline points="5,110 40,80 80,100 120,76" fill="none" stroke="#06c" stroke-width="3" stroke-linecap="round" stroke-linejoin="round"/><polygon points="150,110 180,76 210,110" fill="#a3a"/><path d="M230 110 q20 -40 50 -10 z" fill="#0a7" fill-opacity=".5"/></svg>',
        "svg group": '<svg width="120" height="60"><g fill="#06c" stroke="#333" stroke-width="2" transform="translate(10,5)"><rect width="30" height="30"/><circle cx="60" cy="15" r="12"/></g><g opacity=".5"><rect x="80" width="30" height="30" fill="red"/></g></svg>',
        "svg gradient": '<svg width="120" height="60"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#0a7"/><stop offset="100%" stop-color="#07a" stop-opacity=".5"/></linearGradient></defs><rect width="100" height="50" fill="url(#g)"/></svg>',
        "svg dashed": '<svg width="120" height="60"><path d="M0 10H100" stroke="#333" stroke-width="2" stroke-dasharray="6 4"/><path d="M10 50L60 20 110 50" fill="none" stroke="#a33" stroke-width="4"/></svg>',
        "svg text": '<svg width="300" height="60"><text x="10" y="25" font-size="18" fill="#333">Total 1,250.00</text><text x="150" y="50" text-anchor="middle" font-family="Open Sans" font-weight="700" font-size="14">Seat 14C</text></svg>',
        "svg rules": '<svg width="200" height="60" shape-rendering="crispEdges"><path d="M0 0h4v40h-4zM8 0h2v40h-2zM14 0h6v40h-6zM24 0h2v40h-2z" fill="#000" fill-rule="evenodd"/></svg>',
        "svg styled": ".s{fill:#06c;stroke:#333;stroke-width:2px}"
        and (
            ".s{fill:#06c;stroke:#333;stroke-width:2px}",
            '<svg width="100" height="50"><rect class="s" x="5" y="5" width="60" height="30"/></svg>',
        ),
        "svg filtered": '<svg width="90" height="90" style="filter:invert(1)"><rect width="90" height="90" fill="white"/></svg>',
        "svg block": '<svg width="24" height="24" viewBox="0 0 24 24" style="display:block;margin:0 auto" fill="currentColor"><path d="M12 2l9 20H3z"/></svg>',
        "svg use": '<svg width="100" height="40"><defs><circle id="d" r="8"/></defs><use href="#d" x="20" y="20"/><use href="#d" x="60" y="20" fill="red"/></svg>',
        "svg clip": '<svg width="100" height="50"><clipPath id="c"><circle cx="25" cy="25" r="20"/></clipPath><rect width="50" height="50" fill="#06c" clip-path="url(#c)"/></svg>',
    }
    # Which font a character comes from depends on the family and the style around it.
    parts = {name: f"<p>{text}</p>" for name, text in SCRIPTS.items()}
    parts["punctuation"] = "<p>“Yes” – it’s … • 5 — ‘ok’ €5 ™</p><p>–</p><p>— €7 …</p><p>• 1,250.00</p>"
    # Each sign alone, among letters and before a number: another one in the line can change its font.
    parts |= {f"sign {sign}": f"<p>A {sign} b</p><p>{sign}</p><p>{sign}1,250.00</p>" for sign in SIGNS}
    for family in ["Open Sans", "Manrope", "Arial", "serif", "sans-serif", "monospace", "system-ui"]:
        for style in ["", "font-weight:700", "font-style:italic", "font-weight:700;font-style:italic"]:
            for name, text in parts.items():
                if "italic" in style and family not in ("Open Sans", "Arial"):
                    continue
                found[f"in {family} {style}: {name}"] = (
                    f"<div style=\"font-family:'{family}';{style}\">{text}</div>".replace(
                        f"'{family}'",
                        family
                        if family in ("serif", "sans-serif", "monospace", "system-ui")
                        else f"'{family}'",
                    )
                )
    for family in [
        "'Open Sans'",
        "Manrope",
        "Arial",
        "serif",
        "monospace",
        "system-ui",
        "FreeSans",
        "FreeSerif",
        "FreeMono",
        "cursive",
    ]:
        for weight in range(100, 1000, 100):
            found[f"{family} weight {weight}"] = (
                f'<p style="font-family:{family};font-weight:{weight}">{LONG} 9,876.50</p>'
            )
        found[f"{family} bolder"] = (
            f'<p style="font-family:{family};font-weight:600">{LONG} <b>9,876.50 {LONG}</b> <b><strong>{LONG}</strong></b></p>'
        )
    found |= {
        "list first": "<ul><li><ul><li>Inner 1</li></ul></li><li>Two</li></ul>",
        "rule first": "<ul><li><hr></li><li>Two</li></ul>",
        "table first": "<ul><li><table><tr><td>Cell 1</td></tr></table></li><li>Two</li></ul>",
        "inline first": f'<ul><li><b>One</b> 1</li><li><img src="{PNG}" width="30" height="20" alt=""> Two</li><li> {SVG}</li></ul>',
    }
    # Languages and scripts.
    words = {
        "en": "Total due: 1,250.00",
        "de": "Gesamtbetrag: 1.250,00 € – Größe",
        "fr": "Montant dû : 1 250,00 € à régler",
        "es": "¿Total? 1.250,00 €",
        "it": "Totale è 1.250,00 €",
        "pt": "Não há valor",
        "nl": "IJsland totaal",
        "pl": "Łódź żółć 12,00 zł",
        "cs": "Příliš žluťoučký",
        "tr": "İstanbul ısı ığdır",
        "sv": "Återbäring åäö",
        "ro": "Ștefan țară",
        "hu": "Árvíztűrő",
        "vi": "Tổng cộng tiền",
        "ru": "Итого к оплате",
        "uk": "Їжак сплачено",
        "el": "Σύνολο ΰ",
        "he": "סך הכל 42",
        "ar": "المبلغ الإجمالي 42",
        "fa": "مبلغ کل ۴۲",
        "ur": "کل رقم 42",
        "hi": "कुल राशि ₹42 क्षेत्र",
        "mr": "एकूण रक्कम",
        "bn": "মোট পরিমাণ",
        "ta": "மொத்த தொகை",
        "gu": "કુલ રકમ",
        "pa": "ਕੁੱਲ ਰਕਮ",
        "te": "మొత్తం",
        "kn": "ಒಟ್ಟು",
        "ml": "ആകെ",
        "th": "ยอดรวมทั้งหมด",
        "ja": "合計金額 請求書 カタカナ ひらがな",
        "zh": "总金额 发票",
        "zh-CN": "总金额 发票",
        "zh-TW": "總金額 發票",
        "ko": "총 금액 영수증",
        "ka": "სულ",
        "hy": "Ընդամենը",
        "am": "ጠቅላላ",
        "id": "Jumlah total",
        "da": "Beløb æøå",
        "fi": "Yhteensä",
        "nb": "Beløp",
        "af": "Totaal",
        "sw": "Jumla",
        "ms": "Jumlah",
        "tl": "Kabuuan",
        "hr": "Ukupno čćžšđ",
        "sk": "Spolu ľščťž",
        "sl": "Skupaj",
        "bg": "Общо",
        "sr": "Укупно",
        "lt": "Iš viso ąčęė",
        "lv": "Kopā āčēģ",
        "et": "Kokku õäöü",
        "ca": "Total l·l",
        "ga": "Iomlán",
    }
    for language, text in words.items():
        found[f"language {language}"] = (
            f'<div lang="{language}"><p>{text}</p><p><b>{text}</b> <i>{text}</i></p><table><tr><td>{text}</td><td>42</td></tr></table></div>'
        )
        found[f"language {language} uppercase"] = (
            f'<p lang="{language}" style="text-transform:uppercase">{text}</p>'
        )
    found |= {
        "signs emoji": "<p>😀 ✈️ 🎫 🇮🇳 👍🏽 👩‍💻 1️⃣ ❤️ ✅ ⚠️ 📍 🔒 ⭐ ☀️</p>",
        "signs spaces": "<p>a&nbsp;b&thinsp;c&#8239;d&ensp;e soft&shy;hyphen zero&#8203;width</p>",
        "signs rare": "<p>Employee 𠮷田 𝐀𝐁 ﬁ ﬂ</p>",
        "signs marks": "<p>e\u0301 n\u0303 o\u0308 a\u030a</p>",
    }
    return found


def documents() -> dict[str, tuple[str, dict]]:
    found: dict[str, tuple[str, dict]] = {}
    base = 'body{margin:20px;font:14px/1.5 "Open Sans",sans-serif}'

    def add(
        name: str, css: str, body: str, options=None, head="", start="<!doctype html>", base=base
    ) -> None:
        found[name] = (
            f'{start}<html lang="en"><head><meta charset="utf-8"><title>Sample</title>{head}<style>{base}{css}</style></head><body>{body}</body></html>',
            {"preferCssPageSize": True, **(options or {})},
        )

    for groups, declarations in rules():
        for group in groups:
            for declaration in declarations:
                add(f"{group} | {declaration[:70]}", *place(group, declaration))
    for name, body in structures().items():
        add(name, *(body if isinstance(body, tuple) else ("", body)))
    text = "".join(f"<p>{n}. {LONG}</p>" for n in range(1, 50))
    for rule in [
        "size:A4",
        "size:A5",
        "size:A3",
        "size:Letter",
        "size:Legal",
        "size:A4 landscape",
        "size:landscape",
        "size:portrait",
        "size:auto",
        "size:A4 portrait",
        "size:80mm 200mm",
        "size:4in 6in",
        "size:210mm 297mm",
        "size:595pt 842pt",
        "margin:20mm",
        "margin:0",
        "margin:0.5in 1in",
        "margin:10mm 12mm 14mm 16mm",
        "margin-top:30mm",
        "margin-left:1in;margin-right:0;margin-bottom:2cm",
        "size:A4;margin:0",
        "margin:48px",
        "margin:36pt",
        "marks:crop",
        "margin:5%",
        "SIZE:Landscape",
    ]:
        for prefer in (True, False):
            add(
                f"page {rule} {prefer}",
                f"@page{{{rule}}}",
                text,
                {"preferCssPageSize": prefer, "format": "Letter"},
            )
    for rule in ["A4", "210mm 297mm", "A5", "Letter", "Legal", "A3", "A4 landscape", "80mm 200mm", "4in 6in"]:
        add(f"page {rule} on A4", f"@page{{size:{rule}}}", text, {"preferCssPageSize": False})
    for css in [
        "@page:first{margin-top:60mm}",
        "@page{margin:20mm}@page:first{margin:40mm}",
        '@page{margin:20mm;@bottom-right{content:"Page " counter(page) " of " counter(pages);font-size:10px}}',
        '@page{margin:20mm;@bottom-center{content:counter(page)}@top-left{content:"Invoice 7";color:#666;font-size:9pt}@top-right{content:"x"}@bottom-left{content:"y"}@top-center{content:"z"}}',
        "@page:left{margin-left:40mm}",
        "@page{background:#eef}",
    ]:
        add(f"page {css}", css, text)
    for options in [
        {"format": "A4"},
        {"format": "Legal"},
        {"format": "Letter"},
        {"margin": {"top": "20mm", "left": "0.5in", "right": "1cm", "bottom": "30px"}},
        {"margin": {"top": "32.1mm", "bottom": "17.7mm"}, "format": "Letter"},
    ]:
        add(f"options {json.dumps(options)}", "", text, options)
    # Without a font of its own, a document has the one of the browser.
    plain = "".join(f"<p>A {sign} b</p><p>{sign}</p><p>{sign}1,250.00</p>" for sign in SIGNS)
    parts = {"signs": plain, "bold signs": f"<div style='font-weight:700'>{plain}</div>"}
    parts |= {name: f"<p>{text}</p><p><b>{text}</b></p>" for name, text in SCRIPTS.items()}
    parts["text"] = (
        f"<h1>Invoice</h1><p>{LONG} <b>9,876.50</b> <i>due</i></p><ul><li>One<li>Two</ul><table border=1><tr><th>Seat<td>14C</table>"
    )
    for name, body in parts.items():
        add(f"no font {name}", "", body, base="")
    add("quirks", "", "<table><tr><td>x</td></tr></table><p>y</p>", start="")
    add(
        "transitional",
        "",
        "<p>y</p>",
        start='<!DOCTYPE html PUBLIC "-//W3C//DTD XHTML 1.0 Transitional//EN" "http://www.w3.org/TR/xhtml1/DTD/xhtml1-transitional.dtd">',
    )
    for head in [
        '<meta name="viewport" content="width=device-width,initial-scale=1">',
        '<meta name="color-scheme" content="light only">',
        '<meta name="color-scheme" content="light">',
        '<meta http-equiv="Content-Type" content="text/html; charset=utf-8">',
        '<meta http-equiv="X-UA-Compatible" content="IE=edge">',
        '<meta name="description" content="x">',
        '<link rel="icon" href="x.png">',
        '<link rel="preconnect" href="https://fonts.example.com">',
        '<base href="https://example.com/">',
        '<style media="screen">p{display:none}</style>',
        '<style media="print">p{color:#a33}</style>',
        '<style type="text/css">p{color:#a33}</style>',
        '<style type="text/plain">p{display:none}</style>',
        '<link rel="stylesheet" media="screen" href="x.css">',
    ]:
        add(f"head {head}", "", "<p>Paid 1</p>", head=head)
    return found


if __name__ == "__main__":
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    names = {}
    for name, (html, options) in documents().items():
        given = json.dumps(options)
        # Named by what it is, so that a reference stays right when others are added.
        file = hashlib.sha1((html + given).encode()).hexdigest()[:12]
        (out / f"{file}.html").write_text(html)
        (out / f"{file}.json").write_text(given)
        names[file] = name
    (out / "names.jsn").write_text(json.dumps(names, indent=0, ensure_ascii=False))
    print(len(names), "samples")
