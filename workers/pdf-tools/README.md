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
  does not offer. All of these were `500`.
- A form can be flattened when a tick box has no look for "off".

Better than before:

- Merge, split, extract and reorder keep form fields. Fields of several files
  with one name get a number: `name`, `name+1`.
- They also keep links to named places, and layers that are off stay off.
- `remove-pages` also removes what the document structure says about removed
  pages, such as descriptions of pictures.
- Form fields take size, colour and alignment also from their group or the
  form. Hidden fields are not drawn when a form is flattened.
- The producer of a file stays. A new file has `pdf-everything`.
- A PDF without any page is refused with `INVALID_PDF`.

New answers: `504 operation_timeout`, and `408 request_timeout` for a request
that takes over five minutes to arrive. A file that needs too much memory, or
crashes its worker, gives `500 operation_failed`.

Known limits, all but the Arabic one the same as before:

- Positions of stamps and crop margins count from the corner of the
  coordinates, not of the paper, and follow the page before it is turned. This
  shows only on the few PDFs whose page does not start at zero, or is turned.
- `resize-pages` leaves a crop box alone that differs from the paper.
- New Arabic and Hebrew text is drawn right, but PDFium and Poppler give its
  letters in reverse when they read it back.
- Bookmarks are lost when pages go into a new file. After `remove-pages`, the
  titles of bookmarks to removed pages stay.
- Images are not turned by their EXIF orientation. WebP, GIF, TIFF, AVIF and
  SVG become JPEGs, on black where they are transparent.

## Measured

Over HTTP on Linux arm64 with 1.2 processors and 2 GB, `pdf-core-worker` and
then `pdf-tools`, on 30 December 2026 on a machine that did other work too.
Processor time is the mean of a request with all processes it starts; memory is
the most that the container held.

| Request                | Processor ms |   Answer ms | Memory MB |
| ---------------------- | -----------: | ----------: | --------: |
| rotate, 4 pages        |       19 → 8 |     14 → 11 |   77 → 11 |
| merge, 4 + 6 pages     |      43 → 11 |     55 → 16 |   95 → 14 |
| fill a form, 2 pages   |     154 → 54 |    162 → 82 |  237 → 21 |
| text, 15 pages         |     389 → 88 |   370 → 103 |  175 → 42 |
| images, 2 small        |      56 → 30 |     64 → 31 |  114 → 20 |
| merge, 492 + 126 pages |   2725 → 416 |  4459 → 399 | 347 → 304 |
| split, 126 pages       |    950 → 163 |  1896 → 180 | 335 → 258 |
| watermark, 492 pages   |   1242 → 276 |  1874 → 241 | 357 → 226 |
| text, 492 pages        |  2757 → 1076 | 2688 → 1052 |  222 → 68 |
| images, 4 of 12 MP     |  1990 → 1568 | 1719 → 1644 | 924 → 325 |

Idle: 38 → 5 MB. Start until it listens: 220 → 84 ms. Image: 538 → 77 MB.
`tests/compare/measure.sh` repeats this.

## Tests

```bash
docker build --target test workers/pdf-tools            # unit tests
sh workers/pdf-tools/tests/run.sh pdf-tools             # black-box tests
```

`tests/blackbox` runs the tests of `pdf-core-worker`, unchanged, over HTTP, and
its own for the protocol, the changes above and hostile files. Two tests are
left out: one expects that Japanese fails, one looks inside the code.

`tests/compare/compare.py` runs every operation with both workers and compares
the results page by page.
