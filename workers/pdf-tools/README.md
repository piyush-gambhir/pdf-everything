# pdf-tools

The 17 PDF operations that need no browser, in Rust. It speaks the internal
protocol of [`pdf-core-worker`](../pdf-core-worker), so the gateway in
`backend/` only needs another address. The TypeScript worker stays until this
one has replaced it.

## Run it

```bash
docker build -t pdf-tools workers/pdf-tools
docker run --rm -p 8020:8020 --memory 2g pdf-tools
```

| Variable                     | Default                    | Meaning                                                          |
| ---------------------------- | -------------------------- | ---------------------------------------------------------------- |
| `PORT`                       | `8020`                     | HTTP port                                                        |
| `WORKER_API_TOKEN`           | unset                      | Bearer token for the execute routes                              |
| `MAX_REQUEST_BYTES`          | `157286400`                | Largest request body                                             |
| `MAX_ACTIVE_OPERATIONS`      | `2`                        | Operations at once; more get `503 worker_busy`                   |
| `OPERATION_TIMEOUT_MS`       | `110000`                   | Longest operation, then `504 operation_timeout`                  |
| `MAX_OPERATION_MEMORY_BYTES` | from the container's limit | Most memory for one operation                                    |
| `MAX_OUTPUT_BYTES`           | `268435456`                | Largest result                                                   |
| `FONTS_DIR`                  | `/fonts`                   | The Noto fonts                                                   |
| `PDFIUM_LIBRARY`             | in the image               | The PDFium library; its version and checksum are in `Dockerfile` |

## Use it as a library

`pdf_tools::operations` takes a typed `Operation` and the bytes of files, and
returns a typed `Output`. `Operation::parse` reads the public JSON options with
the names, defaults and limits of the API. Neither knows about HTTP or Base64.

`pool::Pool::run` does the same with limits on time, memory and output, in a
process of its own; drop its future to cancel. `default-features = false`
leaves the pool and the HTTP server out.

## How it works

```text
request -> http.rs -> operations.rs (options) -> pool.rs -> worker process
                                                            sandbox, operation
```

- The process that listens never reads a PDF or an image. Each job gets a
  process of its own that ends with the job, so a file that crashes it, fills
  its memory or never ends hurts no other request, and leaves nothing behind.
- A worker cannot open files, use the network or start programs: Landlock and
  a short list of allowed system calls see to it. Fonts are opened before.
