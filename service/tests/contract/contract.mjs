// Compares the public API with what v0.2.0 answered: status, headers and body of each request in
// cases.mjs.
//
//   node contract.mjs check http://127.0.0.1:3001     compares, and names each difference
//   node contract.mjs record http://127.0.0.1:3001    writes v0.2.0.json anew
//
// `differs.mjs` lists what is different on purpose.
import { readFileSync, writeFileSync } from 'node:fs';
import { request } from 'node:http';
import { cases } from './cases.mjs';
import { differs } from './differs.mjs';

const [mode, origin] = process.argv.slice(2);
const path = new URL('./v0.2.0.json', import.meta.url);

/** Not fetch, which adds headers of its own and hides some answers. */
function send({ method, path, headers = {}, body, length, chunked }) {
  const data = body === undefined ? undefined : Buffer.from(body);
  const size = length ?? (chunked ? undefined : data?.length);
  return new Promise((resolve, reject) => {
    const sent = request(
      origin + path,
      {
        method,
        agent: false,
        headers: { ...headers, ...(size === undefined ? {} : { 'content-length': size }) },
      },
      (answer) => {
        const parts = [];
        answer.on('data', (part) => parts.push(part));
        answer.on('end', () => {
          sent.destroy();
          resolve({
            status: answer.statusCode,
            headers: answer.headers,
            body: Buffer.concat(parts),
          });
        });
        answer.on('error', reject);
      },
    );
    sent.on('error', reject);
    if (data) sent.write(data);
    if (length === undefined) sent.end();
  });
}

/** What two servers can agree on: no times, ids or bytes of PDFs. */
function comparable({ status, headers, body }) {
  const { date: _date, connection: _connection, 'keep-alive': _alive, ...kept } = headers;
  const type = kept['content-type'] ?? '';
  let content;
  if (type.startsWith('application/pdf')) content = 'a PDF';
  else if (type.includes('json') && body.length) content = JSON.parse(body);
  else content = body.toString();
  const text = JSON.stringify(content)
    ?.replaceAll(/[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}/g, 'ID')
    .replaceAll(/\d{4}-\d\d-\d\dT[\d:.]+Z/g, 'TIME');
  const varies = text !== JSON.stringify(content) || type.startsWith('application/pdf');
  content = text === undefined ? null : JSON.parse(text);
  if (type.startsWith('application/pdf') || varies) {
    const hide = (meta) => {
      if (meta && typeof meta === 'object') {
        for (const [key, value] of Object.entries(meta)) {
          if (key === 'sha256' || (key === 'size' && meta.mime === 'application/pdf'))
            meta[key] = 'VARIES';
          else hide(value);
        }
      }
    };
    hide(content);
    if (kept.etag) kept.etag = kept.etag.replace(/^(W\/)?".*"$/, '$1"VARIES"');
    if (kept['content-length']) kept['content-length'] = 'VARIES';
  }
  if (kept['last-modified']) {
    kept['last-modified'] = 'VARIES';
    kept.etag = 'VARIES';
  }
  return { status, headers: kept, body: content };
}

const known = mode === 'record' ? {} : JSON.parse(readFileSync(path));
const answers = {};
let wrong = 0;
for (const one of cases) {
  if (answers[one.name]) throw new Error(`Two cases have the name ${one.name}`);
  const answer = comparable(await send(one));
  answers[one.name] = answer;
  if (mode === 'record') continue;
  const expected = differs(one.name, structuredClone(known[one.name]));
  if (expected.skip) continue;
  const lines = [];
  const all = new Set([...Object.keys(expected.headers), ...Object.keys(answer.headers)]);
  if (answer.status !== expected.status)
    lines.push(`status ${expected.status} -> ${answer.status}`);
  for (const name of [...all].sort()) {
    // `differs` sets what may be anything to undefined.
    if (name in expected.headers && expected.headers[name] === undefined) continue;
    if (answer.headers[name] !== expected.headers[name]) {
      lines.push(`${name}: ${expected.headers[name]} -> ${answer.headers[name]}`);
    }
  }
  const open = (value) => (value && typeof value === 'object' ? Object.entries(value) : []);
  for (const [key, value] of open(expected.body)) {
    if (value === undefined && answer.body) answer.body[key] = undefined;
  }
  const [before, after] = [expected.body, answer.body].map((body) => JSON.stringify(body));
  if (before !== after)
    lines.push(`body: ${before?.slice(0, 700)}\n     -> ${after?.slice(0, 700)}`);
  if (lines.length) {
    wrong++;
    console.log(`DIFFERS ${one.name}\n  ${lines.join('\n  ')}`);
  }
}
if (mode === 'record') writeFileSync(path, `${JSON.stringify(answers, null, 1)}\n`);
console.log(`${cases.length} requests, ${wrong} differ.`);
process.exit(wrong ? 1 : 0);
