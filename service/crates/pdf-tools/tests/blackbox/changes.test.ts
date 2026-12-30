/** What pdf-tools does differently from pdf-core-worker, or what that worker cannot do. */
import { createHash } from 'node:crypto';
import {
  decodePDFRawStream,
  degrees,
  PDFArray,
  PDFDict,
  PDFDocument,
  PDFName,
  PDFNumber,
  PDFRawStream,
  PDFRef,
  PDFString,
  TextAlignment,
  type PDFObject,
} from 'pdf-lib';
import { getDocument } from 'pdfjs-dist/legacy/build/pdf.mjs';
import sharp from 'sharp';
import { describe, expect, it } from 'vitest';
import {
  addPageNumbers,
  extractFormData,
  extractPages,
  extractText,
  fillForm,
  flattenForm,
  imagesToPdf,
  mergePdfs,
  post,
  removePages,
  rotatePdf,
  splitPdf,
  watermarkPdf,
} from './client.js';

const name = (key: string) => PDFName.of(key);
const save = async (doc: PDFDocument) => Buffer.from(await doc.save());

async function blank(pages = 1, size: [number, number] = [595, 842]): Promise<Buffer> {
  const doc = await PDFDocument.create();
  for (let i = 0; i < pages; i++) doc.addPage(size);
  return save(doc);
}

/** The drawing instructions of the look that a widget has now. */
async function look(pdf: Buffer, field: string, widget = 0): Promise<string> {
  const doc = await PDFDocument.load(pdf);
  const dict = doc.getForm().getField(field).acroField.getWidgets()[widget]!.dict;
  let normal: PDFObject | undefined = dict.lookup(name('AP'), PDFDict).lookup(name('N'));
  if (normal instanceof PDFDict) normal = normal.lookup(dict.lookup(name('AS'), PDFName));
  return Buffer.from(decodePDFRawStream(normal as PDFRawStream).decode()).toString('latin1');
}

const places = (drawing: string) =>
  [...drawing.matchAll(/^1 0 0 1 (\S+) (\S+) Tm$/gm)].map((match) => Number(match[1]));

/** The texts that a page or a look says it shows, for readers that search and copy. */
async function marked(pdf: Buffer): Promise<string[]> {
  return (await streams(pdf)).flatMap((stream) =>
    [...stream.matchAll(/ActualText <FEFF([0-9A-F]*)>/g)].map((match) =>
      Buffer.from(match[1]!, 'hex').swap16().toString('utf16le'),
    ),
  );
}

/** Every stream of a file, unpacked, whether anything leads to it or not. */
async function streams(pdf: Buffer): Promise<string[]> {
  const doc = await PDFDocument.load(pdf);
  return doc.context
    .enumerateIndirectObjects()
    .flatMap(([, object]) =>
      object instanceof PDFRawStream && !/DCTDecode/.test(object.dict.toString())
        ? [Buffer.from(decodePDFRawStream(object).decode()).toString('latin1')]
        : [],
    );
}

const runsToTheLeft = (text: string) => /[\u0590-\u06ff]/.test(text);

