import {
  decodePDFRawStream,
  PDFRawStream,
  PDFArray,
  PDFDict,
  PDFDocument,
  PDFName,
  PDFPageLeaf,
  PDFRef,
  StandardFonts,
  type PDFPage,
} from 'pdf-lib';
import { describe, expect, it } from 'vitest';
import { extractPages } from '../../core/organize/extract-pages.js';
import { mergePdfs } from '../../core/organize/merge.js';
import { reorderPages } from '../../core/organize/reorder.js';
import { removePages } from '../../core/organize/remove-pages.js';
import { splitPdf } from '../../core/organize/split.js';
import { pageTexts } from '../fixtures.js';

const DEST = PDFName.of('Dest');

function link(from: PDFPage, to: PDFPage): void {
  const { context } = from.doc;
  const annot = context.obj({
    Type: 'Annot',
    Subtype: 'Link',
    Rect: [50, 700, 200, 720],
    Dest: [to.ref, 'Fit'],
  });
  from.node.addAnnot(context.register(annot));
}

/** Page 1 links to every page and every page links back to it. */
async function linkedPdf(count: number): Promise<Buffer> {
  const doc = await PDFDocument.create();
  const font = await doc.embedFont(StandardFonts.Helvetica);
  for (let i = 1; i <= count; i++) doc.addPage().drawText(`P${i}`, { font });
  const [first, ...rest] = doc.getPages();
  for (const page of rest) {
    link(first!, page);
    link(page, first!);
  }
  return Buffer.from(await doc.save());
}

function allPageObjects(doc: PDFDocument): number {
  return doc.context.enumerateIndirectObjects().filter(([, o]) => o instanceof PDFPageLeaf).length;
}

/** For each link on each page, the number of the page it opens, or null if it opens nothing. */
async function linkTargets(pdf: Buffer): Promise<Array<Array<number | null>>> {
  const doc = await PDFDocument.load(pdf);
  const refs = doc.getPages().map((page) => page.ref);
  expect(allPageObjects(doc)).toBe(refs.length);
  return doc.getPages().map((page) =>
    (page.node.Annots()?.asArray() ?? []).map((annot) => {
      const target = doc.context.lookup(annot, PDFDict).lookup(DEST, PDFArray).get(0) as PDFRef;
      const index = refs.indexOf(target);
      if (index === -1) expect(doc.context.lookup(target)).toBeUndefined();
      return index === -1 ? null : index + 1;
    }),
  );
}

describe('pages that refer to other pages', () => {
  it('retains destinations only inside the corresponding merged or reordered pages', async () => {
    const input = await linkedPdf(3);
    expect(await linkTargets(await mergePdfs([input, input]))).toEqual([
      [2, 3],
      [1],
      [1],
      [5, 6],
      [4],
      [4],
    ]);
    expect(await linkTargets(await reorderPages(input, { order: [2, 3, 1] }))).toEqual([
      [3],
      [3],
      [1, 2],
    ]);
    const extracted = await extractPages(input, { pages: '3,1,3' });
    expect(await pageTexts(extracted)).toEqual(['P3', 'P1']);
    expect(await linkTargets(extracted)).toEqual([[2], [null, 1]]);
  });

  it('removes unreachable streams and widgets while preserving live forms and metadata', async () => {
    const source = await PDFDocument.load(await linkedPdf(3));
    source.setTitle('Kept');
    const form = source.getForm();
    for (const [i, page] of source.getPages().entries()) {
      const field = form.createTextField('root.name' + i);
      field.setText('value' + i);
      field.addToPage(page);
    }
    source.getPage(1).drawText('REMOVED-MARKER');
    const out = await PDFDocument.load(await removePages(await source.save(), { pages: '2' }));
    expect(out.getTitle()).toBe('Kept');
    expect(allPageObjects(out)).toBe(2);
    expect(
      out
        .getForm()
        .getFields()
        .map((f) => f.getName()),
    ).toEqual(['root.name0', 'root.name2']);
    const streams = out.context
      .enumerateIndirectObjects()
      .flatMap(([, o]) =>
        o instanceof PDFRawStream
          ? [Buffer.from(decodePDFRawStream(o).decode()).toString('latin1')]
          : [],
      )
      .join('');
    expect(streams).toContain('<5031>');
    expect(streams).not.toContain(Buffer.from('REMOVED-MARKER').toString('hex').toUpperCase());
    expect(await linkTargets(await removePages(await linkedPdf(3), { pages: '2' }))).toEqual([
      [null, 2],
      [1],
    ]);
  });

  it('leaves the other pages out when splitting', async () => {
    const parts = await splitPdf(await linkedPdf(4), { mode: 'each' });
    expect(await Promise.all(parts.map(pageTexts))).toEqual([['P1'], ['P2'], ['P3'], ['P4']]);
    expect(await Promise.all(parts.map(linkTargets))).toEqual([
      [[null, null, null]],
      [[null]],
      [[null]],
      [[null]],
    ]);
  });

  it('keeps links between extracted pages working', async () => {
    const out = await extractPages(await linkedPdf(4), { pages: '1,3' });
    expect(await pageTexts(out)).toEqual(['P1', 'P3']);
    expect(await linkTargets(out)).toEqual([[null, 2, null], [1]]);
  });

  it('gives every range its own links when ranges overlap or repeat', async () => {
    const parts = await splitPdf(await linkedPdf(4), {
      mode: 'ranges',
      ranges: ['2-3', '1-2', '1-4', '1-2'],
    });
    expect(await Promise.all(parts.map(linkTargets))).toEqual([
      [[null], [null]],
      [[2, null, null], [1]],
      [[2, 3, 4], [1], [1], [1]],
      [[2, null, null], [1]],
    ]);
  });

  it('keeps form widgets and their fields, but not those of other pages', async () => {
    const doc = await PDFDocument.create();
    const form = doc.getForm();
    for (let i = 1; i <= 3; i++) {
      const field = form.createTextField(`root.page${i}.name`);
      field.setText(`value ${i}`);
      field.addToPage(doc.addPage());
    }
    const shared = form.createTextField('root.shared');
    shared.setText('everywhere');
    for (const page of doc.getPages()) shared.addToPage(page);

    const parts = await splitPdf(Buffer.from(await doc.save()), {
      mode: 'ranges',
      ranges: ['1', '2-3', '2'],
    });

    const describePart = async (pdf: Buffer) => {
      const part = await PDFDocument.load(pdf);
      expect(allPageObjects(part)).toBe(part.getPageCount());
      const dicts = part.context
        .enumerateIndirectObjects()
        .flatMap(([, object]) => (object instanceof PDFDict ? [object] : []));
      const values = dicts.flatMap((dict) => {
        const value = dict.lookup(PDFName.of('V'));
        return value && 'decodeText' in value
          ? [(value as { decodeText(): string }).decodeText()]
          : [];
      });
      const widgets = part.getPages().map((page) => {
        const annots = page.node.Annots()!;
        for (const annot of annots.asArray()) {
          expect(part.context.lookup(annot, PDFDict).get(PDFName.of('P'))).toBe(page.ref);
        }
        return annots.size();
      });
      return { values: values.sort(), widgets };
    };

    expect(await Promise.all(parts.map(describePart))).toEqual([
      { values: ['everywhere', 'value 1'], widgets: [2] },
      { values: ['everywhere', 'value 2', 'value 3'], widgets: [2, 2] },
      { values: ['everywhere', 'value 2'], widgets: [2] },
    ]);
  });
});
