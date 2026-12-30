// Runs beside the containers; see measure.mjs. Prints its numbers as JSON.
import { readdirSync, readFileSync } from 'node:fs';
import { deflateSync } from 'node:zlib';

const api = `${process.env.API}/api`;
const ids = process.env.GROUPS.split(',');

/** The directories of the control groups, which count all processes of a container. */
const groups = [];
(function find(path, depth) {
  for (const entry of readdirSync(path, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    if (ids.some((id) => entry.name.includes(id))) groups.push(`${path}/${entry.name}`);
    else if (depth < 4) find(`${path}/${entry.name}`, depth + 1);
  }
})('/cgroup', 0);
if (groups.length !== ids.length) throw new Error(`${groups.length} control groups`);
const number = (group, file, key) =>
  Number(
    readFileSync(`${group}/${file}`, 'utf8')
      .split('\n')
      .find((line) => line.startsWith(`${key} `))
      .split(' ')[1],
  );
const sum = (file, key) => groups.reduce((all, group) => all + number(group, file, key), 0);
const memory = () => sum('memory.stat', 'anon') / (1 << 20);
const processor = () => sum('cpu.stat', 'usage_usec') / 1000;
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

/** Pages of text, as a program would write them. */
function pdf(pages) {
  const objects = [
    '<< /Type /Catalog /Pages 2 0 R >>',
    '',
    '<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>',
  ].map(Buffer.from);
  const kids = [];
  for (let page = 1; page <= pages; page++) {
    const lines = Array.from(
      { length: 40 },
      (_, line) => `(Page ${page} line ${line}: the quick brown fox jumps over the lazy dog) Tj T*`,
    );
    const data = deflateSync(`BT /F 10 Tf 14 TL 40 790 Td ${lines.join(' ')} ET`);
    objects.push(
      Buffer.concat([
        Buffer.from(`<< /Filter /FlateDecode /Length ${data.length} >>\nstream\n`),
        data,
        Buffer.from('\nendstream'),
      ]),
    );
    kids.push(`${objects.length + 1} 0 R`);
    objects.push(
      Buffer.from(
        `<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents ${objects.length} 0 R /Resources << /Font << /F 3 0 R >> >> >>`,
      ),
    );
  }
  objects[1] = Buffer.from(`<< /Type /Pages /Count ${pages} /Kids [${kids.join(' ')}] >>`);
  const parts = [Buffer.from('%PDF-1.5\n')];
  let at = parts[0].length;
  const offsets = objects.map((object, index) => {
    const start = at;
    const part = Buffer.concat([
      Buffer.from(`${index + 1} 0 obj\n`),
      object,
      Buffer.from('\nendobj\n'),
    ]);
    parts.push(part);
    at += part.length;
    return start;
  });
  parts.push(
    Buffer.from(
      `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${offsets
        .map((offset) => `${String(offset).padStart(10, '0')} 00000 n \n`)
        .join('')}trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${at}\n%%EOF`,
    ),
  );
  return Buffer.concat(parts);
}

function svg(size) {
  return Buffer.from(
    `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}"><rect width="100%" height="100%" fill="teal"/><circle cx="50%" cy="50%" r="40%" fill="gold"/></svg>`,
  );
}

const files = (field, list, options, query = '') => {
  return (route) => {
    const body = new FormData();
    for (const file of list) body.append(field, new Blob([file]), 'input.pdf');
    body.append('options', JSON.stringify(options));
    return fetch(`${api}/v1/${route}${query}`, { method: 'POST', body });
  };
};
const json = (body) => (route) =>
  fetch(`${api}/v1/${route}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify(body),
  });

const [short, middle, long] = [pdf(4), pdf(50), pdf(500)];
const invoice = `<!doctype html><style>body{font:14px sans-serif}table{width:100%;border-collapse:collapse}td{border-bottom:1px solid #ccc;padding:6px}</style><h1>Invoice 1042</h1><table>${Array.from({ length: 25 }, (_, i) => `<tr><td>Item ${i + 1}<td>${i + 2} x 12.50<td>${((i + 2) * 12.5).toFixed(2)}`).join('')}</table>`;
const report = Array.from(
  { length: 30 },
  (_, i) =>
    `## Section ${i + 1}\n\n${'Some words about the matter, with **weight**. '.repeat(20)}\n\n| A | B |\n| - | - |\n| 1 | 2 |\n`,
).join('\n');

const cases = {
  'rotate, 4 pages': ['organize/rotate', files('file', [short], { angle: 90 })],
  'merge, 2 x 50 pages': ['organize/merge', files('files', [middle, middle], {})],
  'watermark, 50 pages': ['edit/watermark', files('file', [middle], { text: 'DRAFT' })],
  'text, 50 pages': ['convert-from/extract-text', files('file', [middle], {})],
  'split, 50 pages': ['organize/split', files('file', [middle], { mode: 'each' })],
  'rotate, 500 pages': ['organize/rotate', files('file', [long], { angle: 90 })],
  'image, 1 megapixel': ['convert-to/images-to-pdf', files('files', [svg(1000)], {})],
  'HTML invoice, 1 page': ['render/html', json({ html: invoice })],
  'Markdown report, 30 sections': ['render/markdown', json({ markdown: report })],
};

const results = {};
async function call([route, send]) {
  const began = performance.now();
  const response = await send(route);
  await response.arrayBuffer();
  if (response.status !== 200) throw new Error(`${route}: ${response.status}`);
  return performance.now() - began;
}

for (let attempt = 0; ; attempt++) {
  try {
    if ((await fetch(`${api}/health`)).ok) break;
  } catch {
    if (attempt > 600) throw new Error('It does not answer.');
  }
  await sleep(50);
}
await sleep(4000);
results['idle, before any request, MB'] = Math.round(memory());
for (const name of ['HTML invoice, 1 page', 'rotate, 4 pages', 'text, 50 pages']) {
  results[`first request: ${name}, ms`] = Math.round(await call(cases[name]));
}
for (const [name, request] of Object.entries(cases)) {
  const runs = name.includes('500') || name.includes('split') ? 12 : 30;
  for (let i = 0; i < 5; i++) await call(request);
  const before = processor();
  const times = [];
  for (let i = 0; i < runs; i++) times.push(await call(request));
  await sleep(300);
  const used = (processor() - before) / runs;
  times.sort((a, b) => a - b);
  results[`${name}, ms (processor ms)`] = `${times[runs >> 1].toFixed(0)} (${used.toFixed(0)})`;
}
await sleep(3000);
results['idle, after requests, MB'] = Math.round(memory());

// Mixed work from six clients at once. A service that is busy says 503, and is asked again.
let done = false;
let most = 0;
const watch = (async () => {
  while (!done) {
    most = Math.max(most, memory());
    await sleep(20);
  }
})();
const names = Object.keys(cases);
let [finished, refused] = [0, 0];
const times = [];
const end = performance.now() + 30_000;
await Promise.all(
  Array.from({ length: 6 }, async (_, worker) => {
    for (let i = worker; performance.now() < end; i++) {
      const [route, send] = cases[names[i % names.length]];
      const began = performance.now();
      for (;;) {
        const response = await send(route);
        await response.arrayBuffer();
        if (response.status === 200) break;
        if (response.status !== 503) throw new Error(`${route}: ${response.status}`);
        refused++;
        await sleep(20);
      }
      times.push(performance.now() - began);
      finished++;
    }
  }),
);
done = true;
await watch;
times.sort((a, b) => a - b);
results['mixed load: most memory, MB'] = Math.round(most);
results['mixed load: requests per second'] = (finished / 30).toFixed(1);
results['mixed load: median ms'] = Math.round(times[times.length >> 1]);
results['mixed load: 95 % within ms'] = Math.round(times[Math.floor(times.length * 0.95)]);
results['mixed load: refused as busy'] = refused;
console.log(JSON.stringify(results));
