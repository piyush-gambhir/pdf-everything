# pdf-everything

An open-source PDF console and REST API. Nineteen operations are available through
the visual console and the same versioned public endpoints.

**Version 1.0.0 is a big change:** one Rust service takes the place of the three
TypeScript services. The public API answers as before, but the images, the settings
and the way HTML is rendered are new. Coming from 0.2.0, read
[how to upgrade, and how to go back](RELEASING.md#upgrading-from-020).

![The console's tool list, grouped by category](docs/images/console-home.png)

## Operations

| Group            | Operations                                                                                 |
| ---------------- | ------------------------------------------------------------------------------------------ |
| Organize         | Merge, split (by page ranges or one file per page), rotate, remove, extract, reorder, crop |
| Edit             | Text watermark, page numbers, metadata                                                     |
| Convert to PDF   | Images, HTML, Markdown (GitHub, academic, and root-cause analysis templates)               |
| Convert from PDF | Extract text                                                                               |
| Forms            | Fill, flatten, extract field data                                                          |
| Other            | Resize pages, convert page size (A3, A4, A5, Letter, Legal)                                |

Each operation is a `POST` endpoint under `/api/v1`, listed in Swagger UI. Every
console page shows the endpoint it calls.

<p>
  <img src="docs/images/console-merge.png" alt="Merge PDFs with three files queued" width="49%">
  <img src="docs/images/console-extract-text.png" alt="Extract Text showing the text of the merged file" width="49%">
</p>

Merging three PDFs (left) and the text extracted from the merged file (right).

## Stack

- **Service**: one Rust program with the public API, stored files, and all
  operations: [Fagus](https://github.com/nforst/fagus) for HTML and Markdown,
  [lopdf](https://github.com/J-F-Liu/lopdf) for PDFs, PDFium for text. Each
  document gets a process of its own, without network or files
- **Console**: Next.js + shadcn/ui, a static export
- **Monorepo**: pnpm workspaces + Turborepo for the TypeScript parts, a Cargo
  workspace for the service

## Layout

```
service/              The PDF service (Rust)
console/              Next.js app (the PDF tool console)
web/                  Marketing site + Fumadocs documentation
types/                Zod schemas of the API, for the console
```

## Run it

```bash
docker compose up --build --detach
curl --fail http://localhost:3001/api/ready
```

This starts two containers: the service, and the Chromium worker of version 0.2.0 for
HTML that the service does not draw itself. `docker compose up --build --detach pdf`
starts the service alone. Everything then works but that HTML, which is refused with
`422 needs_browser` ([details](RELEASING.md#the-chromium-worker)).

| Surface            | Local URL                                                                |
| ------------------ | ------------------------------------------------------------------------ |
| API                | http://localhost:3001/api                                                |
| Swagger UI         | http://localhost:3001/api/docs                                           |
| Internal protocols | ports 8010 and 8020, not published ([service/README](service/README.md)) |

## Develop

```bash
pnpm install
pnpm --filter @pdf-everything/types build
pnpm --filter @pdf-everything/console --filter @pdf-everything/web dev
```

| Surface    | Local URL                                     |
| ---------- | --------------------------------------------- |
| Console    | http://localhost:3000/pdf-everything/console/ |
| Web + docs | http://localhost:3002/pdf-everything/         |

Read the [documentation](web/content/docs/index.mdx), the
[deployment guide](web/content/docs/deployment.mdx), or how
[the service](service/README.md) works.

See the [maintenance review](docs/maintenance-review.md) for cleanup findings,
remaining reliability work, and the
[roadmap](docs/ROADMAP.md) for the bigger planned work, each item with its
evidence, effort, and the owner question it needs answered.

## Verify

```bash
pnpm lint && pnpm typecheck && pnpm test && pnpm build
docker build --target test --build-arg PROFILE=quick service
docker build --target server --build-arg PROFILE=quick -t pdf-everything:local service
pnpm --filter @pdf-everything/service-tests test:image
pnpm --filter @pdf-everything/service-tests contract
```

The last two start the image and test it over HTTP: all operations, the console's
own calls, hostile and heavy requests, and 200 requests whose answers are compared
with those of version 0.2.0.

### TypeScript versions

All workspace `tsc` commands use TypeScript 7. The console and the documentation
site install it as `@typescript/native`, alongside Microsoft's TypeScript 6
compatibility package aliased as `typescript`, because ESLint and the Next.js
build checks still import the compiler API of version 6. The two do not compete
for the `tsc` executable. Keep the source compatible with both, and do not point
the `typescript` alias at version 7 before those tools support it.

See Microsoft's [side-by-side setup](https://devblogs.microsoft.com/typescript/announcing-typescript-7-0/#running-side-by-side-with-typescript-6.0).
