#!/usr/bin/env python3
"""Writes invoices put together at random from what is accepted, two to ten pages each.

    mixed.py OUT SEED COUNT

The samples show that each part is right alone. These show it for parts next to and inside one
another, and for the breaks between lines and pages.
"""

import json
import os
import random
import sys

random.seed(int(sys.argv[2]))
out, count = sys.argv[1], int(sys.argv[3])
os.makedirs(out, exist_ok=True)
R = random.choice
r = random.random
W = "Invoice total seat fare tax paid booking name Priya Sharma flight Dubai London 2026 economy change fee refund policy terms apply before departure please contact us any time with your reference number".split()


def words(a, b):
    return " ".join(R(W) for _ in range(random.randint(a, b)))


def money():
    return f"{random.randint(1, 99999):,}.{random.randint(0, 99):02}"


def col():
    return R(["#333", "#1a2b3c", "#666", "#a33", "#14508c", "#000"])


def bg():
    return R(["#f5f7fa", "#eef", "#fff8e0", "#1a2b3c", "#e8f0e8"])


def ln():
    return R(["4px", "8px", "12px", "16px", "24px", "6pt", "0.5em", "1em", "3mm", "10px", "0", "15px", "7px"])


def box():
    s = []
    if r() < 0.4:
        s.append(f"margin:{ln()} 0")
    if r() < 0.2:
        s.append(f"margin-{R(['top', 'bottom'])}:{ln()}")
    if r() < 0.4:
        s.append(f"padding:{ln()}" + (f" {ln()}" if r() < 0.5 else ""))
    if r() < 0.2:
        s.append(
            f"border:{R(['1px', '2px', '0.5px'])} {R(['solid', 'dashed'])} {R(['#ccc', '#333', '#d0d7de'])}"
        )
    if r() < 0.15:
        s.append(f"border-{R(['top', 'bottom', 'left'])}:{R(['1px', '2px', '3px'])} solid #999")
    if r() < 0.15:
        s.append(f"border-radius:{R(['4px', '8px'])}")
    if r() < 0.2:
        s.append("background:" + R(["#f5f7fa", "#eef", "#fff8e0", "#e8f0e8"]))
    if r() < 0.1:
        s.append(R(["page-break-inside:avoid", "break-inside:avoid"]))
    return s


def txt():
    s = []
    if r() < 0.3:
        s.append(
            "font-size:" + R(["11px", "12px", "13px", "14px", "16px", "9pt", "10pt", "11pt", "0.9em", "20px"])
        )
    if r() < 0.2:
        s.append("line-height:" + R(["1.3", "1.5", "1.6", "18px", "1.2"]))
    if r() < 0.2:
        s.append("color:" + col())
    if r() < 0.15:
        s.append("font-weight:" + R(["600", "700", "bold", "500"]))
    if r() < 0.15:
        s.append("text-align:" + R(["right", "center"]))
    if r() < 0.07:
        s.append("letter-spacing:" + R(["0.5px", "1px", "0.05em"]))
    if r() < 0.07:
        s.append("text-transform:uppercase")
    return s


def st(*parts):
    x = ";".join(sum(parts, []))
    return f' style="{x}"' if x else ""


def inl():
    o = []
    for _ in range(random.randint(1, 4)):
        o.append(
            R(
                [
                    lambda: words(2, 14),
                    lambda: words(2, 14),
                    lambda: f"<b>{words(1, 4)}</b>",
                    lambda: f"<strong>{money()}</strong>",
                    lambda: f"<span{st(txt())}>{words(1, 5)}</span>",
                    lambda: f"<em>{words(1, 3)}</em>",
                    lambda: "<br>",
                    lambda: f'<a href="https://example.com">{words(1, 3)}</a>',
                    lambda: f"<small>{words(1, 6)}</small>",
                    lambda: "₹" + money(),
                ]
            )()
        )
    return " ".join(o)


