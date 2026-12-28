import { createPageCopier } from '../shared/copy-pages.js';
import { PDFDocument } from 'pdf-lib';
import { checkpoint } from '../shared/checkpoint.js';
import { EmptyInputError } from '../shared/errors.js';
import { loadPdf, savePdf } from '../shared/load.js';

export async function mergePdfs(
  inputs: Array<Buffer | Uint8Array>,
  signal?: AbortSignal,
): Promise<Buffer> {
  if (inputs.length === 0) throw new EmptyInputError();

  const out = await PDFDocument.create();
  for (const input of inputs) {
    await checkpoint(signal);
    const src = await loadPdf(input);
    await checkpoint(signal);
    const indices = src.getPageIndices();
    const copied = createPageCopier(src)(out, indices);
    for (const page of copied) out.addPage(page);
  }
  await checkpoint(signal);
  return savePdf(out);
}
