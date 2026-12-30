# pdf-maker

HTML and Markdown to PDF without a browser, as a Rust library. The engine is
[Fagus](https://github.com/nforst/fagus), pinned to the commit of release
v1.5.1. The service around it is in [`../server`](../server).

```rust
let mut renderer = Renderer::new(fonts, None)?;
let rendered = renderer.render(html, &PageOptions::default(), limits)?;
```

The feature `worker` adds the life of a process that renders one document
(`../isolation`).

Over HTTP a result says more than with pdf-worker:

| Answer                    | Meaning                                                                       |
| ------------------------- | ----------------------------------------------------------------------------- |
| `422 needs_browser`       | This document would not look as in Chromium. `reasons` lists why.             |
| `503 browser_unavailable` | The same, and the browser worker that should have rendered it did not answer. |
| header `X-PDF-Renderer`   | `fagus`, or `chromium` for a document that was passed on                      |
| header `X-PDF-Warnings`   | What is missing in the PDF, such as `resource_not_loaded=1`                   |

## When a document needs a browser

A PDF looks like its HTML in Chromium, or this service does not make it. It
decides that four times:

1. **By its template.** A document is drawn only when it is built like one of
   the _proven templates_: the same options and style sheets, elements of the
   same kinds in the same order, and no longer words, more rows, other scripts or
   more pages than in the samples that were compared with Chromium. Our three
   Markdown templates are proven. [Prove your own](#prove-a-template).
2. **By its parts.** It lists what the document is made of: elements,
   attributes, selectors, and each property with the kind of its value. All of
   it must be in [`accepted.txt`](src/render/accepted.txt), which holds what the
   designs in `fidelity/` hold. CSS that cannot be read is refused.
3. **By the engine.** Any complaint of the engine is a reason to refuse.
4. **By the finished PDF.** It is read back with another library. Each page must
   have the right size. Each element must show exactly its text, its marker and
   its image, whole, visible and in its place, and nothing else may be there.
   Two more layouts with slightly other spaces show whether a line ends within a
   pixel of the edge, where Chromium may end it a word earlier or later. Such a
   text is refused, unless a sample had it too.

Each reason has a code and names of HTML and CSS. It never holds words of the
document.

| Code                                                           | Meaning                                                                                                                  |
| -------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| `template_not_proven`                                          | No template file has this part, such as `element html>body>p` or `pages`                                                 |
| `not_verified`                                                 | Nobody has compared this with Chromium, such as `block backdrop-filter blur(<length>)`                                   |
| `css_not_read`                                                 | A mistake in a style sheet, or a rule such as `@supports` or `@layer`                                                    |
| `selector_not_verified`                                        | `:not()`, `:is()`, `:hover` and other selectors that the check cannot follow                                             |
| `markdown_not_verified`                                        | The parsers of the two workers may read this Markdown in different ways                                                  |
| `element_not_verified`, `media_not_verified`                   | A linked style sheet, or a media query on more than `print` and `screen`                                                 |
| `text_not_known`                                               | Text that the CSS makes in a way that the check cannot follow                                                            |
| `cut_by_page`                                                  | The items of a flex or grid container are on two pages, or a page ends after the first or before the last line of a text |
| `cut_by_line`                                                  | A link or other underlined text goes on in the next line                                                                 |
| `proof_failed`                                                 | The PDF lacks a text or an image, has one too many, or a page of the wrong size                                          |
| `too_complex`                                                  | More than 100 elements in one another, or more rules than are worth the time                                             |
| `font_name`                                                    | `Open Sans SemiBold` as a family (use `font-weight: 600`)                                                                |
| `svg_text`, `image_not_read`                                   | An SVG with text in a font that is not certain, or that cannot be read                                                   |
| `several_east_asian_languages`                                 | Japanese and Chinese in one document                                                                                     |
| `light_text_without_background`, `background_kept_by_document` | Colors that Chromium changes with `printBackground: false`                                                               |

Other codes, such as `font_missing_glyph`, come from the engine.

`needs_browser` is final: the same document gets the same answer. The service can
pass such documents on to a worker with Chromium instead. Set
`BROWSER_WORKER_URL` to the address of a `pdf-worker`, or
`BROWSER_WORKER_FUNCTION` to the name of a Lambda function that runs one, which
is invoked with the role of the task (`lambda:InvokeFunction`). Its PDFs keep to
the same limits, and its refusals come back as they are.

Scripts, and images on the network, are missing in the PDF of both workers.
They are therefore only a warning (`script_not_run`, `resource_not_loaded`).

### Prove a template

```bash
export PDF_IMAGE=ghcr.io/piyush-gambhir/pdf-everything:0.3.0
uv run --with-requirements service/fidelity/requirements.txt \
  python service/fidelity/prove.py SAMPLES templates/receipt.json \
  --pdf-maker service/fidelity/pdf-maker.sh
```

`SAMPLES` is a folder of documents as your product makes them (`NAME.html`, with
the options in `NAME.json`) and made-up data: the shortest and longest values,
each optional block with and without, each script, and tables that end on, before
and after the end of a page. A few hundred are a good number.

The command renders all with the Chromium worker and with this one, and compares
them letter by letter, with their pictures, bar codes and QR codes. It writes the
file only when no document that this worker draws is different, and lists what
was. The file has hashes and bounds, and no text. It counts for one version of
the engine, the fonts and the renderer: after an update, prove again. The service
says in its log at the start which files are for another version.

Put the files into a folder and name it in `TEMPLATES_DIR`. To test a finished
file with documents that it has not seen, run
`TEMPLATES_DIR=templates service/fidelity/pdf-maker.sh check DOCUMENTS OUT`.

`ACCEPT_UNPROVEN_TEMPLATES=true` skips the first step and the look at the line
ends. Then every document is drawn whose parts are accepted one by one. **Some of
these PDFs will differ from Chromium**, with a word on another line or a row on
another page.

### Accept something new

1. Add it to `fidelity/samples.py`, or write a design into `fidelity/designs`.
2. Run `sh fidelity/renew.sh`, which renders the new designs with Chromium.
3. Run `pdf-maker.sh try designs OUT` in `fidelity`, then
   `fidelity/accept.py list fidelity/designs OUT fidelity/references`. It writes
   `accepted.txt`, and fails if a design looks different.

## Fidelity

```bash
docker run --rm --detach --publish 127.0.0.1:8010:8010 \
  --env ACCEPT_UNPROVEN_TEMPLATES=true pdf-everything:local
uv run --with-requirements service/fidelity/requirements.txt \
  python service/fidelity/compare.py http://localhost:8010
```

The service must have no browser worker for this, and `ACCEPT_UNPROVEN_TEMPLATES=true`:
the designs are no templates.

`src/templates/proven.json` is the proof of the Markdown templates. After a change of
them, of the engine or of the fonts, make it again:

```bash
python service/fidelity/markdown_samples.py SAMPLES
uv run --with-requirements service/fidelity/requirements.txt \
  python service/fidelity/prove.py SAMPLES service/crates/pdf-maker/src/templates/proven.json \
  --pdf-maker service/fidelity/pdf-maker.sh
```

`service/fidelity/designs` holds the test documents, with made-up text only, and
`service/fidelity/references` their PDFs from the Chromium worker, with the image and
the hash of every file in `origin.json`. The test compares every letter, its
place and its shape, every image, and each page as a whole. `expected.json`
names the designs that must be refused, and any limit of its own a design has,
with the reason. The pages are left side by side in `service/fidelity/out`.

`service/fidelity/test_compare.py` shows that the test can fail: it hides a total, a
logo and a ticket code, and changes a digit and a letter of a name.

The designs `accept-*` come from `samples.py`, one small document for each
property and value, and `mixed-*` from `mixed.py`, invoices put together at
random. `accept.py` chooses which of them are needed.

After a change of the Chromium image, renew the references:

```bash
sh service/fidelity/renew.sh ghcr.io/piyush-gambhir/pdf-everything-pdf-worker:<tag>
```
