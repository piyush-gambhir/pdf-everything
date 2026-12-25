# syntax=docker/dockerfile:1

# Default target: the standard container image. `--target lambda` builds the
# AWS Lambda image (same app plus the Lambda Web Adapter extension).
ARG LAMBDA_ADAPTER_IMAGE=public.ecr.aws/awsguru/aws-lambda-adapter:1.1.0@sha256:17cfd08eff1dfea3f6a9a1e9c65fdac80aa4919b6085e746615530f43f57d2f1

FROM ${LAMBDA_ADAPTER_IMAGE} AS lambda-adapter

FROM --platform=$BUILDPLATFORM node:26.15.1-bookworm-slim AS prepare
RUN npm install --global --allow-scripts=pnpm pnpm@12.30.1
ENV PNPM_HOME=/pnpm
ENV PATH=$PNPM_HOME/bin:$PNPM_HOME:$PATH
ENV TURBO_TELEMETRY_DISABLED=1
WORKDIR /app
COPY package.json ./
RUN pnpm add -g turbo@^2
COPY . .
RUN turbo prune @pdf-everything/pdf-core-worker --docker

FROM node:26.15.1-bookworm-slim AS base
WORKDIR /app
RUN npm install --global --allow-scripts=pnpm pnpm@12.30.1
ENV PNPM_HOME=/pnpm
ENV PATH=$PNPM_HOME/bin:$PNPM_HOME:$PATH

FROM base AS deps
COPY --from=prepare /app/out/json/ ./
RUN --mount=type=cache,id=pnpm,target=/pnpm/store \
  pnpm install --frozen-lockfile

FROM deps AS build
COPY tsconfig.base.json ./
COPY --from=prepare /app/out/full/ ./

ARG TURBO_TEAMID=
RUN --mount=type=secret,id=turbo_token \
    TURBO_TOKEN="$(cat /run/secrets/turbo_token 2>/dev/null || true)" \
    pnpm exec turbo run build --filter=@pdf-everything/pdf-core-worker...

RUN pnpm --filter @pdf-everything/pdf-core-worker deploy --prod --legacy /prod \
 && chmod -R a+rX /prod

FROM node:26.15.1-bookworm-slim AS app
WORKDIR /app
ENV NODE_ENV=production PORT=8020
LABEL org.opencontainers.image.source="https://github.com/piyush-gambhir/pdf-everything" \
      org.opencontainers.image.description="PDF core operations worker" \
      org.opencontainers.image.licenses="MIT"

COPY --from=build /prod ./
COPY --from=build /app/workers/pdf-core-worker/dist ./dist
CMD ["node", "dist/http/index.js"]

# Lambda's filesystem is read-only except /tmp. Replies stream, so they are not
# held to Lambda's 6 MB buffered-response limit; the function URL must use the
# RESPONSE_STREAM invoke mode (workers/deploy-lambda.sh sets it).
FROM app AS lambda
COPY --from=lambda-adapter /lambda-adapter /opt/extensions/lambda-adapter
ENV AWS_LWA_PORT=8020 \
    AWS_LWA_READINESS_CHECK_PATH=/ready \
    AWS_LWA_INVOKE_MODE=response_stream \
    HOME=/tmp
LABEL org.opencontainers.image.description="AWS Lambda image for the PDF core operations worker"

FROM app AS runner
USER node
EXPOSE 8020
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
  CMD node -e "fetch('http://127.0.0.1:' + process.env.PORT + '/health').then(r => { if (!r.ok) process.exit(1) }).catch(() => process.exit(1))"
