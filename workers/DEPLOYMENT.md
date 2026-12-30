# Deploying to AWS Lambda, and the workers before 0.3.0

The PDF service in [`../service`](../service/README.md) is what is released. For
rendering HTML and Markdown on Lambda, start at
[Deploy to AWS Lambda](#deploy-to-aws-lambda). The rest of this guide is about
`pdf-worker`, the separately packaged Chromium worker, which now only matters for
documents that need a browser.

`pdf-worker` is one independently deployable HTTP service with two rendering
operations:

```text
POST /v1/render/html ──────────────────────┐
                                           ├─> shared HTML renderer ─> Chromium ─> PDF
POST /v1/render/markdown ─> template HTML ─┘
```

It replaces the former `html-to-pdf` and `markdown-to-pdf` services. Consumers
now run one image and select the operation through the request path.

## What changed

| Before                                                 | Now                                                |
| ------------------------------------------------------ | -------------------------------------------------- |
| `piyushgambhir/html-to-pdf`                            | `ghcr.io/piyush-gambhir/pdf-everything-pdf-worker` |
| `piyushgambhir/markdown-to-pdf`                        | The same unified image                             |
| HTML `POST /v1/render` on port `8010`                  | `POST /v1/render/html` on port `8010`              |
| Markdown `POST /v1/render` on port `8011`              | `POST /v1/render/markdown` on port `8010`          |
| Separate Chromium installations and release lifecycles | One Chromium installation and release lifecycle    |

The legacy images are not updated by this repository. Existing deployments can
continue using them until they migrate, but new deployments should use
`pdf-worker`.

The unified image does not force both operations to share scaling. If HTML and
Markdown have different traffic profiles, deploy the same image as two services
and expose only the appropriate route through each gateway or reverse proxy.

## Choose an image

| Target                                                      | Image                                                     | Architectures                |
| ----------------------------------------------------------- | --------------------------------------------------------- | ---------------------------- |
| Docker, Cloud Run, ECS, Kubernetes, Railway, Render, Fly.io | `ghcr.io/piyush-gambhir/pdf-everything-pdf-worker`        | `linux/amd64`, `linux/arm64` |
| AWS Lambda container function                               | `ghcr.io/piyush-gambhir/pdf-everything-pdf-worker-lambda` | `linux/amd64`, `linux/arm64` |

The Lambda image contains the same HTTP server plus the AWS Lambda Web Adapter.
Do not deploy the Lambda image to an ordinary container host.

Both images are multi-architecture indexes. Lambda accepts only a
single-architecture manifest, so a Lambda deployment uses the per-platform
digest inside the index (see [Deploy to AWS Lambda](#deploy-to-aws-lambda)).

Both images pin their inputs: the Node/Alpine base image by index digest, the
Lambda Web Adapter by digest, and Chromium by exact Alpine package version
(`CHROMIUM_VERSION` in each Dockerfile). Alpine keeps only the newest build of
a package, so when Alpine ships a Chromium update the image build fails until
that version is bumped in a commit; a renderer change is never silent.

Both images are public. Production deployments should use an immutable
`sha-<full-commit>` tag or image digest rather than `latest`.

Published tags:

- `sha-<full-commit>`: immutable image for every publishing run.
- `latest`: newest build from `main`.
- `edge`: build from an `agent/**` branch.
- `<version>`: release created from a Git tag such as `workers-v1.0.0`.

## Runtime contract

The standard container listens on `PORT` (`8010` by default) and writes the PDF
to the HTTP response. It does not need a database or persistent volume.

| Variable                    | Default       | Purpose                                    |
| --------------------------- | ------------- | ------------------------------------------ |
| `PORT`                      | `8010`        | HTTP listen port                           |
| `API_TOKEN`                 | unset         | Bearer token required on render routes     |
| `MAX_REQUEST_BYTES`         | `5242880`     | Maximum JSON request-body size             |
| `MAX_ACTIVE_RENDERS`        | `4`           | Renders at once (see below)                |
| `RENDER_TIMING_LOG`         | on            | One timing line per render (`off` to stop) |
| `PUPPETEER_EXECUTABLE_PATH` | image-defined | Chromium binary path                       |

Routes:

| Method | Path                  | Authentication               | Purpose                           |
| ------ | --------------------- | ---------------------------- | --------------------------------- |
| `GET`  | `/health`             | None                         | Liveness and supported operations |
| `GET`  | `/ready`              | None                         | Answers once Chromium is running  |
| `GET`  | `/v1/templates`       | None                         | Lists Markdown templates          |
| `POST` | `/v1/render/html`     | `API_TOKEN`, when configured | HTML to PDF                       |
| `POST` | `/v1/render/markdown` | `API_TOKEN`, when configured | Markdown to PDF                   |

`API_TOKEN` is application-level authentication. A platform can instead keep
the entire service private with IAM, a private network, or an authenticated
gateway. Do not expose an unauthenticated render route to the public internet.

The worker starts one Chromium when it boots and keeps it: each request renders
in its own page, closed afterwards, and a browser that dies is started again by
the next request. Begin with low per-instance concurrency (`1` or `2` is a
conservative default) and raise it only after measuring memory, CPU, latency,
and document complexity.

### Production hardening

The worker treats every document as untrusted and renders it sealed:

- **No network.** Every request the document makes is refused except `data:`
  URIs. A navigation (a meta refresh, a frame) is answered with an empty 204
  so the document stays in place; any other request is aborted. As a second
  layer, Chromium sends all connections to a closed local proxy port and
  resolves no host names. Embed images, stylesheets and fonts as `data:` URIs.
- **No scripts.** JavaScript is disabled in the page. The built-in RCA
  Markdown template's markup pass runs as trusted DevTools post-processing,
  never as a page script.
- **Only page settings.** A request may set `format`, `margin`,
  `printBackground`, `preferCssPageSize` and `navigationTimeoutMs` (plus
  `template` and `title` for Markdown). Any other option, such as a browser
  path, is refused with `400`.
- **Bounded.** `MAX_PDF_PAGES` (default 200), `MAX_PDF_BYTES` (default 25 MiB)
  and a whole-render deadline `RENDER_DEADLINE_MS`
  (default 50 s) end a render with `422 page_limit_exceeded`,
  `422 output_too_large` or `504 render_timeout`. A successful response carries
  the page count in `X-PDF-Page-Count`.
- **Admission.** At most `MAX_ACTIVE_RENDERS` renders (default 4) run at
  once; one more is answered at once with `503 worker_busy` and
  `Retry-After: 1`, before its body is read. A render frees its slot before
  its response is written, so a caller that sends one request at a time (a
  Lambda environment, which takes one invocation at a time) is never refused.
  Set it at or above the platform's per-instance concurrency.
- **Cancellation.** A render whose caller disconnects is stopped and its slot
  freed. Its log line has the outcome `cancelled`.

Each render writes one JSON line to stdout at info level (turn it off with
`RENDER_TIMING_LOG=off`): the route, the outcome and, for a failure, the step
it stopped in, whether Chromium was already warm, the milliseconds spent
waiting for the browser, opening the page, loading the document, the template's
post-process, printing, checking the PDF, closing the page and in total, the
request and PDF sizes, and the page count. It never holds document contents.

```text
{"level":"info","msg":"render","route":"html","outcome":"ok","browser":"warm","ms":{"browser":0,"newPage":20,"setContent":22,"pdf":69,"validate":0,"close":3,"total":114},"pages":2,"bytes":198943,"inputBytes":137496}
```

Platform controls still matter:

- Keep the worker away from sensitive internal networks and cloud metadata
  endpoints; the worker's own blocking is not a substitute for egress policy.
- Put rate limits, request timeouts, and request-size limits at the gateway as
  well as using `MAX_REQUEST_BYTES`.
- The standard image runs as a non-root user, but Chromium uses
  `--no-sandbox`; retain container/platform isolation.
- Do not mount credentials, host paths, or a Docker socket into the container.
- Log request metadata, latency, status, and output size at the gateway. Do not
  log raw documents unless the data policy explicitly permits it.

The worker does not implement per-tenant quotas, a browser pool, a queue, or
durable job storage. Add those controls at the platform boundary before
accepting untrusted multi-tenant traffic.

## Run with Docker

For a local evaluation:

```bash
docker pull ghcr.io/piyush-gambhir/pdf-everything-pdf-worker:latest

docker run --rm --name pdf-worker \
  --publish 127.0.0.1:8010:8010 \
  --env API_TOKEN=replace-with-a-long-random-value \
  ghcr.io/piyush-gambhir/pdf-everything-pdf-worker:latest
```

In production, replace `latest` with a `sha-...` tag or digest and provide the
token through the host's secret manager.

Verify both operations:

```bash
export PDF_WORKER_URL=http://127.0.0.1:8010
export PDF_WORKER_TOKEN=replace-with-a-long-random-value

curl --fail "${PDF_WORKER_URL}/ready"

curl --fail "${PDF_WORKER_URL}/v1/render/html" \
  --header "Authorization: Bearer ${PDF_WORKER_TOKEN}" \
  --header 'content-type: application/json' \
  --data '{"html":"<!doctype html><h1>Hello from HTML</h1>"}' \
  --output html.pdf

curl --fail "${PDF_WORKER_URL}/v1/render/markdown" \
  --header "Authorization: Bearer ${PDF_WORKER_TOKEN}" \
  --header 'content-type: application/json' \
  --data '{"markdown":"# Hello from Markdown","options":{"template":"github"}}' \
  --output markdown.pdf
```

## Deploy to Cloud Run

The included script can either copy the published standard image into Artifact
Registry or build the current source with Cloud Build.

One-time setup:

```bash
gcloud auth login
gcloud config set project YOUR_PROJECT_ID
gcloud services enable \
  run.googleapis.com \
  cloudbuild.googleapis.com \
  artifactregistry.googleapis.com \
  secretmanager.googleapis.com

gcloud artifacts repositories create pdf-everything \
  --repository-format=docker \
  --location=asia-south1

gcloud auth configure-docker asia-south1-docker.pkg.dev
```

Deploy the published image:

```bash
cd workers/pdf-worker

GCP_PROJECT_ID=YOUR_PROJECT_ID \
GCP_REGION=asia-south1 \
ALLOW_UNAUTHENTICATED=false \
bash deploy/cloudrun/deploy.sh --from-ghcr
```

Or build the checked-out source:

```bash
GCP_PROJECT_ID=YOUR_PROJECT_ID \
GCP_REGION=asia-south1 \
ALLOW_UNAUTHENTICATED=false \
bash deploy/cloudrun/deploy.sh
```

The safe default is a private Cloud Run service protected by Cloud Run IAM. To
make the service publicly reachable while protecting render routes with the
worker token, first store a token in Secret Manager and then deploy:

```bash
printf '%s' 'replace-with-a-long-random-value' \
  | gcloud secrets create pdf-worker-token --data-file=-

PROJECT_NUMBER="$(
  gcloud projects describe YOUR_PROJECT_ID --format='value(projectNumber)'
)"

gcloud secrets add-iam-policy-binding pdf-worker-token \
  --member="serviceAccount:${PROJECT_NUMBER}-compute@developer.gserviceaccount.com" \
  --role=roles/secretmanager.secretAccessor

GCP_PROJECT_ID=YOUR_PROJECT_ID \
GCP_REGION=asia-south1 \
ALLOW_UNAUTHENTICATED=true \
API_TOKEN_SECRET=pdf-worker-token \
API_TOKEN_SECRET_VERSION=1 \
bash deploy/cloudrun/deploy.sh --from-ghcr
```

Do not configure both Cloud Run IAM and `API_TOKEN` on the same direct endpoint:
both use the `Authorization` header. Put an authenticated gateway in front if
both layers are required.

The IAM command above assumes Cloud Run's default Compute Engine service
account. Grant the accessor role to the service's configured identity instead
if it uses a dedicated service account.

The script defaults to 2 GiB memory, one CPU, 60 seconds, concurrency `2`, and
zero minimum instances. Set a minimum instance if cold-start latency matters.

## Deploy to AWS Lambda

The image `pdf-everything-lambda` renders HTML and Markdown and answers Lambda
itself. The two older workers carry the
[AWS Lambda Web Adapter](https://github.com/awslabs/aws-lambda-web-adapter),
which turns each function URL request into an ordinary HTTP request.

| Name              | Lambda image                                                                 | Deploy                                          |
| ----------------- | ---------------------------------------------------------------------------- | ----------------------------------------------- |
| `pdf-everything`  | `service/Dockerfile`, target `lambda` (published as `pdf-everything-lambda`) | `bash workers/deploy-lambda.sh pdf-everything`  |
| `pdf-worker`      | `workers/pdf-worker/deploy/lambda/Dockerfile`                                | `bash workers/deploy-lambda.sh pdf-worker`      |
| `pdf-core-worker` | `workers/pdf-core-worker/Dockerfile`, target `lambda`                        | `bash workers/deploy-lambda.sh pdf-core-worker` |

### Replacing a Chromium function with `pdf-everything`

The paths, the JSON, the events and `AWS_LWA_INVOKE_MODE` are the same, so the
image can replace the one of an existing function; keep `FUNCTION_NAME` and
`ECR_REPOSITORY` in `service/.env.deploy.lambda`.

- **Callers that use `Invoke`** with an API Gateway event need
  `INVOKE_MODE=BUFFERED`. The script sets `response_stream` otherwise.
- **Documents that need a browser** are refused with `422 needs_browser`. To have
  them rendered, keep the Chromium function under another name and set
  `BROWSER_WORKER_FUNCTION` to it. The role of the function (or of the ECS task,
  for the server image) then needs `lambda:InvokeFunction` on it.
- **Templates of your own** come in a small layer on top of the image:

  ```dockerfile
  FROM ghcr.io/piyush-gambhir/pdf-everything-lambda:0.3.0
  COPY --chmod=a+rX templates/ /templates/
  ```

  Only documents of proven templates are drawn; this is how to
  [prove one](../service/crates/pdf-maker/README.md#prove-a-template). The files are
  read when a process starts, before it is locked up. The log says at the start how
  many there are, and which were made for another version and count for nothing.
  Build with `--provenance=false --sbom=false` (see below). Give each product an image
  with its own files only.

- **Give the function a role that can only write its log**, and invoke the
  Chromium function if there is one. Lambda refuses to
  filter system calls, so limits protect it instead: a document reaches no file and
  no network, but one that takes over its process could read the credentials of the
  role. [`service/README.md`](../service/README.md#the-sandbox-and-what-happens-without-it)
  has the details. `GET /ready` says `limits` under `sandbox`; a function whose
  limits do not hold answers no document. `SANDBOX=required` refuses there always.
- **After a worker crashes, the environment ends** once its answer is sent, and
  Lambda starts another. The log says so.
- Give it 1024 MB. Lambda gives processor time in proportion to memory, and a
  function with 512 MB, the least to use, was 4.5 times slower than one with 2048
  on the same document. A function that Chromium used has 2048 already: set
  `MEMORY_MB` to lower it.

`workers/pdf-worker/scripts/deploy-lambda.sh` still works and runs the same
script for `pdf-worker`. The Nest gateway does not sign its requests, so it
cannot call an IAM-protected function URL; a Lambda worker is for services that
call the worker directly.

### Limits on Lambda

- **Request body: about 4.4 MB of file data.** A function URL accepts 6 MB
  per request, and binary data travels base64-encoded (pdf-core-worker's JSON
  carries its files as base64 too). Lambda refuses a larger request with
  `413` before the worker sees it.
- **Replies: up to 200 MB.** The Lambda images stream their replies
  (`AWS_LWA_INVOKE_MODE=response_stream`), and the function URL must use the
  `RESPONSE_STREAM` invoke mode, which the deploy script sets. After the first
  6 MB a reply streams at up to 2 MB/s. A buffered URL stops at 6 MB with a bare
  `502`.
- **One request per environment.** Lambda starts another execution
  environment for each concurrent call, so the workers' admission limits never
  refuse a Lambda caller. A new environment takes a few seconds before its
  first reply; pdf-worker starts Chromium during that time.
- **Public endpoint.** Function URLs have no PrivateLink endpoint: callers in
  a VPC reach them through a NAT gateway or other internet egress. IAM
  authentication (below) decides who may call.

### Deploy

```bash
cp workers/pdf-core-worker/.env.deploy.example workers/pdf-core-worker/.env.deploy.lambda
```

Set at least:

```dotenv
AWS_REGION=ap-south-1
ECR_REPOSITORY=pdf-everything-pdf-core-worker
FUNCTION_NAME=pdf-everything-pdf-core-worker
LAMBDA_EXECUTION_ROLE_ARN=arn:aws:iam::<account-id>:role/<lambda-exec-role>
```

Then deploy:

```bash
bash workers/deploy-lambda.sh pdf-core-worker
```

`pdf-worker` works the same way with `workers/pdf-worker/.env.deploy.lambda`.
Deploy in the Region where the calling services run.

The script deploys by digest. It builds the Lambda image for the function's
architecture from the checked-out source and pushes it to ECR (or takes
`IMAGE_DIGEST`, an image already in ECR), checks that ECR holds that digest as
a single-platform image, and points the function at
`<repository>@sha256:...`. It then publishes a version, checks that the
version runs that digest, moves the alias (`ALIAS_NAME`, default `live`) to it
and prints the previous version for a rollback. The alias gets the function
URL that callers use: `AWS_IAM` authentication (or `FUNCTION_URL_AUTH=NONE`)
and the `RESPONSE_STREAM` invoke mode. Last, it sets the function's log group
to keep logs for `LOG_RETENTION_DAYS` (default 30) instead of forever.

A function that already exists keeps its configuration: its environment
variables survive (the script adds `AWS_LWA_INVOKE_MODE` and, when set, the
worker token), memory and timeout change only when `MEMORY_MB` or `TIMEOUT_S`
is set, and every update names the revision it read, so a change made in the
meantime fails the deploy instead of being overwritten. A new function gets
1024 MiB for `pdf-everything`, 2048 MiB for the others, and a 90-second timeout,
which leaves time to stream a large reply after a render that ran close to its 50-second deadline; pdf-worker needs at
least 1536 MiB for Chromium. The script refuses an `ARCHITECTURE` that differs
from an existing function's.

**Worker tokens.** An `AWS_IAM` caller puts its SigV4 signature in the
`Authorization` header, where these workers also read their bearer token, so
the script refuses `API_TOKEN` or `WORKER_API_TOKEN` with `AWS_IAM`, and stops
before changing anything if the function already has one set. IAM decides who
may call. With `FUNCTION_URL_AUTH=NONE` the URL is public: set the worker's
token, or protect the URL some other way.

**Buffered mode.** `INVOKE_MODE=BUFFERED` sets the function URL and the adapter
back to buffered replies, for callers that use Lambda's `Invoke` API instead
of the function URL. Replies then stop at about 6 MB; for pdf-worker, also set
`MAX_PDF_BYTES=4194304` on the function so a large PDF is refused with a clear
`422` instead.

**Lambda takes no image index.** It refuses the tag of an image for several
platforms, and one that `docker build` has given a provenance attestation. The
script builds without. When you build and push by hand, use
`docker buildx build --platform linux/arm64 --provenance=false --sbom=false --push`.

To deploy the published GHCR image `pdf-everything-lambda` instead of building
it, copy the platform manifest by digest (the publish workflow lists the digests
in its summary), so the image in ECR is
byte-for-byte the one that was published, then deploy that digest with
`IMAGE_DIGEST`. [`crane`](https://github.com/google/go-containerregistry/tree/main/cmd/crane)
copies a manifest without rewriting it (`docker pull` and `docker push` may
not):

```bash
export AWS_REGION=ap-south-1
export ECR_REPOSITORY=pdf-everything-lambda
export SOURCE=ghcr.io/piyush-gambhir/pdf-everything-lambda:0.3.0
export AWS_ACCOUNT_ID="$(aws sts get-caller-identity --query Account --output text)"
export ECR_REGISTRY="${AWS_ACCOUNT_ID}.dkr.ecr.${AWS_REGION}.amazonaws.com"

# The linux/arm64 manifest inside the published index.
export DIGEST="$(docker buildx imagetools inspect "${SOURCE}" --format \
  '{{range .Manifest.Manifests}}{{if eq .Platform.Architecture "arm64"}}{{.Digest}}{{end}}{{end}}')"

aws ecr describe-repositories \
  --region "${AWS_REGION}" \
  --repository-names "${ECR_REPOSITORY}" >/dev/null 2>&1 \
  || aws ecr create-repository \
    --region "${AWS_REGION}" \
    --repository-name "${ECR_REPOSITORY}"

aws ecr get-login-password --region "${AWS_REGION}" \
  | crane auth login "${ECR_REGISTRY}" --username AWS --password-stdin

crane copy "${SOURCE%%:*}@${DIGEST}" "${ECR_REGISTRY}/${ECR_REPOSITORY}:arm64-${DIGEST#sha256:}"
crane digest "${ECR_REGISTRY}/${ECR_REPOSITORY}:arm64-${DIGEST#sha256:}"   # prints ${DIGEST}

IMAGE_DIGEST="${DIGEST}" bash workers/deploy-lambda.sh pdf-everything
```

For an `x86_64` function, select `amd64` instead of `arm64`.

### Call a worker

Give each calling service's IAM role both actions; since late 2025 a function
URL needs `lambda:InvokeFunction` as well as `lambda:InvokeFunctionUrl`:

```json
{
  "Effect": "Allow",
  "Action": ["lambda:InvokeFunctionUrl", "lambda:InvokeFunction"],
  "Resource": [
    "arn:aws:lambda:<region>:<account-id>:function:<function-name>",
    "arn:aws:lambda:<region>:<account-id>:function:<function-name>:*"
  ]
}
```

A caller in another AWS account also needs both actions granted on the alias
with `aws lambda add-permission --qualifier live` (one statement per action).

Sign each request with SigV4 for service `lambda`. From Node.js, for example
with [`aws4fetch`](https://github.com/mhart/aws4fetch) and the AWS SDK's
credential chain:

```ts
import { fromNodeProviderChain } from '@aws-sdk/credential-providers';
import { AwsClient } from 'aws4fetch';

const credentials = fromNodeProviderChain();

async function renderHtml(html: string): Promise<Buffer> {
  // retries: 0, because aws4fetch otherwise repeats every 5xx and 429 up to 10 times.
  const aws = new AwsClient({
    ...(await credentials()),
    service: 'lambda',
    region: 'ap-south-1',
    retries: 0,
  });
  const res = await aws.fetch(`${PDF_WORKER_URL}v1/render/html`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ html }),
  });
  if (!res.ok) throw new Error(`pdf-worker ${res.status}: ${await res.text()}`);
  return Buffer.from(await res.arrayBuffer());
}
```

From a shell, `curl` signs requests itself:

```bash
eval "$(aws configure export-credentials --format env)"
curl --fail-with-body --aws-sigv4 "aws:amz:ap-south-1:lambda" \
  --user "$AWS_ACCESS_KEY_ID:$AWS_SECRET_ACCESS_KEY" \
  -H "x-amz-security-token: $AWS_SESSION_TOKEN" \
  -H 'content-type: application/json' \
  -d '{"markdown":"# Hello"}' \
  "${PDF_WORKER_URL}v1/render/markdown" -o hello.pdf
```

Errors that come from Lambda rather than the worker: `403` (the caller's
role lacks one of the two actions, or the signature is wrong), `413` (request
over 6 MB), `429` (the account or function is out of concurrency; retry with
backoff) and `502` (the function crashed or timed out before replying). If the
function times out while a reply is streaming, the caller gets a `200` whose
body stops early, so raise `TIMEOUT_S` rather than cut it close.

### Operating notes

- Send traffic to the alias URL, not the unqualified function: `$LATEST`
  changes during a deploy, a version never does, and moving the alias back to
  the printed previous version is the rollback.
- Lambda loads a container image lazily. A new environment that must read
  image data Lambda has not cached yet starts far more slowly (pdf-worker's
  Chromium most of all), so invoke a newly deployed version once before
  sending it traffic.
- A function nobody calls for a long time goes `Inactive`. Calls then fail
  until Lambda has restored it, which can take a minute or more, so callers
  should retry with backoff rather than once. Deleting
  the image a version uses from ECR also makes it `Inactive`, so keep ECR
  lifecycle rules away from images that a version still runs.
- To cap how many copies one worker may run at once (and protect the
  account's other functions), reserve concurrency:
  `aws lambda put-function-concurrency --function-name <name> --reserved-concurrent-executions 20`.

### Upgrading an existing pdf-worker function

The Lambda image now streams its replies and no longer lowers `MAX_PDF_BYTES`
to 4 MiB. Earlier versions of the script put the function URL on the
unqualified function, in buffered mode. `workers/deploy-lambda.sh` sets the
function's `AWS_LWA_INVOKE_MODE` first and switches that URL to
`RESPONSE_STREAM` straight after, so replies through it fail only for the few
seconds in between; deploy when traffic is low. That URL follows `$LATEST`:
move callers to the alias URL the script prints. An existing function keeps
its timeout, so set `TIMEOUT_S=90` for this first deploy: the PDF limit rises
to 25 MiB, and a large PDF needs time to stream. When the previous version
buffered its replies, the printed rollback includes the command that switches
the alias URL back to `BUFFERED`. A deploy by other means must set the function
URL's invoke mode to `RESPONSE_STREAM`, or set `AWS_LWA_INVOKE_MODE=buffered`
(and `MAX_PDF_BYTES=4194304`) on the function.

## Deploy to another container platform

For ECS/Fargate, Kubernetes, Railway, Render, Fly.io, or a VM:

1. Deploy the standard image, not the Lambda image.
2. Expose the container's configured `PORT`.
3. Allocate about 2 GiB memory initially.
4. Set `API_TOKEN` from a secret manager, or keep the service private.
5. Use `/health` for liveness and `/ready` for readiness.
6. Start with concurrency `1` or `2` per replica.
7. Pin an immutable tag or digest and roll forward deliberately.

Example Kubernetes probes:

```yaml
livenessProbe:
  httpGet:
    path: /health
    port: 8010
readinessProbe:
  httpGet:
    path: /ready
    port: 8010
```

## How images are released

The repository owns release automation:

1. `.github/workflows/workers-ci.yml` installs, builds, formats, and tests the
   worker.
2. CI builds the standard image, runs the real-Chromium integration tests
   inside it (network sealing, limits, browser recovery, timings), and renders
   one HTML and one Markdown document with it.
3. When the repository variable `PUBLISH_PDF_LAMBDA` is `true`, CI also
   verifies that both Lambda images build. The adapter image comes from ECR
   Public, which rate-limits GitHub's shared runners.
4. `.github/workflows/publish-worker-images.yml` publishes the standard and
   Lambda images to GHCR only after verification succeeds.
5. GitHub records OCI metadata and build attestations for both outputs.

Changes under `workers/**` on `main` publish new `latest` and immutable
`sha-...` images. To publish a human version:

```bash
git tag workers-v1.0.0
git push origin workers-v1.0.0
```

Consumers then deploy:

```text
ghcr.io/piyush-gambhir/pdf-everything-pdf-worker:1.0.0
ghcr.io/piyush-gambhir/pdf-everything-pdf-worker-lambda:1.0.0
```

## Gateway integration

The NestJS gateway exposed the browser operations through
`/api/v1/render/html` and `/api/v1/render/markdown`. Configure
`PDF_RENDER_WORKER_URL` and `PDF_RENDER_WORKER_TOKEN` on Nest; the token must
match `API_TOKEN` on this worker. Keep the worker origin private. The static
console calls only Nest and never receives worker credentials.

## Platform references

- [GitHub Container Registry](https://docs.github.com/en/packages/working-with-a-github-packages-registry/working-with-the-container-registry)
- [Deploying container images to Cloud Run](https://docs.cloud.google.com/run/docs/deploying)
- [Cloud Run concurrency](https://docs.cloud.google.com/run/docs/about-concurrency)
- [Cloud Run secrets](https://docs.cloud.google.com/run/docs/configuring/services/secrets)
- [AWS Lambda container images](https://docs.aws.amazon.com/lambda/latest/dg/images-create.html)
- [Copying multi-platform images between registries](https://docs.docker.com/build/ci/github-actions/copy-image-registries/)
