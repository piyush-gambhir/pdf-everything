import { describe, expect, it } from 'vitest';
import sharp from 'sharp';
import { PDFDocument } from 'pdf-lib';
import { imagesToPdf } from '../../core/convert-to/images-to-pdf.js';
import { EmptyInputError } from '../../core/shared/errors.js';

async function makeJpegBuffer(width: number, height: number, color = 0xff_88_44): Promise<Buffer> {
  return sharp({
    create: {
      width,
      height,
      channels: 3,
      background: { r: (color >> 16) & 0xff, g: (color >> 8) & 0xff, b: color & 0xff },
    },
  })
    .jpeg({ quality: 80 })
    .toBuffer();
}

async function makePngBuffer(width: number, height: number): Promise<Buffer> {
  return sharp({
    create: { width, height, channels: 4, background: { r: 0, g: 200, b: 0, alpha: 1 } },
  })
    .png()
    .toBuffer();
}

describe('imagesToPdf', () => {
  it('combines jpeg images into a single PDF', async () => {
    const jpeg = await makeJpegBuffer(400, 600);
    const container = Buffer.alloc(jpeg.length + 4);
    jpeg.copy(container, 4);
    const a = container.subarray(4);
    const b = await makeJpegBuffer(800, 400);
    const out = await imagesToPdf([a, b], {
      pageSize: 'a4',
      orientation: 'auto',
      margin: 20,
      fit: 'contain',
    });
    const doc = await PDFDocument.load(out);
    expect(doc.getPageCount()).toBe(2);
  });

  it('handles png input', async () => {
    const png = await makePngBuffer(300, 300);
    const out = await imagesToPdf([png], {
      pageSize: 'auto',
      orientation: 'auto',
      margin: 0,
      fit: 'contain',
    });
    expect((await PDFDocument.load(out)).getPageCount()).toBe(1);
  });

  it('preserves PNG transparency with an SMask soft mask', async () => {
    const png = await sharp({
      create: {
        width: 80,
        height: 60,
        channels: 4,
        background: { r: 255, g: 0, b: 0, alpha: 0.5 },
      },
    })
      .png()
      .toBuffer();
    const out = await imagesToPdf([png], {
      pageSize: 'auto',
      orientation: 'auto',
      margin: 0,
      fit: 'contain',
    });
    expect((await PDFDocument.load(out)).getPageCount()).toBe(1);
    expect(out.toString('latin1')).toContain('/SMask');
  });

  it('handles grayscale png input', async () => {
    const gray = await sharp({
      create: { width: 64, height: 48, channels: 3, background: { r: 128, g: 128, b: 128 } },
    })
      .grayscale()
      .png()
      .toBuffer();
    const out = await imagesToPdf([gray], {
      pageSize: 'auto',
      orientation: 'auto',
      margin: 0,
      fit: 'contain',
    });
    expect((await PDFDocument.load(out)).getPageCount()).toBe(1);
  });

  it('throws on empty input', async () => {
    await expect(
      imagesToPdf([], {
        pageSize: 'a4',
        orientation: 'portrait',
        margin: 20,
        fit: 'contain',
      }),
    ).rejects.toBeInstanceOf(EmptyInputError);
  });
});
