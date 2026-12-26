import { PDFDocument } from 'pdf-lib';
import { parsePageRange, type SplitOptions } from '@pdf-everything/types';
import { createPageCopier } from '../shared/copy-pages.js';
import { loadPdf, savePdf } from '../shared/load.js';
import { checkpoint } from '../shared/checkpoint.js';

export async function splitPdf(
  input: Buffer | Uint8Array,
  opts: SplitOptions,
  signal?: AbortSignal,
): Promise<Buffer[]> {
  const src = await loadPdf(input);
  const total = src.getPageCount();

  const segments: number[][] =
    opts.mode === 'each'
      ? Array.from({ length: total }, (_, i) => [i + 1])
      : opts.ranges.map((r) => parsePageRange(r, total));

  const copyPages = createPageCopier(src);
  const results: Buffer[] = [];
  for (const pages of segments) {
    await checkpoint(signal);
    if (pages.length === 0) continue;
    const out = await PDFDocument.create();
    const copied = copyPages(
      out,
      pages.map((p) => p - 1),
    );
    for (const page of copied) out.addPage(page);
    results.push(await savePdf(out));
  }
  return results;
}