def table():
    c = random.randint(2, 6)
    n = R([3, 5, 12, 30, 60])
    h = ""
    ts = [
        R(
            [
                "border-collapse:collapse",
                "border-collapse:collapse",
                "border-spacing:0",
                "border-collapse:separate",
            ]
        ),
        R(["width:100%", "width:100%", "width:80%", "width:auto"]),
    ]
    if r() < 0.2:
        ts.append("table-layout:fixed")
    if r() < 0.3:
        ts.append(f"margin:{ln()} 0")
    td = (
        [f"padding:{ln()} {ln()}"]
        + R([[], ["border:1px solid #ccc"], ["border-bottom:1px solid #ddd"], ["border-top:1px solid #ddd"]])
        + (["vertical-align:top"] if r() < 0.3 else [])
    )
    if r() < 0.8:
        h = (
            "<thead><tr"
            + st([f"background:{bg()}"] if r() < 0.4 else [])
            + ">"
            + "".join(f"<th{st(td, ['text-align:left'])}>{words(1, 2)}</th>" for _ in range(c))
            + "</tr></thead>"
        )
    rows = ""
    for i in range(n):
        rs = st(
            (["page-break-inside:avoid"] if r() < 0.1 else [])
            + (["background:#f5f7fa"] if i % 2 and r() < 0.5 else [])
        )
        rows += (
            f"<tr{rs}>"
            + "".join(
                f"<td{st(td, ['text-align:right'] if k == c - 1 else [])}>{money() if k == c - 1 else words(1, R([3, 3, 8, 14]))}</td>"
                for k in range(c)
            )
            + "</tr>"
        )
    f = f'<tfoot><tr><td colspan="{c - 1}">Total</td><td>{money()}</td></tr></tfoot>' if r() < 0.2 else ""
    return f"<table{st(ts, txt())}>{h}<tbody>{rows}</tbody>{f}</table>"


def flex():
    s = [
        "display:flex",
        R(
            [
                "justify-content:space-between",
                "gap:16px",
                "gap:8px;flex-wrap:wrap",
                "align-items:center",
                "align-items:flex-start;gap:12px",
            ]
        ),
    ]
    return (
        f"<div{st(s, box())}>"
        + "".join(
            f"<div{st([R(['flex:1', 'width:40%', 'flex:0 0 120px', 'flex:1 1 auto'])], txt())}>{R([inl, lambda: para(), lambda: '<p>' + inl() + '</p><p>' + inl() + '</p>'])()}</div>"
            for _ in range(random.randint(2, 4))
        )
        + "</div>"
    )


def grid():
    return (
        f"<div{st(['display:grid', R(['grid-template-columns:1fr 1fr', 'grid-template-columns:repeat(3,1fr)', 'grid-template-columns:120px 1fr']), R(['gap:8px', 'gap:12px 20px'])], box())}>"
        + "".join(f"<div{st(box(), txt())}>{inl()}</div>" for _ in range(random.randint(2, 8)))
        + "</div>"
    )


def para():
    return f"<p{st(box() if r() < 0.3 else [], txt())}>{inl()} {words(5, 60)}</p>"


def lst():
    t = R(["ul", "ol"])
    return (
        f"<{t}{st(txt(), [f'padding-left:{R(["18px", "20px", "24px"])}'] if r() < 0.4 else [])}>"
        + "".join(
            f"<li{st([f'margin-bottom:{ln()}'] if r() < 0.3 else [])}>{inl()}</li>"
            for _ in range(random.randint(2, 14))
        )
        + f"</{t}>"
    )


def head():
    h = R(["h1", "h2", "h3", "h4"])
    return f"<{h}{st(txt(), box() if r() < 0.3 else [])}>{words(1, 5)}</{h}>"


def block(d=0):
    return R(
        [
            para,
            para,
            head,
            table,
            flex,
            grid,
            lst,
            lambda: "<hr>",
            lambda: (
                f"<div{st(box(), txt())}>{''.join(block(d + 1) for _ in range(random.randint(1, 4)))}</div>"
                if d < 2
                else para()
            ),
            lambda: f"<div{st(box(), txt())}>{inl()}</div>",
        ]
    )()


for i in range(count):
    page = R(
        [
            "@page{size:A4;margin:0}",
            "@page{size:A4;margin:15mm}",
            "@page{size:Letter;margin:0.5in}",
            "",
            "@page{margin:20mm 15mm}",
        ]
    )
    base = (
        f"body{{margin:{R(['0', '20px', '24px'])};font:{R(['14px', '13px', '12px', '11pt'])}/{R(['1.5', '1.4', '1.6'])} {R(['Open Sans', 'Manrope', 'Arial'])!r},sans-serif;color:{col()}}}"
        + R(["", "*{box-sizing:border-box}", "p{margin:0 0 10px}", "h1,h2,h3{margin:0 0 8px}"])
    )
    html = (
        f'<!doctype html><html lang="en"><head><meta charset="utf-8"><style>{page}{base}</style></head><body>'
        + "\n".join(block() for _ in range(random.randint(4, 14)))
        + "</body></html>"
    )
    n = f"{sys.argv[2]}-{i:03}"
    open(f"{out}/{n}.html", "w").write(html)
    json.dump(
        {"format": "A4", "preferCssPageSize": True, "margin": R([{}, {"top": "10mm", "bottom": "10mm"}])},
        open(f"{out}/{n}.json", "w"),
    )
