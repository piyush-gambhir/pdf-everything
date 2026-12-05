#!/usr/bin/env bash
# Kept for existing instructions; the deploy logic lives in workers/deploy-lambda.sh.
set -euo pipefail
exec bash "$(cd "$(dirname "$0")/../.." && pwd)/deploy-lambda.sh" pdf-worker "$@"