describe('watermarks', () => {
  /** The middle of the capital letters on the page. */
  async function middle(pdf: Buffer): Promise<[number, number]> {
    const doc = await getDocument({ data: new Uint8Array(pdf) }).promise;
    const { items } = await (await doc.getPage(1)).getTextContent();
    const item = items.find((entry) => 'str' in entry && entry.str.trim() !== '');
    if (!item || !('str' in item)) throw new Error('There is no text.');
    const [a, b, , , x, y] = item.transform as number[];
    const size = Math.hypot(a!, b!);
    const [cos, sin] = [a! / size, b! / size];
    const [right, up] = [item.width / 2, (0.718 * size) / 2];
    return [x! + right * cos - up * sin, y! + right * sin + up * cos];
  }

  it.each([-45, 0, 30, 90, 180])('is in the middle of the page at %i degrees', async (rotation) => {
    const [x, y] = await middle(await watermarkPdf(await blank(), { text: 'DRAFT', rotation }));
    expect(Math.abs(x - 595 / 2)).toBeLessThan(1);
    expect(Math.abs(y - 842 / 2)).toBeLessThan(1);
  });

  it.each([
    ['Hindi', 'गोपनीय'],
    ['Arabic', 'سري للغاية'],
    ['Hebrew', 'סודי'],
    ['Bengali', 'গোপনীয়'],
    ['Tamil', 'ரகசியம்'],
    ['Thai', 'ลับ'],
    ['Russian', 'ЧЕРНОВИК'],
    ['Greek', 'ΣΧΕΔΙΟ'],
    ['Chinese', '机密文件'],
    ['Japanese', '下書きコピー'],
    ['Korean', '기밀'],
    ['mixed', 'DRAFT गोपनीय 2026 机密'],
  ])('can be in %s', async (_, text) => {
    const pdf = await watermarkPdf(await blank(), { text, rotation: 0, fontSize: 30 });
    expect(await marked(pdf)).toEqual([text]);
    // PDFium gives the letters of such words in reverse, though the PDF has them in order.
    if (!runsToTheLeft(text)) expect((await extractText(pdf)).text).toBe(text);
    // Only the characters that are needed come along.
    expect(pdf.length).toBeLessThan(40_000);
  });

  it('says which character it has no font for', async () => {
    const reply = await post('watermark', [await blank()], { text: 'Top 🚀' });
    expect(reply.status).toBe(400);
    expect((await reply.json()).message).toContain('🚀');
  });
});

describe('images', () => {
  const picture = () =>
    sharp({ create: { width: 60, height: 40, channels: 3, background: '#3366cc' } });

  it.each([
    ['JPEG', () => picture().jpeg().toBuffer()],
    ['CMYK JPEG', () => picture().toColourspace('cmyk').jpeg().toBuffer()],
    ['PNG', () => picture().png().toBuffer()],
    ['PNG with a palette', () => picture().png({ palette: true }).toBuffer()],
    ['16 bit PNG', () => picture().toColourspace('rgb16').png().toBuffer()],
    ['WebP', () => picture().webp().toBuffer()],
    ['GIF', () => picture().gif().toBuffer()],
    ['TIFF', () => picture().tiff({ compression: 'lzw' }).toBuffer()],
    ['AVIF', () => picture().avif().toBuffer()],
    [
      'SVG',
      async () =>
        Buffer.from(
          '<svg xmlns="http://www.w3.org/2000/svg" width="60" height="40"><rect width="60" height="40" fill="#3366cc"/></svg>',
        ),
    ],
  ])('takes %s', async (_, make) => {
    const file = await make();
    const doc = await PDFDocument.load(await imagesToPdf([file], { pageSize: 'auto', margin: 0 }));
    expect(doc.getPage(0).getSize()).toEqual({ width: 60, height: 40 });
    const images = doc.context
      .enumerateIndirectObjects()
      .map(([, object]) => object)
      .filter((object): object is PDFRawStream => object instanceof PDFRawStream)
      .filter((object) => object.dict.get(name('Subtype')) === name('Image'));
    expect(images).toHaveLength(1);
    const isJpeg = images[0]!.dict.get(name('Filter')) === name('DCTDecode');
    const pixels = isJpeg
      ? await sharp(images[0]!.contents).toColourspace('srgb').raw().toBuffer()
      : decodePDFRawStream(images[0]!).decode();
    const color = pixels.subarray(0, 3);
    // Ink cannot show this blue, so the picture itself says what is right.
    const expected = await sharp(file).toColourspace('srgb').removeAlpha().raw().toBuffer();
    [...expected.subarray(0, 3)].forEach((part, index) =>
      expect(Math.abs(color[index]! - part)).toBeLessThan(12),
    );
    expect(expected[2]).toBeGreaterThan(expected[0]! + 60);
  });

  it('keeps the transparency of a PNG', async () => {
    const background = { r: 200, g: 30, b: 10, alpha: 0.5 };
    const png = await sharp({ create: { width: 6, height: 4, channels: 4, background } })
      .png()
      .toBuffer();
    const all = (await streams(await imagesToPdf([png], {}))).map((stream) =>
      Buffer.from(stream, 'latin1'),
    );
    expect(all).toContainEqual(Buffer.alloc(24, 128));
    expect(all).toContainEqual(Buffer.concat(Array(24).fill(Buffer.from([200, 30, 10]))));
  });

  it('says that a file is no image', async () => {
    for (const file of [Buffer.from('hello'), await blank(), Buffer.alloc(0)]) {
      const reply = await post('images-to-pdf', [await picture().png().toBuffer(), file], {});
      expect(reply.status).toBe(400);
      expect(await reply.json()).toMatchObject({
        error: 'bad_request',
        message: expect.stringContaining('Image 2'),
      });
    }
  });
});

