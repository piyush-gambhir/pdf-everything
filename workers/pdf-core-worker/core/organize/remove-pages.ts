import {
  PDFArray,
  PDFDict,
  PDFName,
  PDFRef,
  PDFStream,
  type PDFDocument,
  type PDFObject,
} from 'pdf-lib';
import { annotationsAndFields } from '../shared/copy-pages.js';
import { parsePageRange } from '@pdf-everything/types';
import { loadPdf, savePdf } from '../shared/load.js';
import { EmptyInputError } from '../shared/errors.js';

export async function removePages(
  input: Buffer | Uint8Array,
  opts: { pages: string },
): Promise<Buffer> {
  const doc = await loadPdf(input);
  const total = doc.getPageCount();
  const toRemove = new Set(parsePageRange(opts.pages, total));

  if (toRemove.size >= total) {
    throw new EmptyInputError('Cannot remove all pages — at least one page must remain');
  }

  // pdf-lib saves all registered objects, including detached pages and their
  // content streams. Sever references to removed pages before tracing the trailer.
  const dropped = new Set<PDFRef>();
  const retained = new Set<PDFRef>();
  const pages = doc.getPages();
  pages.forEach((page, index) => {
    const refs = toRemove.has(index + 1) ? dropped : retained;
    refs.add(page.ref);
    for (const ref of annotationsAndFields(page).keys()) refs.add(ref);
  });
  for (const page of [...toRemove].reverse()) doc.removePage(page - 1);
  for (const ref of retained) dropped.delete(ref);
  for (const ref of dropped) doc.context.delete(ref);
  pruneDetached(doc, dropped);
  return savePdf(doc);
}

function pruneDetached(doc: PDFDocument, dropped: Set<PDFRef>) {
  const { context } = doc;
  const pending: (PDFObject | undefined)[] = Object.values(context.trailerInfo);
  const reached = new Set<PDFObject>();
  while (pending.length) {
    const object = pending.pop();
    if (!object || reached.has(object)) continue;
    reached.add(object);
    if (object instanceof PDFRef) pending.push(context.lookup(object));
    else if (object instanceof PDFStream) pending.push(object.dict);
    else if (object instanceof PDFDict) {
      // Form field arrays cannot contain the dangling references allowed in link destinations.
      for (const [key, value] of object.entries()) {
        if (key === PDFName.of('Fields') || key === PDFName.of('Kids')) {
          const children = context.lookup(value);
          if (children instanceof PDFArray) {
            for (let i = children.size() - 1; i >= 0; i--) {
              const child = children.get(i);
              if (child instanceof PDFRef && dropped.has(child)) children.remove(i);
            }
          }
        }
        pending.push(value);
      }
    } else if (object instanceof PDFArray) {
      for (const item of object.asArray()) pending.push(item);
    }
  }
  for (const [ref] of context.enumerateIndirectObjects()) {
    if (!reached.has(ref)) context.delete(ref);
  }
}
