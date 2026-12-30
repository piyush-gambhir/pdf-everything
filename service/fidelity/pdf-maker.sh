#!/bin/sh
# Renders a folder of documents with an image of the service (PDF_IMAGE), for prove.py and accept.py:
#   pdf-maker.sh prove|check|try DOCUMENTS OUT
# TEMPLATES_DIR names template files, for `check`.
set -eu
mkdir -p "$3"
in="$(cd "$2" && pwd)" out="$(cd "$3" && pwd)"
templates=""
[ -z "${TEMPLATES_DIR:-}" ] || templates="--volume=$(cd "$TEMPLATES_DIR" && pwd):/templates:ro"
exec docker run --rm --network none --user "$(id -u):$(id -g)" ${templates:+"$templates"} \
  --volume "$in:/in:ro" --volume "$out:/out" "${PDF_IMAGE:-pdf-everything:local}" "$1" /in /out
