import { type ResizePagesOptions } from '@pdf-everything/types';
import { selectedPages } from '../shared/pages.js';
import { loadPdf, savePdf } from '../shared/load.js';

export type { ResizePagesOptions };

export async function resizePages(
  input: Buffer | Uint8Array,
  opts: ResizePagesOptions,
): Promise<Buffer> {
  const doc = await loadPdf(input);
  const targets = selectedPages(doc, opts.pages);

  for (const p of targets) {
    const page = doc.getPage(p - 1);
    page.scale(opts.scale, opts.scale);
  }
  return savePdf(doc);
}
