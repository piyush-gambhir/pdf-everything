# Deploy to AWS Lambda

The image `pdf-everything-lambda` renders HTML and Markdown and answers Lambda
itself. It is the target `lambda` of `service/Dockerfile`.

## Replacing a Chromium function with `pdf-everything`

The paths, the JSON, the events and `AWS_LWA_INVOKE_MODE` are the same, so the
image can replace the one of an existing function; keep `FUNCTION_NAME` and
`ECR_REPOSITORY` in `service/.env.deploy.lambda`.

- **Callers that use `Invoke`** with an API Gateway event need
  `INVOKE_MODE=BUFFERED`. The script sets `response_stream` otherwise.
- **Documents that need a browser** are refused with `422 needs_browser`. To have
  them rendered, keep [a Chromium function](#a-chromium-function-as-the-backup)
  under another name and set `BROWSER_WORKER_FUNCTION` to it. The role of the function (or of the ECS task,
  for the server image) then needs `lambda:InvokeFunction` on it.
- **Templates of your own** come in a small layer on top of the image:

  ```dockerfile
  FROM ghcr.io/piyush-gambhir/pdf-everything-lambda:1.0.0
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

## A Chromium function as the backup

A function that already runs the Chromium worker of version 0.2.0 can stay as it is.
The service calls it through Lambda's `Invoke` API, so it needs buffered replies
(`AWS_LWA_INVOKE_MODE=buffered`; the image itself says `response_stream`).

Its image was not published to GHCR as 0.2.0, only the one for containers was. To
create the function, build it from the tag, with the deploy script of that version:

```bash
git worktree add ../pdf-everything-0.2.0 v0.2.0
cd ../pdf-everything-0.2.0
cp workers/pdf-worker/.env.deploy.example workers/pdf-worker/.env.deploy.lambda
# Set the AWS values, a FUNCTION_NAME of its own, and INVOKE_MODE=BUFFERED.
bash workers/deploy-lambda.sh pdf-worker
```

Then set `BROWSER_WORKER_FUNCTION=<function-name>:live` on the service. A server
outside of Lambda can use `BROWSER_WORKER_URL` with the published container
`ghcr.io/piyush-gambhir/pdf-everything-pdf-worker:0.2.0` instead.

Without a Chromium function, only Markdown and documents of proven templates are
rendered, and all others get `422 needs_browser`.

## Limits on Lambda

- **Request body: about 4.4 MB of file data.** A function URL accepts 6 MB
  per request, and binary data travels base64-encoded. Lambda refuses a larger request with
  `413` before the worker sees it.
- **Replies: up to 200 MB.** The Lambda images stream their replies
  (`AWS_LWA_INVOKE_MODE=response_stream`), and the function URL must use the
  `RESPONSE_STREAM` invoke mode, which the deploy script sets. After the first
  6 MB a reply streams at up to 2 MB/s. A buffered URL stops at 6 MB with a bare
  `502`.
- **One request per environment.** Lambda starts another execution
  environment for each concurrent call, so a caller is never refused because
  others are busy.
- **Public endpoint.** Function URLs have no PrivateLink endpoint: callers in
  a VPC reach them through a NAT gateway or other internet egress. IAM
  authentication (below) decides who may call.

## Deploy

```bash
cp service/.env.deploy.example service/.env.deploy.lambda
```

Set at least:

```dotenv
AWS_REGION=ap-south-1
ECR_REPOSITORY=pdf-everything
FUNCTION_NAME=pdf-everything
LAMBDA_EXECUTION_ROLE_ARN=arn:aws:iam::<account-id>:role/<lambda-exec-role>
```

Then deploy:

```bash
bash service/deploy-lambda.sh pdf-everything
```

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
1024 MiB and a 90-second timeout,
which leaves time to stream a large reply after a render that ran close to its deadline. The script refuses an `ARCHITECTURE` that differs
from an existing function's.

**Worker tokens.** An `AWS_IAM` caller puts its SigV4 signature in the
`Authorization` header, where the service also reads its bearer token, so
the script refuses `API_TOKEN` with `AWS_IAM`, and stops
before changing anything if the function already has one set. IAM decides who
may call. With `FUNCTION_URL_AUTH=NONE` the URL is public: set the worker's
token, or protect the URL some other way.

**Buffered mode.** `INVOKE_MODE=BUFFERED` sets the function URL and the adapter
back to buffered replies, for callers that use Lambda's `Invoke` API instead
of the function URL. Replies then stop at about 6 MB, and a larger PDF is refused with a clear `422`.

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
export SOURCE=ghcr.io/piyush-gambhir/pdf-everything-lambda:1.0.0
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

IMAGE_DIGEST="${DIGEST}" bash service/deploy-lambda.sh pdf-everything
```

For an `x86_64` function, select `amd64` instead of `arm64`.

## Call a worker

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

## Operating notes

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
