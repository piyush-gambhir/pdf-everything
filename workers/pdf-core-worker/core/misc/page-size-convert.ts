import { type PageSizeConvertOptions } from '@pdf-everything/types';
import { selectedPages, SIZES } from '../shared/pages.js';
import { loadPdf, savePdf } from '../shared/load.js';

export type { PageSizeConvertOptions };

export async function convertPageSize(
  input: Buffer | Uint8Array,
  opts: PageSizeConvertOptions,
): Promise<Buffer> {
  const doc = await loadPdf(input);
  const targets = selectedPages(doc, opts.pages);

  let [targetW, targetH] = SIZES[opts.targetSize];
  if (opts.orientation === 'landscape') [targetW, targetH] = [targetH, targetW];

  for (const p of targets) {
    const page = doc.getPage(p - 1);
    const { width, height } = page.getSize();

    if (opts.fitMode === 'scale') {
      const scale = Math.min(targetW / width, targetH / height);
      page.scaleContent(scale, scale);
      page.scaleAnnotations(scale, scale);
    }
    page.setSize(targetW, targetH);
  }
  return savePdf(doc);
}
