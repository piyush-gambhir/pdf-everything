# pdf-everything

An open-source PDF console, REST API, and worker stack. Nineteen operations are
available through the visual console and the same versioned public endpoints.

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
backend/, workers/    The TypeScript services before version 0.3.0
```

> `backend/` and `workers/` are no longer released. They stay for a while as the
> reference that the service is tested against. `workers/pdf-worker`, with Chromium,
> still renders all HTML that is not built like a proven template
> (`BROWSER_WORKER_URL`); `compose.yaml` starts its image of version 0.2.0.

## Run it

```bash
docker compose up --build --detach
curl --fail http://localhost:3001/api/ready
```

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
[the service](service/README.md) works. To move from version 0.2.0, see
[RELEASING.md](RELEASING.md#moving-an-installation-from-020).

See the [maintenance review](docs/maintenance-review.md) for cleanup findings,
remaining reliability work, and the
[roadmap](docs/ROADMAP.md) for the bigger planned work, each item with its
evidence, effort, and the owner question it needs answered.

## Verify

```bash
pnpm lint && pnpm typecheck && pnpm test && pnpm build
docker build --target test --build-arg PROFILE=quick service
docker build --target server --build-arg PROFILE=quick -t pdf-everything:local service
pnpm --dir workers/pdf-worker install --frozen-lockfile
pnpm --filter @pdf-everything/service-tests test:image
pnpm --filter @pdf-everything/service-tests contract
```

The last two start the image and test it over HTTP: all operations, the console's
own calls, hostile and heavy requests, and 200 requests whose answers are compared
with those of version 0.2.0. `pnpm verify:stack` still checks the TypeScript
services.

### TypeScript versions

All workspace `tsc` commands use TypeScript 7.0.2. The shared types package and
both PDF workers also compile with TypeScript 7.

The backend, console, and documentation site install TypeScript 7 as
`@typescript/native`, alongside Microsoft's TypeScript 6 compatibility package
aliased as `typescript`. This keeps the `tsc` command on version 7 while tools
that import the compiler API receive version 6.0.3. The compatibility package
provides `tsc6`, so the two packages do not compete for the `tsc` executable.

Nest build/watch and the Next.js built-in build checks still use TypeScript 6.
ESLint also needs its compiler API. The separate `pnpm typecheck` runs TypeScript
7 against every workspace, including generated Next.js route types.

Both checks matter: compiler versions can disagree on diagnostics or declaration
files. New syntax accepted by TypeScript 7 can also fail in API-based tools still
using version 6. Keep source and shared declarations compatible with both until
those tools support the newer API. Replacing the `typescript` alias with version
7 directly would remove the API that Nest and ESLint require.

See Microsoft's [side-by-side setup](https://devblogs.microsoft.com/typescript/announcing-typescript-7-0/#running-side-by-side-with-typescript-6.0).
