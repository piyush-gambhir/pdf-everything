#!/bin/sh
# Renews the Chromium references: renders every design with the pdf-worker image, and records the
# image and the hash of every file in origin.json. compare.py fails where one is not that file.
#   sh fidelity/renew.sh [IMAGE] [DESIGNS] [REFERENCES]
# A design whose file is as recorded keeps its reference, if the image is the same.
set -eu
here="$(cd "$(dirname "$0")" && pwd)"
image="${1:-ghcr.io/piyush-gambhir/pdf-everything-pdf-worker:0.2.0}"
designs="$(cd "${2:-$here/designs}" && pwd)"
mkdir -p "${3:-$here/references}"
references="$(cd "${3:-$here/references}" && pwd)"
name="pdf-maker-references-$$"
trap 'docker rm --force "$name" >/dev/null 2>&1' EXIT

docker image inspect "$image" >/dev/null 2>&1 || docker pull --quiet "$image" >/dev/null

# The digest in the registry: the image id is another hash where Docker keeps images the old way.
digest="$(docker image inspect --format '{{range .RepoDigests}}{{println .}}{{end}}' "$image" | sed -n '1s/.*@//p')"
[ -n "$digest" ] || digest="$(docker image inspect --format '{{.Id}}' "$image")"

docker run --detach --name "$name" --network none --user root \
  --volume "$designs:/designs:ro" --volume "$references:/references" "$image" >/dev/null
docker exec --interactive --env IMAGE="$image" --env DIGEST="$digest" "$name" node --input-type=module - <<'NODE'
import { createHash } from 'node:crypto';
import { existsSync, readFileSync, readdirSync, unlinkSync, writeFileSync } from 'node:fs';
const hash = (path) => createHash('sha256').update(readFileSync(path)).digest('hex');
const record = '/references/origin.json';
const before = existsSync(record) ? JSON.parse(readFileSync(record, 'utf8')) : { files: {} };
const files = {};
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
  const pdf = `/references/${name}.pdf`;
  files[file] = hash(`/designs/${file}`);
  if (existsSync(options)) files[`${name}.json`] = hash(options);
  const same = (key, path) => before.files[key] === (existsSync(path) ? hash(path) : undefined);
  if (
    before.digest === process.env.DIGEST &&
    existsSync(pdf) &&
    same(file, `/designs/${file}`) &&
    same(`${name}.json`, options) &&
    same(`${name}.pdf`, pdf)
  ) {
    files[`${name}.pdf`] = before.files[`${name}.pdf`];
    continue;
  }
  const response = await fetch(`${url}/v1/render/${kind}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      [kind]: readFileSync(`/designs/${file}`, 'utf8'),
      options: existsSync(options) ? JSON.parse(readFileSync(options, 'utf8')) : undefined,
    }),
  });
  if (!response.ok) throw new Error(`${name}: ${response.status} ${await response.text()}`);
  writeFileSync(pdf, Buffer.from(await response.arrayBuffer()));
  files[`${name}.pdf`] = hash(pdf);
  console.log(name);
}
for (const file of readdirSync('/references')) {
  if (file.endsWith('.pdf') && !files[file]) unlinkSync(`/references/${file}`);
}
const origin = { image: process.env.IMAGE, digest: process.env.DIGEST, files };
writeFileSync(record, JSON.stringify(origin, null, 1) + '\n');
NODE
