import { promisify } from 'node:util';
import { deflate as zlibDeflate } from 'node:zlib';
import {
  PDFDocument,
  PDFName,
  concatTransformationMatrix,
  drawObject,
  popGraphicsState,
  pushGraphicsState,
} from 'pdf-lib';
import type { ImagesToPdfOptions, PageSize } from '@pdf-everything/types';
import { EmptyInputError } from '../shared/errors.js';
import { savePdf } from '../shared/load.js';

export type { ImagesToPdfOptions };

const deflate = promisify(zlibDeflate);

type SharpFn = typeof import('sharp').default;
let sharpModule: Promise<SharpFn> | undefined;
function loadSharp(): Promise<SharpFn> {
  sharpModule ??= import('sharp').then((m) => m.default);
  return sharpModule;
}

const SIZES: Record<Exclude<PageSize, 'auto'>, [number, number]> = {
  a4: [595, 842],
  a3: [842, 1191],
  a5: [420, 595],
  letter: [612, 792],
  legal: [612, 1008],
};

type PreparedImage =
  | { kind: 'jpeg'; bytes: Uint8Array }
  | {
      kind: 'raw';
      width: number;
      height: number;
      colorSpace: 'DeviceRGB' | 'DeviceGray';
      deflatedRgb: Buffer;
      deflatedAlpha?: Buffer;
    };

async function prepareImage(input: Buffer | Uint8Array): Promise<PreparedImage> {
  const sharp = await loadSharp();
  const buf = Buffer.isBuffer(input)
    ? input
    : Buffer.from(input.buffer, input.byteOffset, input.byteLength);
  const meta = await sharp(buf).metadata();
  if (meta.format === 'jpeg') {
    return { kind: 'jpeg', bytes: new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength) };
  }
  if (meta.format !== 'png') {
    const jpg = await sharp(buf).jpeg({ quality: 90 }).toBuffer();
    return { kind: 'jpeg', bytes: new Uint8Array(jpg.buffer, jpg.byteOffset, jpg.byteLength) };
  }

  // Embed PNG via libvips decode + native zlib FlateDecode (avoids pdf-lib's
  // pure-JS UPNG/pako inflate+deflate while remaining 100% lossless).
  const { data, info } = await sharp(buf)
    .raw({ depth: 'uchar' })
    .toBuffer({ resolveWithObject: true });
  const pixels = info.width * info.height;

  if (info.channels === 1) {
    return {
      kind: 'raw',
      width: info.width,
      height: info.height,
      colorSpace: 'DeviceGray',
      deflatedRgb: await deflate(data, { level: 6 }),
    };
  }
  if (info.channels === 3) {
    return {
      kind: 'raw',
      width: info.width,
      height: info.height,
      colorSpace: 'DeviceRGB',
      deflatedRgb: await deflate(data, { level: 6 }),
    };
  }

  const rgb = Buffer.allocUnsafe(pixels * 3);
  const alpha = Buffer.allocUnsafe(pixels);
  let hasTransparency = false;
  if (info.channels === 4) {
    for (let i = 0, r = 0; i < pixels; i++, r += 3) {
      const s = i * 4;
      rgb[r] = data[s]!;
      rgb[r + 1] = data[s + 1]!;
      rgb[r + 2] = data[s + 2]!;
      const a = data[s + 3]!;
      alpha[i] = a;
      if (a !== 255) hasTransparency = true;
    }
  } else {
    // 2-channel greyscale + alpha
    for (let i = 0, r = 0; i < pixels; i++, r += 3) {
      const s = i * 2;
      const g = data[s]!;
      rgb[r] = g;
      rgb[r + 1] = g;
      rgb[r + 2] = g;
      const a = data[s + 1]!;
      alpha[i] = a;
      if (a !== 255) hasTransparency = true;
    }
  }

  const [deflatedRgb, deflatedAlpha] = await Promise.all([
    deflate(rgb, { level: 6 }),
    hasTransparency ? deflate(alpha, { level: 6 }) : Promise.resolve(undefined),
  ]);
  return {
    kind: 'raw',
    width: info.width,
    height: info.height,
    colorSpace: 'DeviceRGB',
    deflatedRgb,
    deflatedAlpha,
  };
}

