import { InvalidPdfError } from '../shared/errors.js';
import { checkpoint } from '../shared/checkpoint.js';

export interface ExtractTextOptions {
  preserveBlankLines?: boolean;
}

type PdfjsModule = typeof import('pdfjs-dist/legacy/build/pdf.mjs');
let pdfjsPromise: Promise<PdfjsModule> | undefined;
function loadPdfjs(): Promise<PdfjsModule> {
  pdfjsPromise ??= import('pdfjs-dist/legacy/build/pdf.mjs');
  return pdfjsPromise;
}

export async function extractText(
  input: Buffer | Uint8Array,
  opts: ExtractTextOptions = {},
  signal?: AbortSignal,
): Promise<{ text: string; pageCount: number }> {
  const { getDocument } = await loadPdfjs();
  const data = new Uint8Array(input);

  const task = getDocument({
    data,
    useSystemFonts: true,
    disableFontFace: true,
  });

  let doc;
  try {
    doc = await task.promise;
  } catch (err) {
    await task.destroy();
    throw new InvalidPdfError(err instanceof Error ? err.message : undefined);
  }

  try {
    const pages: string[] = [];
    for (let i = 1; i <= doc.numPages; i++) {
      await checkpoint(signal);
      const page = await doc.getPage(i);
      const content = await page.getTextContent();
      let pageText = '';
      for (const item of content.items) {
        if ('str' in item) {
          pageText += item.str;
          if (item.hasEOL) pageText += '\n';
        }
      }
      pages.push(pageText);
      page.cleanup();
    }

    const raw = pages.join('\n\n');
    const text = opts.preserveBlankLines ? raw : raw.replace(/\n{3,}/g, '\n\n');
    return { text, pageCount: doc.numPages };
  } finally {
    await task.destroy();
  }
}
