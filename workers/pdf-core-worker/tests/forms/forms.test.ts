import { describe, expect, it, vi } from 'vitest';
import {
  PDFDocument,
  PDFForm,
  PDFName,
  PDFNumber,
  StandardFonts,
  type PDFTextField,
} from 'pdf-lib';
import { fillForm } from '../../core/forms/fill.js';
import { flattenForm } from '../../core/forms/flatten.js';
import { extractFormData } from '../../core/forms/extract-data.js';

async function makeFormPdf(): Promise<Buffer> {
  const doc = await PDFDocument.create();
  const page = doc.addPage([400, 300]);
  const font = await doc.embedFont(StandardFonts.Helvetica);
  const form = doc.getForm();

  const name = form.createTextField('user.name');
  name.addToPage(page, { x: 50, y: 200, width: 200, height: 20, font });

  const subscribe = form.createCheckBox('user.subscribe');
  subscribe.addToPage(page, { x: 50, y: 150, width: 16, height: 16 });

  const country = form.createDropdown('user.country');
  country.setOptions(['US', 'UK', 'IN']);
  country.addToPage(page, { x: 50, y: 100, width: 200, height: 20, font });

  return Buffer.from(await doc.save());
}

async function makeTextFieldsPdf(
  names: string[],
  tweak: (fields: PDFTextField[]) => void = () => {},
): Promise<Buffer> {
  const doc = await PDFDocument.create();
  const page = doc.addPage([400, 800]);
  const fields = names.map((name, i) => {
    const field = doc.getForm().createTextField(name);
    field.addToPage(page, { x: 50, y: 760 - i * 30, width: 200, height: 20 });
    return field;
  });
  tweak(fields);
  return Buffer.from(await doc.save());
}

describe('forms', () => {
  it('fillForm fills text + checkbox + dropdown', async () => {
    const src = await makeFormPdf();
    const { pdf, filled, missing } = await fillForm(src, {
      fields: { 'user.name': 'Alice', 'user.subscribe': true, 'user.country': 'IN' },
    });
    expect(filled).toEqual(['user.name', 'user.subscribe', 'user.country']);
    expect(missing).toEqual([]);

    const data = await extractFormData(pdf);
    const byName = Object.fromEntries(data.map((d) => [d.name, d]));
    expect(byName['user.name']!.value).toBe('Alice');
    expect(byName['user.subscribe']!.value).toBe(true);
    expect(byName['user.country']!.value).toBe('IN');
  });

  it('extractFormData lists fields and types', async () => {
    const src = await makeFormPdf();
    const fields = await extractFormData(src);
    expect(fields).toHaveLength(3);
    expect(fields.find((f) => f.name === 'user.name')?.type).toBe('text');
    expect(fields.find((f) => f.name === 'user.subscribe')?.type).toBe('checkbox');
    expect(fields.find((f) => f.name === 'user.country')?.type).toBe('dropdown');
  });

  it('flattenForm removes interactivity', async () => {
    const src = await makeFormPdf();
    const out = await flattenForm(src);
    const doc = await PDFDocument.load(out);
    expect(doc.getForm().getFields()).toHaveLength(0);
  });

  it('fillForm reports missing fields', async () => {
    const src = await makeFormPdf();
    const { missing } = await fillForm(src, {
      fields: { 'user.name': 'Bob', nonexistent: 'x' },
    });
    expect(missing).toEqual(['nonexistent']);
  });

  it('fillForm fills only the first of two fields with the same name', async () => {
    const src = await makeTextFieldsPdf(['a', 'b'], ([, second]) =>
      second!.acroField.setPartialName('a'),
    );
    const { pdf, filled } = await fillForm(src, { fields: { a: 'x' } });
    expect(filled).toEqual(['a']);
    expect((await extractFormData(pdf)).map((f) => [f.name, f.value])).toEqual([
      ['a', 'x'],
      ['a', null],
    ]);
  });

  it('fillForm still fills the fields before one with an unreadable name', async () => {
    const src = await makeTextFieldsPdf(['before', 'broken', 'after'], ([, broken]) =>
      broken!.acroField.dict.set(PDFName.of('T'), PDFNumber.of(1)),
    );
    const { pdf, filled, missing } = await fillForm(src, {
      fields: { after: 'x', before: 'y' },
    });
    expect(filled).toEqual(['before']);
    expect(missing).toEqual(['after']);
    const doc = await PDFDocument.load(pdf);
    expect(doc.getForm().getTextField('before').getText()).toBe('y');
  });

  it('fillForm treats object property names as ordinary field names', async () => {
    const src = await makeTextFieldsPdf(['__proto__', 'constructor']);
    const { filled, missing } = await fillForm(src, {
      fields: JSON.parse('{"toString":"x","constructor":"y","__proto__":"z"}'),
    });
    expect(filled).toEqual(['constructor', '__proto__']);
    expect(missing).toEqual(['toString']);
  });

  it('fillForm does not rescan the form for every field', async () => {
    const getFields = vi.spyOn(PDFForm.prototype, 'getFields');
    const scans = async (count: number) => {
      const names = Array.from({ length: count }, (_, i) => `f${i}`);
      const src = await makeTextFieldsPdf(names);
      getFields.mockClear();
      await fillForm(src, { fields: Object.fromEntries(names.map((n) => [n, 'x'])) });
      return getFields.mock.calls.length;
    };
    try {
      expect(await scans(20)).toBe(await scans(1));
    } finally {
      getFields.mockRestore();
    }
  });
});