describe('pages from other files', () => {
  async function form(value: string, option = 'one'): Promise<Buffer> {
    const doc = await PDFDocument.create();
    const [first, second] = [doc.addPage([300, 300]), doc.addPage([300, 300])];
    const text = doc.getForm().createTextField('person.name');
    text.setText(value);
    text.addToPage(first, { x: 10, y: 10, width: 100, height: 20 });
    const choice = doc.getForm().createRadioGroup('choice');
    choice.addOptionToPage('one', first, { x: 10, y: 50, width: 10, height: 10 });
    choice.addOptionToPage('two', second, { x: 10, y: 50, width: 10, height: 10 });
    choice.select(option);
    return save(doc);
  }

  it('keep their form fields', async () => {
    const merged = await mergePdfs([await form('Ada', 'one'), await form('Grace', 'two')]);
    const fields = await extractFormData(merged);
    expect(fields.map(({ name, value }) => [name, value])).toEqual([
      ['person.name', 'Ada'],
      ['choice', 'one'],
      ['person+1.name', 'Grace'],
      ['choice+1', 'two'],
    ]);
    const { pdf, filled } = await fillForm(merged, { fields: { 'person+1.name': 'Joan' } });
    expect(filled).toEqual(['person+1.name']);
    expect((await extractFormData(pdf))[2]!.value).toBe('Joan');
  });

  it('keep only the fields that are on them', async () => {
    const [first, second] = await splitPdf(await form('Ada'), { mode: 'each' });
    expect((await extractFormData(first!)).map((field) => field.name)).toEqual([
      'person.name',
      'choice',
    ]);
    expect((await extractFormData(second!)).map((field) => field.name)).toEqual(['choice']);
    // The button on the second page is still the second choice.
    const [choice] = await extractFormData(second!);
    expect(choice).toMatchObject({ value: null, options: ['two'] });
    const { pdf } = await fillForm(second!, { fields: { choice: 'two' } });
    expect((await extractFormData(pdf))[0]!.value).toBe('two');
    expect(await look(pdf, 'choice')).toMatch(/ c\nQ\nf\n/);
    const refilled = await post('forms-fill', [second!], { fields: { choice: 'one' } });
    expect(refilled.status).toBe(400);
  });

  it('keep links to named places', async () => {
    const doc = await PDFDocument.create();
    const pages = [doc.addPage(), doc.addPage(), doc.addPage()];
    const { context } = doc;
    const target = (page: number) => context.obj([pages[page]!.ref, name('Fit')]);
    doc.catalog.set(
      name('Names'),
      context.obj({
        Dests: {
          Kids: [
            context.register(
              context.obj({
                Names: [PDFString.of('b'), target(1), PDFString.of('c'), { D: target(2) }],
              }),
            ),
          ],
        },
      }),
    );
    const link = (entries: Record<string, PDFObject>) =>
      pages[0]!.node.addAnnot(
        context.register(
          context.obj({ Type: 'Annot', Subtype: 'Link', Rect: [0, 0, 9, 9], ...entries }),
        ),
      );
    link({ Dest: PDFString.of('b') });
    link({ A: context.obj({ S: 'GoTo', D: PDFString.of('c') }) });
    const out = await PDFDocument.load(await extractPages(await save(doc), { pages: '1,3' }));
    const targets = out
      .getPage(0)
      .node.Annots()!
      .asArray()
      .map((annotation) => {
        const dict = out.context.lookup(annotation, PDFDict);
        const action = dict.lookupMaybe(name('A'), PDFDict);
        return (action?.lookup(name('D')) ?? dict.lookup(name('Dest'))) as PDFArray;
      })
      .map((target) => target.get(0));
    // The page is not in the file.
    expect(out.context.lookup(targets[0] as PDFRef)).toBeUndefined();
    expect(targets[1]).toBe(out.getPage(1).ref);
  });

  it('keep hidden layers hidden', async () => {
    const doc = await PDFDocument.create();
    const { context } = doc;
    const layers = ['shown', 'hidden'].map((label) =>
      context.register(context.obj({ Type: 'OCG', Name: PDFString.of(label) })),
    );
    doc
      .addPage()
      .node.set(name('Resources'), context.obj({ Properties: { L0: layers[0]!, L1: layers[1]! } }));
    doc.catalog.set(
      name('OCProperties'),
      context.obj({ OCGs: layers, D: { BaseState: 'OFF', ON: [layers[0]!] } }),
    );
    const file = await save(doc);
    const out = await PDFDocument.load(await mergePdfs([file, file]));
    const properties = out.catalog.lookup(name('OCProperties'), PDFDict);
    const off = properties.lookup(name('D'), PDFDict).lookup(name('OFF'), PDFArray);
    expect(properties.lookup(name('OCGs'), PDFArray).size()).toBe(4);
    expect(
      off.asArray().map((ref) => out.context.lookup(ref, PDFDict).lookup(name('Name'))?.toString()),
    ).toEqual(['(hidden)', '(hidden)']);
  });
});

