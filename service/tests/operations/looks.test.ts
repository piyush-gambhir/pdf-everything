/**
 * The looks of text fields, as pdf-core-worker's tests compare them with pdf-lib. Those tests also
 * count looks that no field has any more, which pdf-tools takes out of the file.
 */
import {
  decodePDFRawStream,
  degrees,
  PDFDict,
  PDFDocument,
  PDFName,
  PDFRawStream,
  TextAlignment,
  type FieldAppearanceOptions,
  type PDFTextField,
} from 'pdf-lib';
import { describe, expect, it } from 'vitest';
import { fillForm, flattenForm } from './client.js';

const name = (key: string) => PDFName.of(key);
const long = 'AVATAR To Wave Typo, the quick brown fox; café “quoted” – it’s 11 P.M. '.repeat(6);

async function notes(
  setup: (field: PDFTextField) => void = () => {},
  options: FieldAppearanceOptions = {},
): Promise<Buffer> {
  const doc = await PDFDocument.create();
  const field = doc.getForm().createTextField('notes');
  field.enableMultiline();
  field.addToPage(doc.addPage([600, 800]), { x: 20, y: 20, width: 300, height: 400, ...options });
  field.setFontSize(0);
  setup(field);
  return Buffer.from(await doc.save({ updateFieldAppearances: false }));
}

async function withPdfLib(file: Buffer, text: string, flatten: boolean): Promise<Uint8Array> {
  const doc = await PDFDocument.load(file);
  doc.getForm().getTextField('notes').setText(text);
  if (flatten) doc.getForm().flatten();
  return doc.save();
}

/** The look that the field wears, or that its page shows in its place. */
async function look(pdf: Uint8Array): Promise<string> {
  const doc = await PDFDocument.load(pdf);
  const [field] = doc.getForm().getFields();
  const drawn = field
    ? field.acroField.getWidgets()[0]!.dict.lookup(name('AP'), PDFDict).lookup(name('N'))
    : doc.getPage(0).node.Resources()!.lookup(name('XObject'), PDFDict);
  const stream = drawn instanceof PDFDict ? drawn.lookup(drawn.keys()[0]!) : drawn;
  return Buffer.from(decodePDFRawStream(stream as PDFRawStream).decode()).toString('latin1');
}

describe('text fields look as with pdf-lib', () => {
  const layouts: [string, string, ((field: PDFTextField) => void)?, FieldAppearanceOptions?][] = [
    ['a fixed font size', long, (f) => f.setFontSize(11)],
    ['an automatic font size', long],
    ['centred text', long, (f) => f.setAlignment(TextAlignment.Center)],
    ['right-aligned text', long, (f) => f.setAlignment(TextAlignment.Right)],
    ['a rotated field with a border', long, undefined, { rotate: degrees(90), borderWidth: 4 }],
    ['line breaks, tabs and spaces', `  a\n\n${long}\r\nb\tc   d  \n`],
    ['empty text', ''],
  ];
  it.each(layouts)('with %s', async (_, text, setup, options) => {
    const file = await notes(setup, options);
    for (const flatten of [false, true]) {
      const { pdf } = await fillForm(file, { fields: { notes: text }, flatten });
      expect(await look(pdf)).toBe(await look(await withPdfLib(file, text, flatten)));
    }
  });

  // With pdf-lib a word that is wider than the field is cut off.
  it('and are refused when a word cannot be shown as a whole', async () => {
    const file = await notes((field) => field.setFontSize(11));
    const text = `${long} ${'W'.repeat(80)} ${long}`;
    await expect(fillForm(file, { fields: { notes: text } })).rejects.toThrow('too long');
  });

  it('when they arrive filled in but without a look', async () => {
    const file = await notes((field) => {
      field.setText(long);
      field.acroField.getWidgets()[0]!.dict.delete(name('AP'));
    });
    const expected = await look(await withPdfLib(file, long, false));
    expect(await look((await fillForm(file, { fields: {} })).pdf)).toBe(expected);
    expect(await look(await flattenForm(file))).toBe(expected);
  });
});
