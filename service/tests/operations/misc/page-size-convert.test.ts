import { describe, expect, it } from 'vitest';
import { PDFDocument, PDFDict, PDFName, PDFArray } from 'pdf-lib';
import { convertPageSize } from '../../core/misc/page-size-convert.js';
import { makePdf } from '../fixtures.js';

describe('convertPageSize', () => {
  it('converts pages to letter portrait', async () => {
    const src = await makePdf(2);
    const out = await convertPageSize(src, {
      targetSize: 'letter',
      orientation: 'portrait',
      fitMode: 'scale',
    });
    const doc = await PDFDocument.load(out);
    const { width, height } = doc.getPage(0).getSize();
    expect(width).toBe(612);
    expect(height).toBe(792);
  });

  it('scales a link rectangle along with its content', async () => {
    const source = await PDFDocument.create();
    const page = source.addPage([306, 396]);
    page.node.addAnnot(
      source.context.register(
        source.context.obj({ Type: 'Annot', Subtype: 'Link', Rect: [1, 2, 3, 4] }),
      ),
    );
    const out = await convertPageSize(await source.save(), {
      targetSize: 'letter',
      orientation: 'portrait',
      fitMode: 'scale',
    });
    const doc = await PDFDocument.load(out);
    const link = doc.getPage(0).node.Annots()!.lookup(0, PDFDict);
    expect(link.lookup(PDFName.of('Rect'), PDFArray).asRectangle()).toEqual({
      x: 2,
      y: 4,
      width: 4,
      height: 4,
    });
  });

  it('converts pages to a3 landscape', async () => {
    const src = await makePdf(1);
    const out = await convertPageSize(src, {
      targetSize: 'a3',
      orientation: 'landscape',
      fitMode: 'box-only',
    });
    const { width, height } = (await PDFDocument.load(out)).getPage(0).getSize();
    expect(width).toBe(1191);
    expect(height).toBe(842);
  });
});