it('removes what the structure of a document says about removed pages', async () => {
  const doc = await PDFDocument.create();
  const { context } = doc;
  const root = context.nextRef();
  const parts = [0, 1].map((index) => {
    const page = doc.addPage();
    return context.register(
      context.obj({
        Type: 'StructElem',
        S: 'Figure',
        P: root,
        Pg: page.ref,
        K: [0],
        Alt: PDFString.of(`picture ${index}`),
      }),
    );
  });
  context.assign(root, context.obj({ Type: 'StructTreeRoot', K: parts }));
  doc.catalog.set(name('StructTreeRoot'), root);
  const out = await PDFDocument.load(await removePages(await save(doc), { pages: '2' }));
  const all = out.context.enumerateIndirectObjects().map(([, object]) => object.toString());
  expect(all.join()).toContain('picture 0');
  expect(all.join()).not.toContain('picture 1');
});

describe('forms', () => {
  type Setup = (doc: PDFDocument) => void;
  async function make(setup: Setup): Promise<Buffer> {
    const doc = await PDFDocument.create();
    doc.addPage([400, 400]);
    setup(doc);
    return Buffer.from(await doc.save({ updateFieldAppearances: false }));
  }

  const box = { x: 20, y: 20, width: 200, height: 20, borderWidth: 0 };

  it('puts each character into its box', async () => {
    const file = await make((doc) => {
      const field = doc.getForm().createTextField('code');
      field.addToPage(doc.getPage(0), box);
      field.setMaxLength(8);
      field.enableCombing();
    });
    const { pdf } = await fillForm(file, { fields: { code: '1234' } });
    const drawing = await look(pdf, 'code');
    const middles = places(drawing).map(
      (x) => x + (0.556 * Number(/ (\S+) Tf/.exec(drawing)![1])) / 2,
    );
    expect(middles.map((x) => Math.round(x * 10) / 10)).toEqual([12.5, 37.5, 62.5, 87.5]);
    const long = await post('forms-fill', [file], { fields: { code: '123456789' } });
    expect(long.status).toBe(400);
  });

  it('has the colour, size and alignment that the form gives its fields', async () => {
    const file = await make((doc) => {
      const form = doc.getForm();
      form.createTextField('group.amount').addToPage(doc.getPage(0), box);
      form.acroForm.dict.set(name('DA'), PDFString.of('1 0 0 rg /Helv 9 Tf'));
      form.acroForm.dict.set(name('Q'), PDFNumber.of(2));
      const field = form.getTextField('group.amount').acroField;
      field.dict.delete(name('DA'));
      field.getWidgets()[0]!.dict.delete(name('AP'));
    });
    const drawing = await look(
      (await fillForm(file, { fields: { 'group.amount': '42' } })).pdf,
      'group.amount',
    );
    expect(drawing).toContain('1 0 0 rg\n/Helvetica 9 Tf');
    expect(places(drawing)[0]).toBeCloseTo(200 - 1 - 2 * 0.556 * 9, 3);
  });

  it('centres, wraps and ticks', async () => {
    const file = await make((doc) => {
      const form = doc.getForm();
      const text = form.createTextField('text');
      text.setAlignment(TextAlignment.Center);
      text.enableMultiline();
      text.addToPage(doc.getPage(0), { ...box, height: 90 });
      text.setFontSize(12);
      form
        .createCheckBox('tick')
        .addToPage(doc.getPage(0), { x: 20, y: 200, width: 12, height: 12 });
      const choice = form.createRadioGroup('choice');
      choice.addOptionToPage('a', doc.getPage(0), { x: 50, y: 200, width: 12, height: 12 });
      choice.addOptionToPage('b', doc.getPage(0), { x: 80, y: 200, width: 12, height: 12 });
      const list = form.createDropdown('list');
      list.setOptions(['x', 'y']);
      list.addToPage(doc.getPage(0), { ...box, y: 300 });
    });
    const fields = {
      text: 'some words that need more than one line here',
      tick: true,
      choice: 'b',
      list: 'y',
    };
    const { pdf } = await fillForm(file, { fields });
    const starts = places(await look(pdf, 'text'));
    expect(starts).toHaveLength(2);
    expect(starts[1]).toBeGreaterThan(starts[0]! + 20);
    expect(await look(pdf, 'tick')).toMatch(/ l\nS\n/);
    expect(await look(pdf, 'choice', 1)).toMatch(/ c\nQ\nf\n/);
    expect(await look(pdf, 'choice', 0)).not.toMatch(/ c\nQ\nf\n/);
    expect((await extractFormData(pdf)).map(({ value }) => value)).toEqual(Object.values(fields));
    const flat = await flattenForm(pdf);
    expect(await extractFormData(flat)).toEqual([]);
    expect((await extractText(flat)).text).toMatch(/some words[^]*y/);
    const wrong = await post('forms-fill', [file], { fields: { choice: 'c' } });
    expect(wrong.status).toBe(400);
  });

  it.each(['日本語 テキスト', 'नमस्ते दुनिया', 'مرحبا', 'Привет'])('shows %s', async (text) => {
    const file = await make((doc) =>
      doc.getForm().createTextField('text').addToPage(doc.getPage(0), box),
    );
    for (const flatten of [false, true]) {
      const { pdf } = await fillForm(file, { fields: { text }, flatten });
      expect(await marked(pdf)).toEqual([text]);
      if (flatten && !runsToTheLeft(text)) expect((await extractText(pdf)).text).toBe(text);
      if (!flatten) expect((await extractFormData(pdf))[0]!.value).toBe(text);
    }
  });

  it('flattens a box that has no look for being off, and leaves hidden fields out', async () => {
    const file = await make((doc) => {
      const form = doc.getForm();
      const tick = form.createCheckBox('tick');
      tick.addToPage(doc.getPage(0), { x: 20, y: 200, width: 12, height: 12 });
      const widget = tick.acroField.getWidgets()[0]!.dict;
      widget.lookup(name('AP'), PDFDict).lookup(name('N'), PDFDict).delete(name('Off'));
      const secret = form.createTextField('secret');
      secret.setText('SECRET');
      secret.addToPage(doc.getPage(0), { ...box, hidden: true });
    });
    const flat = await flattenForm(file);
    const all =
      (await streams(flat)).join() +
      (await PDFDocument.load(flat)).context
        .enumerateIndirectObjects()
        .map(([, object]) => object.toString())
        .join();
    expect(all).not.toContain('SECRET');
    expect(all).not.toContain(Buffer.from('SECRET').toString('hex').toUpperCase());
    expect(all).not.toContain('005300450043005200450054');
  });
});