export async function imagesToPdf(
  inputs: Array<Buffer | Uint8Array>,
  opts: ImagesToPdfOptions,
): Promise<Buffer> {
  if (inputs.length === 0) throw new EmptyInputError('At least one image is required');

  const [doc, prepared] = await Promise.all([
    PDFDocument.create(),
    Promise.all(inputs.map(prepareImage)),
  ]);

  let imageIndex = 0;
  for (const item of prepared) {
    if (item.kind === 'jpeg') {
      const embedded = await doc.embedJpg(item.bytes);
      const [pageW, pageH] = computePageDims(opts, embedded.width, embedded.height);
      const page = doc.addPage([pageW, pageH]);
      const availW = pageW - opts.margin * 2;
      const availH = pageH - opts.margin * 2;
      const { drawW, drawH } = computeDrawSize(
        opts.fit,
        embedded.width,
        embedded.height,
        availW,
        availH,
      );
      page.drawImage(embedded, {
        x: opts.margin + (availW - drawW) / 2,
        y: opts.margin + (availH - drawH) / 2,
        width: drawW,
        height: drawH,
      });
      continue;
    }

    const sMaskRef = item.deflatedAlpha
      ? doc.context.register(
          doc.context.stream(item.deflatedAlpha, {
            Type: 'XObject',
            Subtype: 'Image',
            Width: item.width,
            Height: item.height,
            BitsPerComponent: 8,
            ColorSpace: 'DeviceGray',
            Decode: [0, 1],
            Filter: 'FlateDecode',
          }),
        )
      : undefined;
    const xObjectRef = doc.context.register(
      doc.context.stream(item.deflatedRgb, {
        Type: 'XObject',
        Subtype: 'Image',
        Width: item.width,
        Height: item.height,
        BitsPerComponent: 8,
        ColorSpace: item.colorSpace,
        Filter: 'FlateDecode',
        ...(sMaskRef ? { SMask: sMaskRef } : {}),
      }),
    );

    const [pageW, pageH] = computePageDims(opts, item.width, item.height);
    const page = doc.addPage([pageW, pageH]);
    const availW = pageW - opts.margin * 2;
    const availH = pageH - opts.margin * 2;
    const { drawW, drawH } = computeDrawSize(opts.fit, item.width, item.height, availW, availH);
    const x = opts.margin + (availW - drawW) / 2;
    const y = opts.margin + (availH - drawH) / 2;
    const xObjName = PDFName.of(`Image-${++imageIndex}`);
    page.node.setXObject(xObjName, xObjectRef);
    page.pushOperators(
      pushGraphicsState(),
      concatTransformationMatrix(drawW, 0, 0, drawH, x, y),
      drawObject(xObjName),
      popGraphicsState(),
    );
  }

  return savePdf(doc);
}

function computePageDims(opts: ImagesToPdfOptions, imgW: number, imgH: number): [number, number] {
  if (opts.pageSize === 'auto') {
    return [imgW + opts.margin * 2, imgH + opts.margin * 2];
  }
  let [w, h] = SIZES[opts.pageSize];
  const wantLandscape =
    opts.orientation === 'landscape' || (opts.orientation === 'auto' && imgW > imgH);
  if (wantLandscape && w < h) [w, h] = [h, w];
  if (!wantLandscape && opts.orientation !== 'auto' && w > h) [w, h] = [h, w];
  return [w, h];
}

function computeDrawSize(
  fit: 'contain' | 'cover' | 'stretch',
  imgW: number,
  imgH: number,
  availW: number,
  availH: number,
): { drawW: number; drawH: number } {
  if (fit === 'stretch') return { drawW: availW, drawH: availH };
  const scaleW = availW / imgW;
  const scaleH = availH / imgH;
  const scale = fit === 'contain' ? Math.min(scaleW, scaleH) : Math.max(scaleW, scaleH);
  return { drawW: imgW * scale, drawH: imgH * scale };
}
