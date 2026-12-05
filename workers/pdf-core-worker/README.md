# pdf-core-worker

Internal execution service for the 17 non-browser PDF operations exposed by the
NestJS gateway. It owns all `pdf-lib`, `pdfjs-dist`, and `sharp` processing.

The public API remains in `backend/`. This worker exposes an authenticated
internal protocol at `POST /v1/execute/:operation`; callers should normally use
the Nest API rather than call it directly.

```bash
pnpm --filter @pdf-everything/pdf-core-worker dev
```

Defaults to port `8020`. Set `WORKER_API_TOKEN` on both this service and
`PDF_CORE_WORKER_TOKEN` on the Nest gateway.

## AWS Lambda

`docker build --target lambda -f workers/pdf-core-worker/Dockerfile .` (from
the repository root) builds the same server with the AWS Lambda Web Adapter.
To build, push and deploy it behind a function URL:

```bash
cp workers/pdf-core-worker/.env.deploy.example workers/pdf-core-worker/.env.deploy.lambda
bash workers/deploy-lambda.sh pdf-core-worker
```

Callers sign requests with SigV4 and leave `WORKER_API_TOKEN` unset; a request
carries at most about 4.4 MB of file data. See
[Deploy to AWS Lambda](../DEPLOYMENT.md#deploy-to-aws-lambda).
