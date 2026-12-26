import { PDFDict, PDFName, type PDFPage } from 'pdf-lib';

/**
 * Give a page its own Resources before drawing on it. pdf-lib adds a new font
 * and graphics state key per draw call, in place, so pages that share one
 * Resources dictionary would each carry the keys of every other stamped page.
 */
export function isolateResources(page: PDFPage): void {
  const resources = page.node.Resources()?.clone();
  if (!resources) return;

  for (const name of ['Font', 'ExtGState'].map((key) => PDFName.of(key))) {
    const entries = resources.lookupMaybe(name, PDFDict);
    if (entries) resources.set(name, entries.clone());
  }
  page.node.set(PDFName.of('Resources'), resources);
}
