// The requests of the contract test. What v0.2.0 answered to each is in v0.2.0.json.

import { gzipSync } from 'node:zlib';

/** A PDF of so many empty pages, small enough to read here. */
export function pdf(pages = 3) {
  const kids = Array.from({ length: pages }, (_, i) => `${i + 3} 0 R`).join(' ');
  const objects = [
    '<< /Type /Catalog /Pages 2 0 R >>',
    `<< /Type /Pages /Count ${pages} /Kids [${kids}] >>`,
    ...Array.from(
      { length: pages },
      () => '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 400 600] /Resources << >> >>',
    ),
  ];
  let text = '%PDF-1.4\n';
  const offsets = objects.map((object, i) => {
    const at = text.length;
    text += `${i + 1} 0 obj\n${object}\nendobj\n`;
    return at;
  });
  const start = text.length;
  text += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
  for (const at of offsets) text += `${String(at).padStart(10, '0')} 00000 n \n`;
  text += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${start}\n%%EOF\n`;
  return text;
}

const BOUNDARY = 'contract-test-boundary';

/** A multipart body, written out so that also odd ones can be sent. */
function form(parts, end = `--${BOUNDARY}--\r\n`) {
  const text = parts
    .map(({ head, body }) => `--${BOUNDARY}\r\n${head.join('\r\n')}\r\n\r\n${body}\r\n`)
    .join('');
  return {
    headers: { 'content-type': `multipart/form-data; boundary=${BOUNDARY}` },
    body: Buffer.from(text + end),
  };
}
const field = (name, body) => ({
  head: [`Content-Disposition: form-data; name="${name}"`],
  body,
});
const file = (name, body = pdf(), filename = 'my report.pdf', type = 'application/pdf') => ({
  head: [
    `Content-Disposition: form-data; name="${name}"; filename="${filename}"`,
    ...(type ? [`Content-Type: ${type}`] : []),
  ],
  body,
});
const json = (value, type = 'application/json') => ({
  headers: { 'content-type': type },
  body: typeof value === 'string' ? value : JSON.stringify(value),
});
const urlencoded = (body) => json(body, 'application/x-www-form-urlencoded');

const cases = [];
const add = (name, path, request = {}, method = 'POST') =>
  cases.push({ name, path: `/api${path}`, method, ...request });
const get = (name, path, headers = {}, method = 'GET') =>
  cases.push({ name, path, method, headers });

// Routes
get('health', '/api/health');
get('health, other spelling', '/API/Health/');
get('health, asked with HEAD', '/api/health', {}, 'HEAD');
get('health, already known', '/api/health', {
  'if-none-match': 'W/"2e-t63qgKh9BCojUrrxp00UWfGjlvs"',
});
get('health, with an origin', '/api/health', { origin: 'https://console.example.com' });
get('no route', '/api/nope?a=b');
get('no route outside the API', '/nope');
get('no route at the root', '/');
get('a POST route asked with GET', '/api/v1/organize/merge');
get('a GET route asked with PUT', '/api/health', {}, 'PUT');
get('OpenAPI document', '/api/docs-json');
get('OpenAPI document as YAML', '/api/docs-yaml');
get('docs page', '/api/docs');
get('docs page, with a slash', '/api/docs/');
get('docs page, by name', '/api/docs/index.html');
get('docs script', '/api/docs/swagger-ui-init.js');
get('docs style', '/api/docs/swagger-ui.css', {}, 'HEAD');
get('docs file that is not there', '/api/docs/nope.js');
get(
  'preflight',
  '/api/v1/files',
  {
    origin: 'https://console.example.com',
    'access-control-request-method': 'POST',
    'access-control-request-headers': 'content-type,x-other',
  },
  'OPTIONS',
);
get('OPTIONS without an origin', '/api/v1/files', {}, 'OPTIONS');

// Files that are not there
for (const [method, path] of [
  ['GET', ''],
  ['DELETE', ''],
  ['GET', '/content'],
  ['HEAD', '/content'],
]) {
  get(`${method} of an unknown file${path}`, `/api/v1/files/unknown%20id${path}`, {}, method);
}

// Bodies
const render = '/v1/render/html';
add('broken JSON', render, json('{"html":'));
add('JSON that is no object', render, json('3'));
add('an empty JSON body', render, json(''));
add('a JSON array', render, json([]));
add('null', '/v1/organize/rotate', json('null'));
add('JSON over the limit', render, json({ html: 'x'.repeat(8 * 1024 * 1024) }));
add('JSON of another type', '/v1/organize/rotate', json({ fileIds: [] }, 'application/vnd.x+json'));
add(
  'JSON in another character set',
  '/v1/organize/rotate',
  json('{}', 'application/json; charset=latin1'),
);
add('an unknown encoding', '/v1/organize/rotate', {
  headers: { 'content-type': 'application/json', 'content-encoding': 'zstd-x' },
  body: '{}',
});
add('no body', '/v1/organize/rotate');
add('no body to render', render);
add('a text body', '/v1/organize/rotate', json('hello', 'text/plain'));
add(
  'a form in the address style',
  '/v1/organize/rotate',
  urlencoded('fileIds[]=unknown&options=%7B%7D'),
);
add('a multipart body without a boundary', '/v1/files', json('x', 'multipart/form-data'));
add('a multipart body that ends early', '/v1/files', form([file('file')], ''));
add('an empty multipart body', '/v1/files', { ...form([]), body: '' });
add('a multipart body with no parts', '/v1/files', form([]));
add(
  'a part without a name',
  '/v1/files',
  form([{ head: ['Content-Disposition: form-data'], body: 'x' }]),
);
add('a part without a disposition', '/v1/files', form([{ head: ['X-Other: 1'], body: 'x' }]));
add('a length over the limit', '/v1/files', {
  ...form([file('file')]),
  length: 100 * 1024 * 1024 + 1,
});
add('no declared length', '/v1/files', { ...form([file('file')]), chunked: true });

// Uploads
add('an upload', '/v1/files', form([file('file')]));
add('an upload without a type', '/v1/files', form([file('file', 'x', 'a.bin', '')]));
add('an upload with a path and an accent', '/v1/files', form([file('file', 'x', 'dir/ré.pdf')]));
add('an upload with quotes in its name', '/v1/files', form([file('file', 'x', 'a \\"b\\".pdf')]));
add(
  'an upload with an unusual type',
  '/v1/files',
  form([file('file', 'x', 'a.txt', 'Text/Plain; charset=utf-8')]),
);
add('a JSON body in gzip', '/v1/organize/rotate', {
  headers: { 'content-type': 'application/json', 'content-encoding': 'gzip' },
  body: gzipSync('{"fileIds":["nope"],"options":{"angle":90}}'),
});
get('stored files without an id', '/api/v1/files');
get('the API without a path', '/api');
add(
  'an upload with a path of Windows',
  '/v1/files',
  form([file('file', 'x', 'C:\\\\dir\\\\b.pdf')]),
);
add(
  'an upload with an encoded name',
  '/v1/files',
  form([
    {
      head: [
        'Content-Disposition: form-data; name="file"; filename*=UTF-8\'\'r%C3%A9sum%C3%A9.pdf',
      ],
      body: 'x',
    },
  ]),
);
add('an upload with an empty name', '/v1/files', form([file('file', 'x', '')]));
add('an upload in the wrong field', '/v1/files', form([file('files')]));
add('two uploads for one file', '/v1/files', form([file('file'), file('file')]));
add('an upload as JSON', '/v1/files', json({ file: 'x' }));
add('a text in the place of a file', '/v1/files', form([field('file', 'x')]));
add('a file on a render route', render, form([field('options', '{"html":"<p>x"}'), file('file')]));
add(
  'too many files to merge',
  '/v1/organize/merge',
  form(Array.from({ length: 51 }, () => file('files', 'x'))),
);
add(
  'too many fields',
  '/v1/organize/rotate',
  form(Array.from({ length: 201 }, (_, i) => field(`a${i}`, 'x'))),
);

// File references
const rotate = '/v1/organize/rotate';
for (const [name, fileIds] of [
  ['missing', undefined],
  ['no list', 'x'],
  ['an empty list', []],
  ['too many', ['a', 'b']],
  ['an empty id', [' ']],
  ['a number', [1]],
  ['an unknown id', ['nope']],
]) {
  add(`file ids: ${name}`, rotate, json({ fileIds, options: { angle: 90 } }));
}
add('file ids: too many to merge', '/v1/organize/merge', json({ fileIds: Array(51).fill('a') }));
add(
  'file ids in a form',
  rotate,
  form([field('fileIds[]', 'nope'), field('options', '{"angle":90}')]),
);
add('file ids in a form, repeated', rotate, form([field('fileIds', 'a'), field('fileIds', 'b')]));

// Options
add('options that are no JSON', rotate, form([file('file'), field('options', '{x')]));
add('options as an array', rotate, form([file('file'), field('options', '[]')]));
add('options as null', rotate, form([file('file'), field('options', 'null')]));
add('empty options', rotate, form([file('file'), field('options', ' ')]));
add('options with a bracket name', rotate, form([file('file'), field('options[angle]', '90')]));
add('options twice', rotate, form([file('file'), field('options', '{}'), field('options', '{}')]));
const routes = {
  '/v1/organize/merge': [
    'files',
    [{ outputFilename: '' }, { outputFilename: 3 }, { outputFilename: 'x'.repeat(201) }],
  ],
  '/v1/organize/split': [
    'file',
    [
      {},
      { mode: 'pages' },
      { mode: 'ranges' },
      { mode: 'ranges', ranges: [] },
      { mode: 'ranges', ranges: ['1', 'x', 2] },
      { mode: 'ranges', ranges: '1' },
      'text',
    ],
  ],
  [rotate]: [
    'file',
    [
      {},
      { angle: 45 },
      { angle: '90' },
      { angle: null },
      { angle: 90, pages: '' },
      { angle: 90, pages: 'x' },
      { angle: 90, pages: '0' },
      { angle: 90, pages: '3-1' },
      { angle: 90, pages: 3 },
      { angle: 90, pages: null },
      3,
      true,
    ],
  ],
  '/v1/organize/remove-pages': ['file', [{}, { pages: '1, 2 ' }, { pages: ['1'] }]],
  '/v1/organize/extract-pages': ['file', [{}, { pages: '9007199254740992' }]],
  '/v1/organize/reorder': [
    'file',
    [
      {},
      { order: [] },
      { order: [0] },
      { order: [1.5] },
      { order: ['1'] },
      { order: 1 },
      { order: [-1, 2e20, null] },
    ],
  ],
  '/v1/organize/crop': [
    'file',
    [
      {},
      { marginPoints: 3 },
      { marginPoints: { top: -1, left: '2' } },
      { marginPoints: { top: 0.5 }, pages: '-' },
    ],
  ],
  '/v1/edit/watermark': [
    'file',
    [
      {},
      { text: '' },
      { text: 'x'.repeat(201) },
      { text: 'x', position: 'middle' },
      { text: 'x', fontSize: 7 },
      { text: 'x', fontSize: 401 },
      { text: 'x', fontSize: 20.5 },
      { text: 'x', fontSize: '20' },
      { text: 'x', opacity: 0, rotation: 181 },
      { text: 'x', opacity: 1.01, rotation: -180.5 },
      { text: 3, pages: 'a' },
    ],
  ],
  '/v1/edit/page-numbers': [
    'file',
    [
      { format: 'x', position: 3, fontSize: 5, margin: -1, startNumber: 0 },
      { fontSize: 73, margin: 201, startNumber: 1.5 },
      { startNumber: 1e300 },
      { fontSize: null },
    ],
  ],
  '/v1/edit/metadata': [
    'file',
    [
      { title: 'x'.repeat(501), author: 3 },
      { keywords: [''] },
      { keywords: Array(51).fill('a') },
      { keywords: 'x' },
      { keywords: ['a', 3, 'x'.repeat(101)] },
    ],
  ],
  '/v1/convert-to/images-to-pdf': [
    'files',
    [
      { pageSize: 'b5', orientation: 'x', margin: 145, fit: 'x' },
      { margin: 1.5 },
      { margin: true },
    ],
  ],
  '/v1/convert-from/extract-text': ['file', [{ preserveBlankLines: 'yes' }]],
  '/v1/misc/resize-pages': ['file', [{ scale: 0.05 }, { scale: 5, pages: '1,' }, { scale: '1' }]],
  '/v1/misc/page-size-convert': [
    'file',
    [{}, { targetSize: 'auto' }, { targetSize: 'a4', orientation: 'auto', fitMode: 'x' }],
  ],
  '/v1/forms/fill': [
    'file',
    [
      {},
      { fields: [] },
      { fields: { a: 1 } },
      { fields: { a: null, b: ['x', 3] } },
      { fields: {}, flatten: 1 },
    ],
  ],
};
for (const [path, [name, wrong]] of Object.entries(routes)) {
  for (const options of wrong) {
    const text = JSON.stringify(options);
    const label = text.length > 90 ? `${text.slice(0, 80)}… (${text.length})` : text;
    add(`${path.split('/').pop()} ${label}`, path, form([file(name), field('options', text)]));
  }
}
for (const body of [
  {},
  { html: '' },
  { html: 3 },
  { html: '<p>x', format: 'A3' },
  { html: '<p>x', printBackground: 'yes' },
  { html: '<p>x', margin: 3 },
  { html: '<p>x', margin: { top: 3, side: 'x' } },
  { html: '<p>x', navigationTimeoutMs: 999 },
  { html: '<p>x', navigationTimeoutMs: 120001 },
  { html: '<p>x', navigationTimeoutMs: 1000.5 },
  { options: '{"html":3}' },
  { options: 'x' },
  { html: 'x'.repeat(5_000_001) },
  { html: '<p>x', margin: { top: 'calc(1px)' } },
]) {
  const text = JSON.stringify(body);
  add(
    `html ${text.length > 90 ? `${text.slice(0, 40)}… (${text.length})` : text}`,
    render,
    json(body),
  );
}
for (const body of [
  {},
  { markdown: '# x', template: 'x' },
  { markdown: '# x', title: 'x'.repeat(501), format: null },
]) {
  const text = JSON.stringify(body);
  add(
    `markdown ${text.length > 90 ? `${text.slice(0, 40)}… (${text.length})` : text}`,
    '/v1/render/markdown',
    json(body),
  );
}

// Operations that fail
add('a file that is no PDF', rotate, form([file('file', 'x'), field('options', '{"angle":90}')]));
add(
  'pages that are not there',
  '/v1/organize/extract-pages',
  form([file('file'), field('options', '{"pages":"9"}')]),
);
add(
  'all pages removed',
  '/v1/organize/remove-pages',
  form([file('file'), field('options', '{"pages":"1-3"}')]),
);
add(
  'an order of too few pages',
  '/v1/organize/reorder',
  form([file('file'), field('options', '{"order":[1,2]}')]),
);
add(
  'an order with a page that is not there',
  '/v1/organize/reorder',
  form([file('file'), field('options', '{"order":[1,2,9]}')]),
);

// Operations that work
const work = (name, path, field_, options, parts = [file(field_)]) =>
  add(name, path, form([...parts, field('options', JSON.stringify(options))]));
work('merge', '/v1/organize/merge', 'files', {}, [file('files'), file('files')]);
work('merge with a name', '/v1/organize/merge?output=binary', 'files', {
  outputFilename: 'a b/ü.pdf',
});
work('merge into a reference', '/v1/organize/merge?output=ref', 'files', {
  outputFilename: 'joined',
});
work('split', '/v1/organize/split', 'file', { mode: 'ranges', ranges: ['1-2', '3'] });
work('rotate', rotate, 'file', { angle: 90, pages: '1' });
work('rotate into a reference', `${rotate}?output=ref`, 'file', { angle: 90 });
work('rotate with output twice', `${rotate}?output=ref&output=ref`, 'file', { angle: 90 });
work('remove pages', '/v1/organize/remove-pages', 'file', { pages: '1' });
work('extract pages', '/v1/organize/extract-pages', 'file', { pages: '3,1' });
work('reorder', '/v1/organize/reorder', 'file', { order: [3, 2, 1] });
work('crop', '/v1/organize/crop', 'file', { marginPoints: {} });
work('watermark', '/v1/edit/watermark', 'file', { text: 'DRAFT' });
work('page numbers', '/v1/edit/page-numbers', 'file', {});
work('metadata', '/v1/edit/metadata', 'file', { title: 'A' });
work('extract text', '/v1/convert-from/extract-text', 'file', {});
work('extract text of a name without an ending', '/v1/convert-from/extract-text', 'file', {}, [
  file('file', pdf(), 'plain'),
]);
work('resize', '/v1/misc/resize-pages', 'file', {});
work('convert', '/v1/misc/page-size-convert', 'file', { targetSize: 'letter' });
work('fill a form that has no fields', '/v1/forms/fill', 'file', {
  fields: { 'a ü,b': 'x', c: true },
});
work('flatten', '/v1/forms/flatten', 'file', {});
work('extract a form', '/v1/forms/extract', 'file', {});
add('html', render, json({ html: '<!doctype html><p>x' }));
add('html into a reference', `${render}?output=ref`, json({ html: '<!doctype html><p>x' }));
add('html in a form', render, form([field('options', '{"html":"<p>x"}')]));
add('html in the address style', render, urlencoded('html=%3Cp%3Ex'));
add('markdown', '/v1/render/markdown', json({ markdown: '# x', template: 'rca', title: 'y' }));

export { cases };
