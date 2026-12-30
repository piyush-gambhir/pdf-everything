/** Files that are damaged, or made to do harm. None may hurt the request that follows. */
import { deflateSync, inflateSync } from 'node:zlib';
import { PDFDocument, StandardFonts } from 'pdf-lib';
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { extractPages, mergePdfs, post } from './client.js';

/** A file from the bodies of its objects, of which the first is the catalog. */
function build(objects: Array<string | Buffer>): Buffer {
  const parts = [Buffer.from('%PDF-1.5\n')];
  const length = () => parts.reduce((sum, part) => sum + part.length, 0);
  const offsets = objects.map((object, index) => {
    const at = length();
    parts.push(Buffer.from(`${index + 1} 0 obj\n`), Buffer.from(object), Buffer.from('\nendobj\n'));
    return at;
  });
  const start = length();
  const table = offsets.map((at) => `${String(at).padStart(10, '0')} 00000 n \n`).join('');
  parts.push(
    Buffer.from(
      `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n${table}trailer\n<</Size ${objects.length + 1}/Root 1 0 R>>\nstartxref\n${start}\n%%EOF`,
    ),
  );
  return Buffer.concat(parts);
}

const stream = (dict: string, data: Buffer) =>
  Buffer.concat([
    Buffer.from(`<<${dict}/Length ${data.length}>>\nstream\n`),
    data,
    Buffer.from('\nendstream'),
  ]);

const CATALOG = '<</Type/Catalog/Pages 2 0 R>>';
const PAGES = '<</Type/Pages/Kids[3 0 R]/Count 1>>';
const page = (more = '') => `<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 300]${more}>>`;

const everything: Array<[string, unknown]> = [
  ['merge', {}],
  ['split', { mode: 'each' }],
  ['rotate', { angle: 90 }],
  ['extract-pages', { pages: '1' }],
  ['remove-pages', { pages: '1' }],
  ['watermark', { text: 'x' }],
  ['page-numbers', {}],
  ['resize-pages', { scale: 2 }],
  ['forms-fill', { fields: { a: 'x' }, flatten: true }],
  ['forms-flatten', {}],
  ['forms-extract', {}],
  ['extract-text', {}],
];

/** What each operation says to a file; it may refuse, but always answers. */
async function statuses(file: Buffer): Promise<Record<string, number>> {
  const answers: Record<string, number> = {};
  for (const [operation, options] of everything) {
    const reply = await post(operation, [file], options);
    const body = await reply.json();
    answers[operation] = reply.status;
    // What it does not refuse has to be a result that can be used.
    const files: string[] = reply.ok && 'data' in body ? [body.data].flat() : [];
    for (const data of files) {
      const doc = await PDFDocument.load(Buffer.from(data, 'base64'));
      expect(doc.getPageCount(), operation).toBeGreaterThan(0);
    }
  }
  return answers;
}

const refused = (answers: Record<string, number>) =>
  Object.entries(answers).filter(([, status]) => ![200, 422].includes(status));

