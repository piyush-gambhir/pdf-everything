#!/bin/sh
# Starts an image twice, without and with a token, and runs the black-box tests against it.
#   sh workers/pdf-tools/tests/run.sh IMAGE [vitest arguments]
set -eu
image=$1
shift
core=$(cd "$(dirname "$0")/../../pdf-core-worker" && pwd)
names="pdf-tools-test-open-$$ pdf-tools-test-guarded-$$"
trap 'docker rm --force $names >/dev/null 2>&1 || true' EXIT

start() {
  docker run --detach --read-only --cap-drop ALL --security-opt no-new-privileges \
    --memory 2g --cpus 2 --publish 127.0.0.1::8020 "$@" >/dev/null
}
address() {
  echo "http://$(docker port "$1" 8020/tcp)"
}
# shellcheck disable=SC2086
set -- "$(echo $names | cut -d' ' -f1)" "$(echo $names | cut -d' ' -f2)" "$@"
start --name "$1" "$image"
start --name "$2" --env WORKER_API_TOKEN=test-token "$image"
PDF_TOOLS_URL=$(address "$1")
PDF_TOOLS_GUARDED_URL=$(address "$2")
export PDF_TOOLS_URL PDF_TOOLS_GUARDED_URL
for url in "$PDF_TOOLS_URL" "$PDF_TOOLS_GUARDED_URL"; do
  curl --fail --silent --show-error --retry 20 --retry-delay 1 --retry-all-errors "$url/ready"
done
first=$1
shift 2
if ! pnpm --dir "$core" exec vitest run \
  --config ../pdf-tools/tests/blackbox/vitest.config.mjs "$@"; then
  docker logs "$first"
  exit 1
fi
