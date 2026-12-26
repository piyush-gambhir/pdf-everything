import { PDFDict, PDFDocument, PDFName, PDFRef, StandardFonts, degrees } from 'pdf-lib';
import { describe, expect, it } from 'vitest';
import { addPageNumbers } from '../../core/edit/page-numbers.js';
import { watermarkPdf } from '../../core/edit/watermark.js';
import { pageTexts } from '../fixtures.js';

type Layout = 'shared' | 'inherited' | 'shared-fonts' | 'per-page';

const name = (key: string) => PDFName.of(key);

const watermark = (src: Buffer, pages?: string) =>
  watermarkPdf(src, {
    text: 'DRAFT',
    position: 'middle-center',
    fontSize: 40,
    opacity: 0.3,
    rotation: -45,
    pages,
  });

const number = (src: Buffer, pages?: string) =>
  addPageNumbers(src, {
    format: 'n',
    position: 'bottom-center',
    fontSize: 11,
    margin: 28,
    startNumber: 1,
    pages,
  });

/** Pages reading "P1", "P2", ... whose Resources are laid out as real writers do. */
async function makeLayout(
  pageCount: number,
  layout: Layout,
  opts: { rotate?: number; repeatFirstPage?: boolean } = {},
): Promise<Buffer> {
  const doc = await PDFDocument.create();
  const { context } = doc;
  const font = await doc.embedFont(StandardFonts.Helvetica);
  const fonts = context.register(context.obj({ F1: font.ref }));
  const states = context.register(context.obj({ G1: { Type: 'ExtGState', ca: 1 } }));
  const shared = context.register(
    context.obj({ Font: { F1: font.ref }, ExtGState: { G1: { Type: 'ExtGState', ca: 1 } } }),
  );
  const tree = doc.catalog.Pages();

  for (let i = 1; i <= pageCount; i++) {
    const { node } = doc.addPage([595, 842]);
    const content = context.stream(`/G1 gs BT /F1 24 Tf 50 700 Td (P${i}) Tj ET`);
    node.set(name('Contents'), context.register(content));
    if (opts.rotate) node.set(name('Rotate'), context.obj(opts.rotate));

    if (layout === 'shared') node.set(name('Resources'), shared);
    if (layout === 'inherited') node.delete(name('Resources'));
    if (layout === 'shared-fonts') {
      node.set(name('Resources'), context.obj({ Font: fonts, ExtGState: states }));
    }
    if (layout === 'per-page') {
      node.set(
        name('Resources'),
        context.obj({
          Font: { F1: font.ref },
          ExtGState: { G1: { Type: 'ExtGState', ca: 1 } },
        }),
      );
    }
  }
  if (layout === 'inherited') tree.set(name('Resources'), shared);
  if (opts.repeatFirstPage) {
    tree.Kids().push(tree.Kids().get(0));
    tree.set(name('Count'), context.obj(pageCount + 1));
  }
  return Buffer.from(await doc.save({ addDefaultPage: false }));
}

/** Resource names each page can see, e.g. `{ fonts: 2, states: 1 }`. */
async function resourceCounts(pdf: Buffer): Promise<{ fonts: number; states: number }[]> {
  const doc = await PDFDocument.load(pdf);
  return doc.getPages().map(({ node }) => ({
    fonts: node.Resources()?.lookupMaybe(name('Font'), PDFDict)?.keys().length ?? 0,
    states: node.Resources()?.lookupMaybe(name('ExtGState'), PDFDict)?.keys().length ?? 0,
  }));
}

describe.each<Layout>(['shared', 'inherited', 'shared-fonts', 'per-page'])(
  'stamping pages with %s resources',
  (layout) => {
    it('adds one font and one graphics state per watermarked page', async () => {
      const out = await watermark(await makeLayout(12, layout));
      expect(await resourceCounts(out)).toEqual(Array(12).fill({ fonts: 2, states: 2 }));
      expect(await pageTexts(out)).toEqual(Array.from({ length: 12 }, (_, i) => `P${i + 1} DRAFT`));
    });

    it('adds one font per numbered page', async () => {
      const out = await number(await makeLayout(12, layout));
      expect(await resourceCounts(out)).toEqual(Array(12).fill({ fonts: 2, states: 1 }));
      expect(await pageTexts(out)).toEqual(
        Array.from({ length: 12 }, (_, i) => `P${i + 1} ${i + 1}`),
      );
    });

    it('leaves pages outside the range as they were', async () => {
      const out = await watermark(await makeLayout(4, layout), '2-3');
      expect(await resourceCounts(out)).toEqual([
        { fonts: 1, states: 1 },
        { fonts: 2, states: 2 },
        { fonts: 2, states: 2 },
        { fonts: 1, states: 1 },
      ]);
      expect(await pageTexts(out)).toEqual(['P1', 'P2 DRAFT', 'P3 DRAFT', 'P4']);
    });

    it('stamps an already stamped document', async () => {
      const out = await number(await watermark(await makeLayout(6, layout)));
      expect(await resourceCounts(out)).toEqual(Array(6).fill({ fonts: 3, states: 2 }));
      expect(await pageTexts(out)).toEqual(
        Array.from({ length: 6 }, (_, i) => `P${i + 1} DRAFT ${i + 1}`),
      );
    });
  },
);

describe('stamping unusual page trees', () => {
  it('keeps both stamps on a page listed twice', async () => {
    const out = await number(await makeLayout(2, 'shared', { repeatFirstPage: true }));
    expect(await pageTexts(out)).toEqual(['P1 1 3', 'P2 2', 'P1 1 3']);
  });

  it('keeps rotation and content of rotated pages', async () => {
    const out = await watermark(await makeLayout(3, 'inherited', { rotate: 90 }));
    const doc = await PDFDocument.load(out);
    expect(doc.getPages().map((page) => page.getRotation())).toEqual(Array(3).fill(degrees(90)));
    expect(await pageTexts(out)).toEqual(['P1 DRAFT', 'P2 DRAFT', 'P3 DRAFT']);
  });

  it('stamps pages without any resources', async () => {
    const src = await PDFDocument.create();
    src.addPage().node.delete(name('Resources'));
    const out = await watermark(Buffer.from(await src.save()));
    expect(await pageTexts(out)).toEqual(['DRAFT']);
  });

  it('does not change the shared dictionary itself', async () => {
    const out = await PDFDocument.load(await watermark(await makeLayout(4, 'shared'), '1-3'));
    const untouched = out.getPage(3).node.get(name('Resources'));
    expect(untouched).toBeInstanceOf(PDFRef);
    expect(out.context.lookup(untouched, PDFDict).lookup(name('Font'), PDFDict).keys()).toEqual([
      name('F1'),
    ]);
  });
});
