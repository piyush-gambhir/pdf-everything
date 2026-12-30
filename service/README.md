# The PDF service

One Rust program with the public API of pdf-everything, its stored files, and all 19 operations.
It took the place of three services: the NestJS gateway in `backend/`, `workers/pdf-core-worker`
and `workers/pdf-worker` with Chromium.

```bash
docker compose up --build --detach     # from the root of the repository
curl --fail http://localhost:3001/api/ready
```

## Layout

| Directory          | What it is                                                                                    |
| ------------------ | --------------------------------------------------------------------------------------------- |
| `crates/server`    | The program: public API, stored files, internal protocols, AWS Lambda                         |
| `crates/isolation` | Runs each job in a process of its own: pool, sandbox, limits, and data that waits             |
| `crates/pdf-maker` | Library: HTML and Markdown to PDF ([README](crates/pdf-maker/README.md))                      |
| `crates/pdf-tools` | Library: the 17 operations on PDFs and images ([README](crates/pdf-tools/README.md))          |
| `fonts`            | The fonts that documents are rendered with ([README](fonts/README.md))                        |
| `fidelity`         | Compares rendered documents with those of Chromium                                            |
| `tests`            | Black-box tests of the image: public API, console, internal protocols, comparison with v0.2.0 |

## What it listens on

| Command              | Port   | Setting       | What                                                                     |
| -------------------- | ------ | ------------- | ------------------------------------------------------------------------ |
| `serve api`          | `3001` | `API_PORT`    | `/api/v1/**`, `/api/docs`, `/api/health`, `/api/ready`                   |
| `serve render`       | `8010` | `RENDER_PORT` | `POST /v1/render/html` and `/v1/render/markdown`, as pdf-worker had them |
| `serve tools`        | `8020` | `TOOLS_PORT`  | `POST /v1/execute/:operation`, as pdf-core-worker had it                 |
| `serve`, the default | all    |               |                                                                          |
| `lambda`             |        |               | The second one, for events of AWS Lambda                                 |
| `render FILE OUT`    |        |               | One `.html` or `.md` file, without a server                              |

`serve render tools` listens for two of them. `PORT` is the port of the first service named, as
some platforms set it.

Publish only 3001. The internal protocols are for services on the same private network, and take a
bearer token each: `API_TOKEN` for render, `WORKER_API_TOKEN` for tools. The public API has no
authentication of its own, as before.

## How a request goes

```text
api/             ┐                                     ┌ worker-render  Fagus
render_protocol  ├─> renders.rs, tools.rs ─> isolation ┼ worker-edit    lopdf, image
tools_protocol   │                             ::pool  └ worker-text    PDFium
lambda           ┘
```

- **The process that listens never reads a document.** It passes bytes on. Up to 1 MiB of a request
  or result stays in memory, 64 MiB of all together; the rest goes to files without a name, which
  are gone with the last handle, also after a crash.
- **Each document gets a process of its own, which ends with it.** Nothing of one can reach the
  next, whatever a fault in an engine would allow. One process of each kind waits, so a job does not
  wait for its start.
- **A worker is locked up before it sees a document.** seccomp leaves only the calls that computing
  needs: no files, connections or programs. Limits of zero on open files, processes and written
  files refuse the same a second time, and Landlock a third time where the kernel has it. Memory and
  processor time have limits that the kernel keeps, and a worker dies with its parent.
- **Everything has a limit:** jobs at once, time from the start of a process to its end, memory,
  output, bytes that wait, stored files, connections, and how slowly a client may send or read. A service
  that is full says `503` at once.
- **A large file can have more than its share of the memory** when others leave it. It is tried again
  in a new process with what is free, and all jobs together never have more than there is
  (`Budget` in `isolation::pool`).
- **A client that leaves ends its job.**

