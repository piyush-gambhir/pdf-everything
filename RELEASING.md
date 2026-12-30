# Versioned releases

Release source from the default branch with an unused `vX.Y.Z` tag. The `Publish versioned
containers` workflow then builds `service/Dockerfile` for Linux amd64 and arm64 and publishes two
images to GHCR, with provenance and SBOM metadata:

```sh
docker pull ghcr.io/piyush-gambhir/pdf-everything:0.3.0         # public API and all tools
docker pull ghcr.io/piyush-gambhir/pdf-everything-lambda:0.3.0  # rendering on AWS Lambda
```

Both are new packages: make them public in the GitHub package settings before announcing them.
Lambda takes only an image for one platform; copy that manifest to ECR
([`workers/DEPLOYMENT.md`](workers/DEPLOYMENT.md#deploy-to-aws-lambda)).

Set the version in `service/Cargo.toml` (`[workspace.package]`), `compose.yaml`, the root
`package.json` and here, then run `cargo update --workspace` in `service/`.

## The images before 0.3.0

| Image                              | From 0.3.0 on                                                         |
| ---------------------------------- | --------------------------------------------------------------------- |
| `pdf-everything-api`               | Replaced by `pdf-everything`. Stays at 0.2.0                          |
| `pdf-everything-pdf-core-worker`   | Replaced by `pdf-everything`, port 8020. Stays at 0.2.0               |
| `pdf-everything-pdf-worker`        | Replaced by `pdf-everything`, port 8010. Stays at 0.2.0 for documents |
|                                    | that need a browser (`BROWSER_WORKER_URL`)                            |
| `pdf-everything-pdf-worker-lambda` | Replaced by `pdf-everything-lambda`                                   |

They are no longer built, and nothing is deleted: every tag can still be pulled. The new image does
not take over an old name, not even as `latest`. It has other ports, another user interface and
three services in one, so an automatic update to it could break an installation.

## Moving an installation from 0.2.0

1. Stop the three old containers. Start `pdf-everything` with the volume of
   `pdf-everything-api` at `/app/storage`: files, ids and the database are taken over as they are,
   and the user (1000) is the same.
2. Keep the environment of `pdf-everything-api`. `PDF_CORE_WORKER_URL` and `PDF_RENDER_WORKER_URL`
   have no effect any more. `API_TOKEN` and `WORKER_API_TOKEN` keep their meaning for the internal
   protocols. `MAX_REQUEST_BYTES` had two meanings: it is now `MAX_RENDER_REQUEST_BYTES` and
   `MAX_TOOLS_REQUEST_BYTES`.
3. Other callers of the workers need only another host name, or none with the network aliases in
   [`compose.yaml`](compose.yaml).
4. Keep `pdf-everything-pdf-worker:0.2.0` running and set `BROWSER_WORKER_URL` to it, as
   `compose.yaml` does. Only Markdown and HTML of proven templates are drawn without it; all other
   HTML is refused with `422 needs_browser` when it is missing.
5. Give the container at least 1 GB; with less it does not start. The public API still has no token:
   keep it private and set `CORS_ORIGIN`. Stored files may now take 10 GB together
   (`MAX_STORAGE_BYTES`); set more before moving a larger volume.
6. Going back means starting the old containers on the same volume.

Use a version tag or the published image digest to choose when to upgrade. Browser public
environment values are compiled into Next.js assets; installations needing different browser
origins must rebuild the console.
