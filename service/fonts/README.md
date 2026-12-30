# Fonts

The images carry the same fonts as the Chromium image, because both must
draw a document alike. `build.py` makes the set from the Alpine packages that
image installs; the Docker build runs it and checks the result against
`SHA256SUMS`, so the same input gives the same PDF on every machine.

| Fonts                         | Licence                                                           |
| ----------------------------- | ----------------------------------------------------------------- |
| Noto Sans CJK, Noto Serif CJK | SIL OFL 1.1 (`licences/Noto-CJK-OFL.txt`)                         |
| Noto Color Emoji              | SIL OFL 1.1 (`licences/Noto-Emoji-OFL.txt`)                       |
| Manrope                       | SIL OFL 1.1 (`licences/Manrope-OFL.txt`)                          |
| Open Sans                     | Apache 2.0 (`licences/Apache-2.0.txt`)                            |
| GNU FreeFont                  | GPL 3 with the font exception (`licences/FreeFont-exception.txt`) |

`crates/pdf-maker/src/render/fonts.rs` says which font a document gets. The rules come from
Chromium itself, asked for the font of every character the set covers:

- Noto Sans CJK stands in for every family that is not installed (Arial,
  Helvetica, Georgia, no family at all) and comes first for missing characters.
  `serif` and `monospace` have their own Noto CJK fonts.
- The language picks the shapes of Chinese characters: Japanese, Korean,
  simplified or traditional. Korean is the default.
- Hindi and Hebrew come from FreeSans, Arabic from FreeMono, Thai from
  FreeSerif, emoji from Noto Color Emoji.

To make the set for local work:

```bash
docker build --target fonts --output fonts/built .
```
