import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  decodePDFRawStream,
  degrees,
  PDFDocument,
  PDFFont,
  PDFName,
  PDFRawStream,
  TextAlignment,
  type FieldAppearanceOptions,
  type PDFTextField,
} from 'pdf-lib';
import { fillForm } from '../../core/forms/fill.js';
import { flattenForm } from '../../core/forms/flatten.js';

const PARAGRAPH = 'AVATAR To Wave Typo, the quick brown fox; café “quoted” – it’s 11 P.M. ';

async function makeNotesPdf(
  setup: (field: PDFTextField) => void = () => {},
  options: FieldAppearanceOptions = {},
): Promise<Buffer> {
  const doc = await PDFDocument.create();
  const page = doc.addPage([600, 800]);
  const field = doc.getForm().createTextField('notes');
  field.enableMultiline();
  field.addToPage(page, { x: 20, y: 20, width: 300, height: 400, ...options });
  field.setFontSize(0); // automatic; addToPage() stored the size it picked for empty text
  setup(field);
  return Buffer.from(await doc.save({ updateFieldAppearances: false }));
}

/** What pdf-lib itself produces, without going through our appearance code. */
async function fillWithPdfLib(src: Buffer, text: string, flatten = false): Promise<Uint8Array> {
  const doc = await PDFDocument.load(src);
  doc.getForm().getTextField('notes').setText(text);
  if (flatten) doc.getForm().flatten();
  return doc.save();
}

/** Drawing instructions of every appearance stream in the document. */
async function appearances(pdf: Uint8Array): Promise<string[]> {
  const doc = await PDFDocument.load(pdf);
  return doc.context.enumerateIndirectObjects().flatMap(([, object]) => {
    if (!(object instanceof PDFRawStream)) return [];
    if (object.dict.get(PDFName.of('Subtype')) !== PDFName.of('Form')) return [];
    return [Buffer.from(decodePDFRawStream(object).decode()).toString('latin1')];
  });
}

const lineCount = (appearance: string) => appearance.match(/ Tj/g)?.length ?? 0;

afterEach(() => {
  vi.restoreAllMocks();
});

describe('multiline field appearances', () => {
  const long = PARAGRAPH.repeat(6);
  const layouts: [string, string, ((field: PDFTextField) => void)?, FieldAppearanceOptions?][] = [
    ['a fixed font size', long, (f) => f.setFontSize(11)],
    ['an automatic font size', long],
    ['centred text', long, (f) => f.setAlignment(TextAlignment.Center)],
    ['right-aligned text', long, (f) => f.setAlignment(TextAlignment.Right)],
    ['a rotated field with a border', long, undefined, { rotate: degrees(90), borderWidth: 4 }],
    ['line breaks, tabs and repeated spaces', `  a\n\n${long}\r\nb\tc   d  \n`],
    ['a word wider than the field', `${long} ${'W'.repeat(80)} ${long}`, (f) => f.setFontSize(11)],
    ['empty text', ''],
  ];

  it.each(layouts)('match pdf-lib for %s', async (_, text, setup, options) => {
    const src = await makeNotesPdf(setup, options);
    for (const flatten of [false, true]) {
      const { pdf } = await fillForm(src, { fields: { notes: text }, flatten });
      const drawn = await appearances(pdf);
      expect(drawn).toEqual(await appearances(await fillWithPdfLib(src, text, flatten)));
      if (text) expect(Math.max(...drawn.map(lineCount))).toBeGreaterThan(3);
    }
  });

  it('are drawn for fields that arrive filled in but without an appearance', async () => {
    const src = await makeNotesPdf((field) => {
      field.setText(long);
      field.acroField.getWidgets()[0]!.dict.delete(PDFName.of('AP'));
    });
    const expected = await appearances(await fillWithPdfLib(src, long));
    expect(await appearances((await fillForm(src, { fields: {} })).pdf)).toEqual(expected);
    expect(await appearances(await flattenForm(src))).toEqual(expected);
  });

  it('still report characters the font cannot show', async () => {
    const src = await makeNotesPdf();
    await expect(fillForm(src, { fields: { notes: `${long}日本` } })).rejects.toThrow(
      'WinAnsi cannot encode "日"',
    );
  });

  it('measure an amount of text proportional to its length', async () => {
    const src = await makeNotesPdf((field) => field.setFontSize(11));
    const encode = vi.spyOn(PDFFont.prototype, 'encodeText');
    const measure = vi.spyOn(PDFFont.prototype, 'widthOfTextAtSize');
    const text = PARAGRAPH.repeat(30);
    await fillForm(src, { fields: { notes: text } });
    const processed = [...encode.mock.calls, ...measure.mock.calls].reduce(
      (total, [chunk]) => total + chunk.length,
      0,
    );
    expect(processed).toBeGreaterThan(0);
    expect(processed).toBeLessThan(text.length * 5);
  });
});
