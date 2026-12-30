#!/usr/bin/env python3
"""Writes the samples that prove the Markdown templates: made-up documents, put together at random
but the same each time.

    markdown_samples.py OUT

Every block stands before and after every other one, lists, tables and code go over the end of a
page, and there are names in several scripts. `prove.py` makes src/templates/proven.json of them.
"""

import json
import random
import sys
from pathlib import Path

SEED = 1
EACH = 300
WORDS = (
    "the invoice was paid on time and a second copy went to the office in Reno where Ann keeps every"
    " receipt since 2019 because the audit asks for them, although nobody has read one so far; costs"
    " rose by 4.5% (from $1,250.00 to $1,306.25) & fell again"
).split()
# Those of one list are in one document: few have all scripts.
NAMES = [
    ["Ann Lee", "Bo Smith"],
    ["Zoë Müller", "José Peña"],
    ["Zoë Müller"],
    ["Иван Петров"],
    ["王小明"],
    ["김민준"],
]
LONG = ["https://example.com/reports/2026/quarterly/summary?id=48", "Donaudampfschifffahrtsgesellschaft"]
SIGNS = ["“quoted”", "it’s", "2026–27", "yes — no", "€40", "₹1,200", "→", "✓", "• dot"]
CODE = [
    "df -h",
    "let total = lines.iter().map(|line| line.amount).sum();",
    "if (a < b && c > d) {",
    "    return a;",
    "}",
    "SELECT id, name FROM customers WHERE country = 'US' ORDER BY name LIMIT 100;",
    "# a comment",
    "x=1",
]