describe('hostile files', () => {
  let good: Buffer;

  beforeAll(async () => {
    const doc = await PDFDocument.create();
    const font = await doc.embedFont(StandardFonts.Helvetica);
    for (let i = 1; i <= 3; i++) {
      const added = doc.addPage([300, 300]);
      added.drawText(`Page ${i}`, { font });
      doc.getForm().createTextField(`f${i}`).addToPage(added, { width: 50, height: 20 });
    }
    good = Buffer.from(await doc.save({ useObjectStreams: false }));
  });

  afterEach(async () => {
    expect((await PDFDocument.load(await mergePdfs([good, good]))).getPageCount()).toBe(6);
  });

  it('a page tree, a form and an outline that go round in circles', async () => {
    const circles = [
      build([CATALOG, '<</Type/Pages/Kids[2 0 R 3 0 R 2 0 R]/Count 9/Parent 2 0 R>>', page()]),
      build([
        CATALOG,
        '<</Type/Pages/Kids[3 0 R]/Count 1/Parent 3 0 R>>',
        '<</Type/Page/Parent 2 0 R>>',
      ]),
      build([
        '<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[4 0 R 5 0 R]>>/StructTreeRoot 6 0 R/Names<</Dests 7 0 R>>>>',
        PAGES,
        page('/Annots[4 0 R 5 0 R 8 0 R]'),
        '<</T(a)/FT/Tx/Kids[4 0 R 5 0 R]/Parent 5 0 R/Rect[0 0 9 9]/Subtype/Widget>>',
        '<</T(b)/FT/Tx/Kids[4 0 R]/Parent 4 0 R/Rect[0 0 9 9]/Subtype/Widget>>',
        '<</Type/StructTreeRoot/K 6 0 R>>',
        '<</Kids[7 0 R 7 0 R]>>',
        '<</Subtype/Link/Dest(x)/Rect[0 0 1 1]>>',
      ]),
      build([CATALOG, PAGES, '3 0 R']),
      build([CATALOG, PAGES, page('/Contents 4 0 R/Rotate 5 0 R'), '[4 0 R 4 0 R]', '5 0 R']),
    ];
    for (const file of circles) expect(refused(await statuses(file))).toEqual([]);
  });

  it('deep nesting', async () => {
    const deep = (open: string, close: string) => open.repeat(50_000) + close.repeat(50_000);
    for (const value of [deep('[', ']'), deep('<</A', '>>'), deep('(', ')')]) {
      expect(refused(await statuses(build([CATALOG, PAGES, page(`/X ${value}`)])))).toEqual([]);
    }
  });

  it('small streams that unpack to a great deal', async () => {
    // 256 MB in one stream of 256 kB, and the same packed again.
    const size = 1 << 28;
    const zeros = deflateSync(Buffer.alloc(size, 32), { level: 9 });
    const bomb = deflateSync(zeros, { level: 9 });
    expect(inflateSync(inflateSync(bomb))).toHaveLength(size);
    expect(size / bomb.length).toBeGreaterThan(100_000);
    const twice = '/Filter[/FlateDecode/FlateDecode]';
    const files = [
      build([CATALOG, PAGES, page('/Contents 4 0 R'), stream('/Filter/FlateDecode', zeros)]),
      build([CATALOG, PAGES, page('/Contents 4 0 R'), stream(twice, bomb)]),
      build([CATALOG, PAGES, page(), stream(`/Type/ObjStm/N 1/First 9${twice}`, bomb)]),
    ];
    for (const file of files) {
      expect(file.length).toBeLessThan(2_000_000);
      expect(refused(await statuses(file))).toEqual([]);
    }
  });

  it('drawings that call themselves', async () => {
    const calls = (name: string) => Buffer.from(`/${name} Do `.repeat(20));
    const form = (number: number) =>
      `/Type/XObject/Subtype/Form/BBox[0 0 9 9]/Resources<</XObject<</A ${number} 0 R>>>>`;
    const file = build([
      CATALOG,
      PAGES,
      page('/Contents 4 0 R/Resources<</XObject<</A 5 0 R>>>>'),
      stream('', calls('A')),
      stream(form(6), calls('A')),
      stream(form(7), calls('A')),
      stream(form(8), calls('A')),
      stream(form(5), calls('A')),
    ]);
    // PDFium crashes on this one, in a process that is only for this file.
    expect(refused(await statuses(file))).toEqual([['extract-text', 500]]);
  });

  it('images that claim to be huge, and an SVG that repeats itself', async () => {
    const png = Buffer.from(
      '89504e470d0a1a0a0000000d49484452000186a0000186a00806000000' + '00000000',
      'hex',
    );
    const use = (level: number) =>
      `<g id="g${level}">${`<use href="#g${level + 1}"/>`.repeat(10)}</g>`;
    const svg = (inside: string, size = 100) =>
      Buffer.from(
        `<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="${size}" height="${size}">${inside}</svg>`,
      );
    const laughs =
      [...Array(12).keys()].map(use).join('') + '<rect id="g12" width="1" height="1"/>';
    const entities = Buffer.from(
      `<!DOCTYPE svg [<!ENTITY a "${'x'.repeat(1000)}">${[...'bcdefgh']
        .map((letter, i) => `<!ENTITY ${letter} "${`&${'abcdefg'[i]};`.repeat(10)}">`)
        .join(
          '',
        )}]><svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><text>&h;</text></svg>`,
    );
    const files = [png, svg('', 1e6), svg(laughs), entities, Buffer.from([0xff, 0xd8, 0xff])];
    for (const file of files) {
      const reply = await post('images-to-pdf', [file], {});
      expect([400, 500, 504]).toContain(reply.status);
      expect(await reply.json()).toMatchObject({ error: expect.any(String) });
    }
  });

  it('files with errors at random places', async () => {
    let seed = 1;
    const random = (below: number) => {
      seed = (seed * 48271) % 2147483647;
      return seed % below;
    };
    const odd: Record<string, number> = {};
    for (let i = 0; i < 60; i++) {
      const file = Buffer.from(good);
      for (let j = 0; j < 1 + random(12); j++) file[random(file.length)] = random(256);
      const cut = i % 4 === 0 ? file.subarray(0, random(file.length)) : file;
      const [operation, options] = everything[i % everything.length]!;
      const reply = await post(operation, [cut], options);
      const body = await reply.json();
      if (![200, 422].includes(reply.status))
        odd[`${i} ${operation}: ${body.message}`] = reply.status;
    }
    expect(odd).toEqual({});
  });

  it('a file whose cross-references are wrong, which is mended', async () => {
    const text = good.toString('latin1');
    const wrong = text.replace(/startxref\n\d+/, 'startxref\n12');
    expect(wrong).not.toBe(text);
    const pages = await extractPages(Buffer.from(wrong, 'latin1'), { pages: '2' });
    expect((await PDFDocument.load(pages)).getPageCount()).toBe(1);
  });
});
