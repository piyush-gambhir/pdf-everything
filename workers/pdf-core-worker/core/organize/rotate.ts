import { degrees } from 'pdf-lib';
import { type RotateOptions } from '@pdf-everything/types';
import { selectedPages } from '../shared/pages.js';
import { loadPdf, savePdf } from '../shared/load.js';

export async function rotatePdf(input: Buffer | Uint8Array, opts: RotateOptions): Promise<Buffer> {
  const doc = await loadPdf(input);
  const targets = selectedPages(doc, opts.pages);

  for (const p of targets) {
    const page = doc.getPage(p - 1);
    const current = page.getRotation().angle;
    page.setRotation(degrees((current + opts.angle) % 360));
  }
  return savePdf(doc);
}
