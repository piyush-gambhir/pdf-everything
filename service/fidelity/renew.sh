#!/bin/sh
# Renews the Chromium references: renders every design with the pdf-worker image.
#   sh fidelity/renew.sh [IMAGE] [DESIGNS] [REFERENCES]
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
image="${1:-ghcr.io/piyush-gambhir/pdf-everything-pdf-worker:0.2.0}"
designs="$(cd "${2:-$here/designs}" && pwd)"
mkdir -p "${3:-$here/references}"
references="$(cd "${3:-$here/references}" && pwd)"
name="pdf-maker-references-$$"
trap 'docker rm --force "$name" >/dev/null 2>&1' EXIT

docker run --detach --name "$name" --network none --user root \
  --volume "$designs:/designs:ro" --volume "$references:/references" "$image" >/dev/null
docker exec --interactive "$name" node --input-type=module - <<'NODE'
import { existsSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
const url = 'http://127.0.0.1:8010';
for (let i = 0; i < 150; i++) {
  if (await fetch(`${url}/ready`).then((r) => r.ok, () => false)) break;
  await new Promise((resolve) => setTimeout(resolve, 200));
}
for (const file of readdirSync('/designs').sort()) {
  const [, name, type] = /^(.*)\.(html|md)$/.exec(file) ?? [];
  if (!name) continue;
  const kind = type === 'md' ? 'markdown' : 'html';
  const options = `/designs/${name}.json`;
  const response = await fetch(`${url}/v1/render/${kind}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      [kind]: readFileSync(`/designs/${file}`, 'utf8'),
      options: existsSync(options) ? JSON.parse(readFileSync(options, 'utf8')) : undefined,
    }),
  });
  if (!response.ok) throw new Error(`${name}: ${response.status} ${await response.text()}`);
  writeFileSync(`/references/${name}.pdf`, Buffer.from(await response.arrayBuffer()));
  console.log(name);
}
NODE