- **Only proven templates are drawn here.** All other HTML goes to a worker with Chromium
  (`BROWSER_WORKER_URL` or `BROWSER_WORKER_FUNCTION`) or is refused
  ([pdf-maker](crates/pdf-maker/README.md#when-a-document-needs-a-browser)).

PDFium is C++ and is loaded at run time, which a static program cannot do. So the program is linked
to musl dynamically, and the image has no base system but musl, libgcc and libdav1d. Only
`worker-text` loads PDFium.

### The sandbox, and what happens without it

| `SANDBOX`   | Where the default is | Meaning                                                                          |
| ----------- | -------------------- | -------------------------------------------------------------------------------- |
| `required`  | `serve`              | seccomp and all limits must hold, or no job is taken. The state is then `locked` |
| `limits`    | `lambda`             | All limits must hold, or no job is taken. The state is then `limits`             |
| `available` |                      | Works with whatever the system has, for development on other systems than Linux  |

Landlock is not required: older kernels and gVisor have none, and seccomp alone refuses the same.
What holds is written to the log at the start and is in `/ready` under `sandbox`; `/health` has the
state in the header `X-PDF-Sandbox`. It is `reduced` when less holds than either of the first two.

**AWS Lambda refuses seccomp**, and has no Landlock. There a worker has only limits: once it has its
fonts and its pipes, it sets the numbers of files it may open, of processes it may start and of bytes
it may write to a file to zero, for good. Then it tries to open a file and to make sockets, and takes
no job if one of them works. So a document that takes over a worker reaches no file and no network.
What it could still do:

- send signals to the process that listens, which has the same user;
- read or change the memory of that process, which holds the credentials of the function's role.

Lambda allows neither to be refused, and has no second user. The environment is a virtual machine
that belongs to one function, its workers get no secrets in their environment, and it ends after a
worker has crashed, once the answer is sent. **So give the function a role that can only write its
log**, and keep `API_TOKEN` and `BROWSER_WORKER_TOKEN` off it where the callers can sign their
requests instead.

## Settings

The [configuration page](../web/content/docs/configuration.mdx) lists them all.

## AWS Lambda

`docker build --target lambda --provenance=false --sbom=false` makes the image (Lambda refuses the
index that a build with attestations gives); [`workers/DEPLOYMENT.md`](../workers/DEPLOYMENT.md)
says how to deploy it. It takes the events of function URLs and API Gateway, HTTP APIs (payload 2.0)
and REST APIs (1.0), with any stage, also when they come with a plain `Invoke`. Other events are
answered with an error that says so.

Answers are buffered, unless `AWS_LWA_INVOKE_MODE` or `LAMBDA_INVOKE_MODE` is `response_stream`. The
mode has to be that of the function URL; callers that use `Invoke` need `buffered`. A buffered answer
may have 6 MB, so a PDF over 4,715,595 bytes is refused with `422 output_too_large`.

## Work on it

```bash
docker build --target fonts --output service/fonts/built service       # once
cargo test --workspace                                                 # on Linux with musl
docker build --target test --build-arg PROFILE=quick service           # the same anywhere
```

Black-box tests, against an image:

```bash
docker build --target server --build-arg PROFILE=quick -t pdf-everything:local service
pnpm install && pnpm --filter @pdf-everything/types build
pnpm --dir workers/pdf-worker install
pnpm --filter @pdf-everything/service-tests test:image     # PDF_IMAGE names another image
pnpm --filter @pdf-everything/service-tests contract
```

`tests/lambda/check.sh` runs all of this again where the kernel refuses what that of AWS Lambda does
(`tests/lambda/seccomp.json`), and renders every design through the Lambda image at 512 MB.

`tests/contract/v0.2.0.json` holds what v0.2.0 answered to 200 requests: status, headers and body.
`differs.mjs` beside it lists what is different on purpose.

On other systems than Linux, `SANDBOX=available cargo run -p pdf-everything` works for development.
It needs `brew install dav1d`, and PDFium for text extraction.