describe('locked files', () => {
  const PADDING = Buffer.from(
    '28BF4E5E4E758A4164004E56FFFA01082E2E00B6D0683E802F0CA9FE6453697A',
    'hex',
  );
  const md5 = (...parts: Buffer[]) =>
    createHash('md5').update(Buffer.concat(parts)).digest().subarray(0, 5);

  function rc4(key: Buffer, data: Buffer): Buffer {
    const state = Array.from({ length: 256 }, (_, i) => i);
    for (let i = 0, j = 0; i < 256; i++) {
      j = (j + state[i]! + key[i % key.length]!) & 255;
      [state[i], state[j]] = [state[j]!, state[i]!];
    }
    let [i, j] = [0, 0];
    return data.map((byte) => {
      i = (i + 1) & 255;
      j = (j + state[i]!) & 255;
      [state[i], state[j]] = [state[j]!, state[i]!];
      return byte ^ state[(state[i]! + state[j]!) & 255]!;
    }) as Buffer;
  }

  /** A file with an owner's password, in the oldest and simplest encryption. */
  function locked(userPassword = ''): Buffer {
    const pad = (password: string) =>
      Buffer.concat([Buffer.from(password), PADDING]).subarray(0, 32);
    const owner = rc4(md5(pad('owner')), pad(userPassword));
    const permissions = Buffer.from([0xc0, 0xff, 0xff, 0xff]);
    const id = Buffer.alloc(16, 7);
    const key = md5(pad(userPassword), owner, permissions, id);
    const salt = Buffer.from([4, 0, 0, 0, 0]);
    const objectKey = createHash('md5')
      .update(Buffer.concat([key, salt]))
      .digest()
      .subarray(0, 10);
    const content = rc4(objectKey, Buffer.from('BT /F 24 Tf 50 100 Td (Locked) Tj ET'));
    const objects = [
      '<</Type/Catalog/Pages 2 0 R>>',
      '<</Type/Pages/Kids[3 0 R]/Count 1>>',
      '<</Type/Page/Parent 2 0 R/MediaBox[0 0 300 200]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>',
      Buffer.concat([
        Buffer.from(`<</Length ${content.length}>>\nstream\n`),
        content,
        Buffer.from('\nendstream'),
      ]),
      '<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>',
      `<</Filter/Standard/V 1/R 2/P -64/O<${owner.toString('hex')}>/U<${rc4(key, PADDING).toString('hex')}>>>`,
    ];
    const parts = [Buffer.from('%PDF-1.4\n')];
    const offsets = objects.map((object, index) => {
      const at = parts.reduce((sum, part) => sum + part.length, 0);
      parts.push(
        Buffer.from(`${index + 1} 0 obj\n`),
        Buffer.from(object),
        Buffer.from('\nendobj\n'),
      );
      return at;
    });
    const start = parts.reduce((sum, part) => sum + part.length, 0);
    const table = offsets.map((at) => `${String(at).padStart(10, '0')} 00000 n \n`).join('');
    parts.push(
      Buffer.from(
        `xref\n0 7\n0000000000 65535 f \n${table}trailer\n<</Size 7/Root 1 0 R/Encrypt 6 0 R/ID[<${id.toString('hex')}><${id.toString('hex')}>]>>\nstartxref\n${start}\n%%EOF`,
      ),
    );
    return Buffer.concat(parts);
  }

  it('can be read but not changed when only the owner has a password', async () => {
    expect((await extractText(locked())).text).toBe('Locked');
    await expect(rotatePdf(locked(), { angle: 90 })).rejects.toMatchObject({ code: 'INVALID_PDF' });
    await expect(mergePdfs([await blank(), locked()])).rejects.toMatchObject({
      code: 'INVALID_PDF',
    });
  });

  it('cannot be read when a password is needed to open them', async () => {
    await expect(extractText(locked('user'))).rejects.toMatchObject({ code: 'INVALID_PDF' });
    await expect(flattenForm(locked('user'))).rejects.toMatchObject({ code: 'INVALID_PDF' });
  });
});

it('reads only the text on the visible page', async () => {
  const doc = await PDFDocument.create();
  const page = doc.addPage([300, 300]);
  page.drawText('Visible', { x: 50, y: 150, size: 12 });
  page.drawText('Printer note', { x: 50, y: 280, size: 8 });
  page.setCropBox(20, 20, 260, 240);
  expect((await extractText(await save(doc))).text.trim()).toBe('Visible');
});

it('leaves the producer of a file alone', async () => {
  const doc = await PDFDocument.create({ updateMetadata: false });
  doc.addPage().setRotation(degrees(90));
  doc.setProducer('Somebody');
  const load = async (pdf: Buffer) => PDFDocument.load(pdf, { updateMetadata: false });
  const out = await load(await addPageNumbers(await save(doc)));
  expect(out.getProducer()).toBe('Somebody');
  expect(out.getModificationDate()!.getTime()).toBeGreaterThan(Date.now() - 60_000);
  expect((await load(await mergePdfs([await save(doc)]))).getProducer()).toBe('pdf-everything');
});
