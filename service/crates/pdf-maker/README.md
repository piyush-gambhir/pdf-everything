# pdf-maker

HTML and Markdown to PDF without a browser. It has the HTTP API of
[`pdf-worker`](../pdf-worker), so callers change nothing but the address. The
engine is [Fagus](https://github.com/nforst/fagus), used as a Rust library and
pinned to the commit of release v1.5.1.

The Chromium worker stays: it renders what this one cannot, and it makes the
references of the fidelity test.

## Run it

```bash
docker build --target server -t pdf-maker workers/pdf-maker
docker run --rm -p 8010:8010 pdf-maker

curl --fail http://localhost:8010/v1/render/html \
  -H 'content-type: application/json' \
  -d '{"html":"<!doctype html><h1>Hello</h1>"}' -o out.pdf
```

Routes, options, limits, error codes and the bearer token are those in the
[pdf-worker README](../pdf-worker/README.md#http-api). What is new:

| Answer                    | Meaning                                                                       |
| ------------------------- | ----------------------------------------------------------------------------- |
| `422 needs_browser`       | This document would not look as in Chromium. `reasons` lists why.             |
| `503 browser_unavailable` | The same, and the browser worker that should have rendered it did not answer. |
| header `X-PDF-Renderer`   | `fagus`, or `chromium` for a document that was passed on                      |
| header `X-PDF-Warnings`   | What is missing in the PDF, such as `resource_not_loaded=1`                   |

## When a document needs a browser

The service never returns a PDF that it knows to be wrong. It refuses a
document when it holds something that the engine shows differently from
Chromium. Each reason is a code and the name of a property or element, never
text of the document:

| Code                            | Example                                                                                |
| ------------------------------- | -------------------------------------------------------------------------------------- |
| `css_not_supported`             | `backdrop-filter`, `-webkit-text-stroke`, `perspective`                                |
| `css_value_not_understood`      | a value of a known property that the engine refuses                                    |
| `css_browsers_ignore`           | `float: footnote`, `string-set`: the engine prints them, browsers do not               |
| `element_not_supported`         | `iframe`, `object`, `embed`, `canvas`, `video`, `audio`, `textarea`                    |
| `rounded_table`                 | a table with both `border-radius` and `overflow: hidden` (put both on a box around it) |
| `font_name`                     | `Open Sans SemiBold` as a family (use `font-weight: 600`)                              |
| `svg_text`                      | text in SVG with characters beyond Western European ones                               |
| `several_east_asian_languages`  | Japanese and Chinese in one document                                                   |
| `light_text_without_background` | light text with `printBackground: false`                                               |

Set `BROWSER_WORKER_URL` to the address of a pdf-worker, and such documents go
there and come back as usual. A typing error in CSS that no browser accepts is
not a reason.

Scripts, and files on the network, are missing in the PDF of both workers.
They are therefore only a warning (`script_not_run`, `resource_not_loaded`).

## Settings

| Variable                  | Default                    | Meaning                                                       |
| ------------------------- | -------------------------- | ------------------------------------------------------------- |
| `PORT`                    | `8010`                     | HTTP port                                                     |
| `API_TOKEN`               | unset                      | Bearer token for the render routes                            |
| `MAX_REQUEST_BYTES`       | `5242880`                  | Largest request body                                          |
| `MAX_ACTIVE_RENDERS`      | `4`                        | Renders at once; more get `503 worker_busy`                   |
| `MAX_PDF_PAGES`           | `200`                      | Most pages                                                    |
| `MAX_PDF_BYTES`           | `26214400`                 | Largest PDF                                                   |
| `RENDER_DEADLINE_MS`      | `50000`                    | Longest render                                                |
| `MAX_RENDER_MEMORY_BYTES` | from the container's limit | Most memory for one document                                  |
| `BROWSER_WORKER_URL`      | unset                      | pdf-worker for documents that need a browser                  |
| `BROWSER_WORKER_TOKEN`    | unset                      | Its bearer token                                              |
| `RENDER_TIMING_LOG`       | on                         | One JSON line per render                                      |
| `LAMBDA_INVOKE_MODE`      | `buffered`                 | `response_stream` behind a streaming function URL             |
| `SOURCE_DATE_EPOCH`       | unset                      | Fixed creation date: the same input then gives the same bytes |

## AWS Lambda

`docker build --target lambda` makes an image that answers Lambda itself,
without the web adapter. It takes the events of an API Gateway HTTP API or a
function URL, also when they come with a plain `Invoke`. A buffered answer may
have 6 MB, so a PDF over about 4.7 MB is refused with `output_too_large`.

## How it works

```text
request -> http.rs or lambda.rs -> operations.rs -> pool.rs -> worker process
                                                               sandbox, render/
```

- The process that listens never reads a document. Each one goes to a worker
  process of its own, which is ended when it takes too long, wants too much
  memory or loses its client.
- A worker has no network and no files: the engine has code for neither here,
  and seccomp and Landlock take them away where the system has them.
- `render/` is a plain library: HTML or Markdown and typed options in, a PDF
  and notes out. `default-features = false` builds only that, without HTTP.
- Another PDF operation is an entry in `operations.rs` and a `Job` in
  `worker.rs`.
- Fonts are explained in [`fonts/README.md`](fonts/README.md).

## Tests

```bash
docker build --target fonts --output fonts/built .   # once
cargo test                                           # units, HTTP, Lambda
uv run --with-requirements fidelity/requirements.txt \
  python fidelity/compare.py http://localhost:8010   # against Chromium
```

`fidelity/designs` holds the test documents, with made-up text only, and
`fidelity/references` their PDFs from the Chromium worker. The test compares
page count, page size, every letter and its place, and the look of each page,
and fails on any difference over the limits in `compare.py`. It leaves the
pages side by side in `fidelity/out`. Look at them too: a hairline in a light
color is below what the numbers can tell from the smoothing of text.

After a change of the Chromium image, renew the references:

```bash
sh fidelity/renew.sh ghcr.io/piyush-gambhir/pdf-everything-pdf-worker:<tag>
```

`tests/contract` runs the HTTP tests of pdf-worker against this service.
