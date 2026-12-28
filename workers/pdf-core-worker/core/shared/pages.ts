import { parsePageRange, type PageSize } from '@pdf-everything/types';
import type { PDFDocument } from 'pdf-lib';

export const SIZES: Record<Exclude<PageSize, 'auto'>, [number, number]> = {
  a4: [595, 842],
  a3: [842, 1191],
  a5: [420, 595],
  letter: [612, 792],
  legal: [612, 1008],
};

export function selectedPages(doc: PDFDocument, pages?: string): number[] {
  return pages === undefined
    ? doc.getPageIndices().map((index) => index + 1)
    : parsePageRange(pages, doc.getPageCount());
}
