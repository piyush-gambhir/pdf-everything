#!/usr/bin/env bash
# Everything again where the kernel refuses what that of AWS Lambda refuses:
#   PDF_IMAGE=pdf-everything:local PDF_LAMBDA_IMAGE=pdf-everything-lambda:local tests/lambda/check.sh
set -euo pipefail
cd "$(dirname "$0")/.."
export PDF_DOCKER_ARGS="--security-opt seccomp=$PWD/lambda/seccomp.json --env SANDBOX=limits"

node contract/run.mjs
pnpm exec vitest run
# Every design through the Lambda image, by events, in PDF_LAMBDA_MEMORY (512 MB).
# The designs are no templates.
PDF_LAMBDA_ENV=ACCEPT_UNPROVEN_TEMPLATES=true node lambda/gateway.mjs uv run --with-requirements ../fidelity/requirements.txt \
  python ../fidelity/compare.py

# With an image that is built with `--build-arg FEATURES=crash-test`: what follows a crash.
if [ -n "${PDF_CRASH_IMAGE:-}" ]; then
  PDF_LAMBDA_IMAGE="$PDF_CRASH_IMAGE" PDF_LAMBDA_ENV=ACCEPT_UNPROVEN_TEMPLATES=true \
    node lambda/gateway.mjs node lambda/crash.mjs
fi