- [PDFium](https://pdfium.googlesource.com/pdfium/) (C++) reads text, in worker
  processes that do nothing else. All else is Rust, with
  [lopdf](https://github.com/J-F-Liu/lopdf) for the PDFs.
- Helvetica is not embedded, as before. A text with characters that it lacks
  is drawn with Noto fonts, of which only the used glyphs are embedded.

Image formats are those of the TypeScript worker: JPEG, PNG, WebP, GIF, TIFF,
AVIF and SVG. Only AVIF needs a C library, libdav1d (BSD licence).

## What differs from pdf-core-worker

Faults that are fixed:

- A watermark in the middle of the page is centred at every angle. It used to
  sit below and left of the centre when turned.
- A watermark or form value in Hindi, Arabic, Chinese and other scripts works.
  A character without a font, such as an emoji, gives `400 bad_request`.
- A file that is no image gives `400 bad_request`, with its number.
- So do a form text that is too long for its field and a choice that the field
  does not offer. The first was `500`.
- A form can be flattened when a tick box has no look for "off".

Pages that are left out:

- `split`, `extract-pages` and `remove-pages` take out what belongs to the other
  pages: images and fonts that only they use, comments, form fields, XFA data,
  bookmarks, names of places, the document structure and layers. The old worker
  kept much of this.
- To do so they read what each page draws. When a drawing cannot be read for
  certain and has images or fonts, they answer `422 INVALID_PDF` rather than
  guess. An image that is written in the drawing, packed as CCITT, JPEG or LZW or
  in a colour space with a name of its own, has no certain end. None of the 12
  public PDFs that we compare with is refused.
- **This is not redaction.** A drawing that a removed page shares with a page
  that stays is kept as a whole, also the part that only the removed page
  showed. A font that both use keeps the letters of both. Files attached to the
  document as a whole stay, too.
- A list of pages that is damaged, or that says another number of pages than it
  has, is refused. It used to skip a page that it could not read, so that
  "page 2" was page 3.

Places on the page: stamps, page numbers, `crop`, `resize-pages` and
`page-size-convert` follow the page as people see it, with its corner, its crop
box and its rotation. Where links, bookmarks and names lead on a page moves with
the page when its size changes. The old worker counted from zero on the unturned
paper.

**`crop` hides, it does not remove.** What is cut off stays in the file, and
any editor can show it again. Do not use it to protect information.

Forms:

- `forms-fill` draws the fields that it fills, and those that have no look yet. It
  leaves the looks of all others alone.
- A form that is flattened shows what its fields hold. A look is kept only when it
  is one piece of plain, visible text that says the value, and the form does not
  ask for new looks. Otherwise the field is drawn anew. So an amount that a script
  of the form shows as `$1,234.50` becomes the `1234.5` that the form holds. When
  a new look would lose a picture, the form is refused.
- A text or a choice that is too long for its place is drawn smaller, down to 4
  points. When that is too large, too, it is refused: a number that is cut off
  reads like another one.
- Tick boxes and radio buttons follow the value of their field. When it belongs
  to none of the buttons, or it is not clear to which, the form is refused.
- To flatten is refused when a font lacks a character of a value. Hidden fields
  are left out and need no look.
- A dropdown stores the value that the form has for a label, and lists the
  label as its value. A list shows the part in which its choice is.
- Earlier values, hidden fields and XFA data are not left behind in the file. A
  default that says the same as a value that was replaced goes, too, because a
  reset would bring the value back. This is also so for a default of the form
  that was never changed.
- A password field cannot be filled or read, and its value is removed: a PDF must
  not store one.
- Fields take size, colour and alignment also from their group or the form.
- Merge, split and extract keep form fields. Fields of several files with one
  name get a number: `name`, `name+1`. Buttons that reset, send or hide fields
  act on those of their own file. When one is for all fields but some, `merge`
  refuses the file.
  Scripts are not changed, so one that names a field finds the first of that name.
- A radio button keeps its choice, and one whose button leaves is no longer
  chosen.

Documents:

- `reorder` keeps bookmarks, title, metadata and page labels. Labels move with
  their pages, also in `remove-pages`.
- A link to a page that is left out does nothing. It never leads to another page
  that has the same name.
- Merge, split and extract keep links to named places, and layers with their
  rules. They make a new document without bookmarks and metadata.
- `metadata` also takes the old entries out of the XML that a PDF can have
  beside them.
- The producer of a file stays. A new file has `pdf-everything`.
- A PDF without any page is refused with `INVALID_PDF`.

New answers, which callers should know:

| Answer                  | Meaning                                                         |
| ----------------------- | --------------------------------------------------------------- |
| `422 output_too_large`  | The parts of a split together need more than half of the memory |
| `504 operation_timeout` | The operation took longer than `OPERATION_TIMEOUT_MS`           |
| `408 request_timeout`   | The request took over five minutes to arrive                    |

A file that needs too much memory, or crashes its worker, gives
`500 operation_failed`. Errors about a form name the field, never its value or
its choices.

Limits: 200,000 pages, a split into 20,000 files with a million pages together,
32 MB of text in an SVG, 268 million pixels in an image, 64 MB for one unpacked
part of a PDF.

Known limits:

- New Arabic and Hebrew text is drawn right, but PDFium and Poppler give its
  letters in reverse when they read it back.
- Images are not turned by their EXIF orientation. WebP, GIF, TIFF, AVIF and
  SVG become JPEGs, on black where they are transparent.
- An SVG inside an SVG is refused, and so is a JPEG without its end.
- A PDF can say that its unit is not a point (`/UserUnit`). Sizes, margins and
  paper formats do not take it into account.
- A watermark in a corner turns around the start of its text, so with a large
  angle a part of it can be outside the page. Only the one in the middle is
  centred.
- `page-size-convert` refuses a page with a comment, stamp or form field that
  reaches over the edge of what is visible, when the new paper would show more
  of it, however little.
- A crop box that is not on the paper of its page is refused.
- A JPEG is checked from its headers to its end mark, but its picture is not
  decoded: that would take the time and memory of every pixel. One that was
  damaged inside goes into the PDF as it is.
- Actions or layer rules that lead to themselves are refused.

## Measured

Over HTTP on Linux arm64 with 1.2 processors and 2 GB, `pdf-core-worker` and
then `pdf-tools`, on 30 December 2026. Each number is the median of three runs or
more. Processor time is the mean of a request with all processes it starts;
memory is the most that the container held.

| Request                | Processor ms |   Answer ms | Memory MB |
| ---------------------- | -----------: | ----------: | --------: |
| rotate, 4 pages        |        5 → 2 |       3 → 2 |   79 → 10 |
| merge, 4 + 6 pages     |       21 → 5 |      22 → 5 |   91 → 15 |
| fill a form, 2 pages   |     114 → 13 |    165 → 13 |  148 → 22 |
| text, 15 pages         |     242 → 68 |    203 → 68 |  207 → 39 |
| images, 2 small        |      41 → 25 |     33 → 25 |  103 → 20 |
| merge, 492 + 126 pages |   1413 → 314 |  3190 → 309 | 376 → 303 |
| extract, 246 of 492    |    773 → 193 |  1427 → 189 | 244 → 216 |
| split, 126 pages       |    825 → 209 |  1807 → 208 | 339 → 263 |
| watermark, 492 pages   |   1285 → 233 |  1825 → 211 | 345 → 225 |
| text, 492 pages        |   1776 → 811 |  1576 → 814 |  231 → 66 |
| images, 4 of 12 MP     |  1522 → 1297 | 1287 → 1340 | 734 → 321 |

Idle: 38 → 5 MB. Start until it listens: 220 → 84 ms. Image: 538 → 79 MB.
`tests/compare/measure.sh` repeats this.

## Tests

```bash
docker build --target test workers/pdf-tools            # unit tests
sh workers/pdf-tools/tests/run.sh pdf-tools             # black-box tests
```

`tests/blackbox` runs the tests of `pdf-core-worker`, unchanged, over HTTP, and
its own for the protocol, the changes above and hostile files. A few are left
out, each with its reason in `vitest.config.mjs`. `tests/removed.rs` looks for
what a page left behind in every byte of a result.

`tests/compare/compare.py` runs every operation with both workers and compares
the results page by page.
