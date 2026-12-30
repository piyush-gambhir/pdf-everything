// Checks that large files that worked in v0.2.0 work here too. Runs in a container beside the
// services, with a directory of real PDFs (*.pdf) and pictures (*.jpg, *.png):
//   node large.mjs DIRECTORY NAME=http://host:3001 ...
// Prints, for each case, the status and the time of each service.
import { readdirSync, readFileSync } from 'node:fs';

const [directory, ...services] = process.argv.slice(2);
const read = (name) => readFileSync(`${directory}/${name}`);
const names = readdirSync(directory);
const pdfs = names.filter((name) => name.endsWith('.pdf')).sort();
const pictures = names.filter((name) => /\.(jpg|png)$/.test(name)).sort();
const times = (count, name) => Array(count).fill(name);

const cases = [];
const add = (label, route, field, files, options = {}) =>
  cases.push({ label, route, field, files, options });
for (const name of pdfs) {
  for (const [route, options] of [
    ['organize/rotate', { angle: 90 }],
    ['organize/split', { mode: 'each' }],
    ['organize/extract-pages', { pages: '1' }],
    ['edit/watermark', { text: 'DRAFT' }],
    ['edit/page-numbers', {}],
    ['misc/page-size-convert', { targetSize: 'a5' }],
    ['convert-from/extract-text', {}],
    ['forms/flatten', {}],
  ]) {
    add(`${route} ${name}`, route, 'file', [name], options);
  }
}
const largest = pdfs.map((name) => [read(name).length, name]).sort((a, b) => b[0] - a[0])[0][1];
add('merge all', 'organize/merge', 'files', pdfs);
for (const count of [4, 8, 15]) {
  add(`merge ${count} x ${largest}`, 'organize/merge', 'files', times(count, largest));
}
for (const name of pictures) {
  add(`picture ${name}`, 'convert-to/images-to-pdf', 'files', [name]);
  for (const count of [4, 10]) {
    add(`${count} x ${name}`, 'convert-to/images-to-pdf', 'files', times(count, name));
  }
}

// Both refuse more than 100 MB in all; one such case for each picture is enough.
const size = ({ files }) => files.reduce((sum, name) => sum + read(name).length, 0);

let worse = 0;
for (const { label, route, field, files, options } of cases.filter((one) => size(one) < 400e6)) {
  const results = [];
  for (const service of services) {
    const [name, origin] = service.split('=');
    const body = new FormData();
    for (const file of files) body.append(field, new Blob([read(file)]), file);
    body.append('options', JSON.stringify(options));
    const began = performance.now();
    let status;
    let why = '';
    try {
      const response = await fetch(`${origin}/api/v1/${route}`, { method: 'POST', body });
      const answer = Buffer.from(await response.arrayBuffer());
      status = response.status;
      if (status !== 200) why = ` ${JSON.parse(answer).title}`;
    } catch (error) {
      status = 0;
      why = ` ${error.cause?.code ?? error}`;
    }
    results.push({
      name,
      status,
      text: `${status}${why} ${Math.round(performance.now() - began)} ms`,
    });
  }
  const isWorse = results[0].status === 200 && results.at(-1).status !== 200;
  if (isWorse) worse++;
  const differs = results.some(({ status }) => status !== 200);
  if (differs || files.length > 1 || files[0] === largest || pictures.includes(files[0])) {
    console.log(
      `${isWorse ? 'WORSE ' : ''}${label}: ${results.map(({ name, text }) => `${name} ${text}`).join(', ')}`,
    );
  }
}
console.log(`${cases.length} cases, ${worse} worked only in ${services[0].split('=')[0]}.`);
process.exit(worse ? 1 : 0);
