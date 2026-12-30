# Versioned releases

Release source from the default branch with an unused `vX.Y.Z` tag. The `Publish versioned
containers` workflow then builds `service/Dockerfile` for Linux amd64 and arm64 and publishes two
images to GHCR, with provenance and SBOM metadata:

```sh
docker pull ghcr.io/piyush-gambhir/pdf-everything:1.0.0         # public API and all tools
docker pull ghcr.io/piyush-gambhir/pdf-everything-lambda:1.0.0  # rendering on AWS Lambda
```

Before the tag, set the version in `service/Cargo.toml` (`[workspace.package]`), `compose.yaml`, the
`package.json` files, the documentation and here, then run `cargo update --workspace` in `service/`.
The workflow stops when the tag is not the version in `service/Cargo.toml`.

After it:

1. Both are new packages with 1.0.0: make them public in the GitHub package settings before
   announcing them.
2. AWS Lambda refuses the image index that a tag names. The summary of the workflow lists the digest
   of the plain manifest for arm64 and for amd64. Copy that one to ECR
   ([`service/DEPLOYMENT.md`](service/DEPLOYMENT.md)).

## What 1.0.0 changes

One Rust program takes the place of three TypeScript services: the API gateway, the worker for PDFs
and the worker with Chromium.

- **The same:** the paths, requests and answers of the public API, of both internal protocols and of
  the function on AWS Lambda; the file ids, the stored files and their database; the console.
- **New images,** with one container instead of three.
- **HTML is drawn without a browser, for proven templates only.** The three Markdown templates are
  proven. Other HTML goes to a Chromium worker, or is refused.
- **Limits:** the service needs 1 GB, and stored files may take 10 GB together.

| Image of 0.2.0                     | From 1.0.0 on                                                 |
| ---------------------------------- | ------------------------------------------------------------- |
| `pdf-everything-api`               | Replaced by `pdf-everything`                                  |
| `pdf-everything-pdf-core-worker`   | Replaced by `pdf-everything`, port 8020                       |
| `pdf-everything-pdf-worker`        | Replaced by `pdf-everything`, port 8010. 0.2.0 stays in use   |
|                                    | for HTML that needs a browser                                 |
| `pdf-everything-pdf-worker-lambda` | Replaced by `pdf-everything-lambda`. Never published as 0.2.0 |

The old images are no longer built, and nothing is deleted: every tag can still be pulled. The new
image does not take over an old name, not even as `latest`. It has other ports and three services in
one, so an automatic update to it could break an installation.

## The Chromium worker

The service draws a document itself only when it is built like a template that was proven to look as
in Chromium. For all other HTML, the worker of 0.2.0 is the documented backup:

| Setting                   | What to run                                                                                           |
| ------------------------- | ----------------------------------------------------------------------------------------------------- |
| `BROWSER_WORKER_URL`      | `ghcr.io/piyush-gambhir/pdf-everything-pdf-worker:0.2.0`, as in `compose.yaml`                        |
| `BROWSER_WORKER_FUNCTION` | The same worker as a Lambda function ([how](service/DEPLOYMENT.md#a-chromium-function-as-the-backup)) |

**Without either,** Markdown, HTML of proven templates and the 17 operations on PDFs and images work
as before. All other HTML gets `422` with the title `needs_browser`. Trying again does not help. There
are three ways out:

- run the worker;
- [prove your template](service/crates/pdf-maker/README.md#prove-a-template) and put its file into
  `TEMPLATES_DIR`;
- set `ACCEPT_UNPROVEN_TEMPLATES=true`, which draws most documents, some with a word on another line
  or a row on another page than in Chromium.

`X-PDF-Renderer` in an answer says which engine made the PDF. The log says it too, with the reason, so
it shows whether anything still needs the worker.

The image stays as it was published and gets no newer Chromium. Keep it on a private network, and
render only documents there that you trust. The proofs and `service/fidelity/renew.sh` use the same
image, by digest `sha256:edc4e00ab804a2f47d13e5f866c9120526163f5db8868d6beda8fd05b393ee46`.

## Upgrading from 0.2.0

1. Copy the volume of `pdf-everything-api`, as before any upgrade.
2. Stop the containers of the API and of the PDF worker. Start `pdf-everything:1.0.0` with the same
   volume at `/app/storage`. Files, ids and the database are taken over as they are, and the user
   (1000) is the same.
3. Keep `pdf-everything-pdf-worker:0.2.0` running, and set `BROWSER_WORKER_URL` to it. If it has an
   `API_TOKEN`, set `BROWSER_WORKER_TOKEN` to that.
4. Keep the environment of `pdf-everything-api`. `PDF_CORE_WORKER_URL`, `PDF_RENDER_WORKER_URL` and
   their tokens have no effect any more. `API_TOKEN` and `WORKER_API_TOKEN` keep their meaning for the
   internal protocols. `MAX_REQUEST_BYTES` had two meanings: it is now `MAX_RENDER_REQUEST_BYTES` and
   `MAX_TOOLS_REQUEST_BYTES`.
5. Give the container 2 GB. With less than 1 GB it does not start. Stored files may now take 10 GB
   together (`MAX_STORAGE_BYTES`); set more before you move a larger volume.
6. Other callers of the workers need only another host name, or none with the network aliases in
   [`compose.yaml`](compose.yaml).
7. The public API still has no token: keep it private and set `CORS_ORIGIN`.
8. Wait for `GET /api/ready`, then run one operation and one of your own HTML documents.

A console that you built for 0.2.0 works with the new service. On AWS Lambda, follow
[Replacing a Chromium function](service/DEPLOYMENT.md#replacing-a-chromium-function-with-pdf-everything).

### The way back

Stop `pdf-everything` and start the three containers of 0.2.0 with their old environment and the same
volume. Files stored by either version can be read by the other, so nothing needs converting and
nothing is lost. Keep the old images and settings until you are sure.

On AWS Lambda, point the alias at the previous version again; the deploy script prints the command.
Keep the old image in ECR for as long as you want to be able to do that.

Use a version tag or the published image digest to choose when to upgrade. Browser public
environment values are compiled into Next.js assets; installations needing different browser
origins must rebuild the console.