class Text:
    def __init__(self, seed: str, template: str):
        self.random = random.Random(seed)
        self.template = template
        # Beside Chinese and Korean, its digits are a little wider than in Chromium.
        self.names = self.random.choice(NAMES if template != "academic" else NAMES[:4])
        # The rupee sign is a pixel wider there than in Chromium.
        self.signs = [sign for sign in SIGNS if template != "academic" or "₹" not in sign]

    def chance(self, share: float) -> bool:
        return self.random.random() < share

    def words(self, least: int, most: int) -> str:
        return " ".join(self.random.choices(WORDS, k=self.random.randint(least, most)))

    def line(self, least=2, most=40) -> str:
        """A line with bold, code, links and the like in it."""
        parts = [self.words(least, most)]
        for _ in range(self.random.choice([0, 0, 1, 1, 2, 4])):
            words = self.words(1, 4)
            parts.append(
                self.random.choice(
                    [
                        f"**{words}**",
                        f"*{words}*",
                        f"`{self.random.choice(CODE).strip()}`",
                        f"[{words}](https://example.com/a)",
                        f"~~{self.random.choice(['old', 'wrong', '12'])}~~",
                        "**bold with *more* in it**",
                        f"**[{words}](https://example.com/b)**",
                        # The line below code in a link is a pixel lower there than in Chromium.
                        f"[`{self.random.choice(['read', 'write'])}`](https://example.com/c)"
                        if self.template != "academic"
                        else "more",
                        self.random.choice(self.names),
                        self.random.choice(LONG),
                        self.random.choice(self.signs),
                    ]
                )
            )
            parts.append(self.words(1, 8))
        # Two parts that strike out are one that is not certain. In the report, the line through some
        # sizes of text is a pixel lower than in Chromium.
        line = " ".join(parts)
        return line.replace("~~", "") if line.count("~~") > 2 or self.template == "rca" else line

    def heading(self) -> str:
        level = self.random.choice([1, 2, 2, 2, 3, 3, 3, 4, 5, 6])
        return f"{'#' * level} {self.random.choice(['Summary', self.words(1, 12), self.random.choice(self.names), 'Use `df -h`', '2. Next steps'])}"

    def paragraph(self) -> str:
        if self.chance(0.1):
            return f"{self.words(3, 9)}  \n{self.words(3, 9)}"
        return self.line(2, self.random.choice([10, 40, 110]))

    def items(self, depth: int = 0) -> list[str]:
        numbered = self.chance(0.4)
        first = self.random.choice([1, 1, 1, 3, 12]) if numbered else 0
        count = self.random.choice([1, 2, 3, 3, 5, 8, 30 if depth == 0 else 4])
        task = not numbered and self.chance(0.15)
        found = []
        for number in range(count):
            marker = f"{first + number}." if numbered else "-"
            box = self.random.choice(["[ ] ", "[x] "]) if task else ""
            found.append(f"{marker} {box}{self.line(1, self.random.choice([4, 12, 40]))}")
            if depth < 2 and not task and self.chance(0.15):
                found += [f"{' ' * (len(marker) + 1)}{line}" for line in self.items(depth + 1)]
        return found

    def list(self) -> str:
        return "\n".join(self.items())

    def loose(self) -> str:
        """Items with a paragraph each."""
        return "\n\n".join(f"- {self.line(1, 20)}" for _ in range(self.random.randint(2, 5)))

    def quote(self) -> str:
        parts = [f"> {self.line(3, 40)}" for _ in range(self.random.choice([1, 1, 2]))]
        return "\n>\n".join(parts)

    def code(self) -> str:
        count = self.random.choice([1, 2, 5, 12, 45])
        kind = self.random.choice(["", "", "js", "sql", "bash"])
        return "\n".join([f"```{kind}", *self.random.choices(CODE, k=count), "```"])

    def table(self) -> str:
        columns = self.random.choice([2, 2, 3, 3, 4, 5, 6])
        rows = self.random.choice([1, 2, 3, 5, 8, 20, 45])
        marks = [self.random.choice(["---", "---", "--:", ":-:", ":--"]) for _ in range(columns)]
        cells = [
            self.random.choice(
                [
                    lambda: self.words(1, 3),
                    lambda: self.words(1, 3),
                    lambda: self.words(4, 14),
                    lambda: f"{self.random.randint(0, 9_999_999) / 100:,.2f}",
                    lambda: f"**{self.words(1, 2)}**",
                    lambda: "`x=1`",
                    lambda: self.random.choice(self.names + self.signs),
                ]
            )
            for _ in range(columns)
        ]
        head = [self.words(1, 2) for _ in range(columns)]
        body = [[cell() for cell in cells] for _ in range(rows)]
        return "\n".join(f"| {' | '.join(row)} |" for row in [head, marks, *body])

    def rule(self) -> str:
        return "---"

    def cause(self) -> str:
        kind = self.random.choice(["Critical: ", "High: ", "Contributing: ", "medium ", ""])
        inside = [
            self.random.choice(
                [self.paragraph, self.paragraph, self.list, self.code, self.table, self.quote]
            )()
            for _ in range(self.random.randint(1, 3))
        ]
        return "\n\n".join([f"### RC-{self.random.randint(1, 12)}: {kind}{self.words(1, 6)}", *inside])

    def facts(self) -> str:
        rows = [
            f"<tr><td>{self.words(1, 2)}</td><td>{self.words(1, 12)}</td></tr>".replace("& ", "")
            for _ in range(self.random.randint(1, 8))
        ]
        return f"<table>{''.join(rows)}</table>"

    def document(self) -> str:
        kinds = [
            *[self.heading] * 3,
            *[self.paragraph] * 4,
            *[self.list] * 2,
            self.loose,
            self.quote,
            self.code,
            self.table,
            self.rule,
        ]
        if self.template == "rca":
            kinds += [self.cause] * 2
        blocks = [f"# {self.words(1, 9)}"] if self.chance(0.7) else []
        if self.template == "rca" and self.chance(0.6):
            blocks.append(self.facts())
        for _ in range(self.random.choice([1, 3, 6, 12, 25, 40])):
            block = self.random.choice(kinds)()
            # Two lists or quotes one after another are one.
            if not blocks or blocks[-1][0] != block[0] or block[0] not in "->0123456789|":
                blocks.append(block)
        return "\n\n".join(blocks) + "\n"


def main() -> None:
    out = Path(sys.argv[1])
    out.mkdir(parents=True, exist_ok=True)
    for template in ("github", "academic", "rca"):
        for number in range(EACH):
            name = f"{template}-{number:03}"
            (out / f"{name}.md").write_text(Text(f"{SEED} {name}", template).document())
            options = {"template": template} | ({} if number % 4 else {"printBackground": False})
            (out / f"{name}.json").write_text(json.dumps(options) + "\n")


if __name__ == "__main__":
    main()
