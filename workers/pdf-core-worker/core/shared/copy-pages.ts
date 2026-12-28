import {
  PDFArray,
  PDFDict,
  PDFName,
  PDFObjectCopier,
  PDFPage,
  PDFPageLeaf,
  PDFPageTree,
  PDFRef,
  type PDFDocument,
  type PDFObject,
} from 'pdf-lib';

const ANNOTS = PDFName.of('Annots');
const PARENT = PDFName.of('Parent');

/** The page's annotations, plus the form fields its widgets belong to. */
export function annotationsAndFields(page: PDFPage): Map<PDFRef, PDFObject> {
  const { context } = page.doc;
  const found = new Map<PDFRef, PDFObject>();
  const annots = page.node.lookup(ANNOTS);
  if (!(annots instanceof PDFArray)) return found;

  for (const annot of annots.asArray()) {
    let next: PDFObject | undefined = annot;
    while (next && !(next instanceof PDFRef && found.has(next))) {
      const object: PDFObject | undefined = context.lookup(next);
      if (!(object instanceof PDFDict)) break;
      if (object instanceof PDFPageLeaf || object instanceof PDFPageTree) break;
      if (next instanceof PDFRef) found.set(next, object);
      next = object.get(PARENT);
    }
  }
  return found;
}

/**
 * Like `PDFDocument.copyPages`, which follows every reference it meets: one link
 * or shared form field is enough to pull all the other pages into the output.
 * Here, whatever belongs only to pages that were not asked for is removed from
 * `src` while copying, so references to it are left dangling, which PDF defines
 * as null. Links between copied pages point at the copies.
 *
 * Takes `src` apart: use it only through the returned function afterwards.
 */
export function createPageCopier(
  src: PDFDocument,
): (out: PDFDocument, indices: number[]) => PDFPage[] {
  const pages = src.getPages();
  const belongings = pages.map(annotationsAndFields);
  for (const page of pages) src.context.delete(page.ref);
  for (const objects of belongings) {
    for (const ref of objects.keys()) src.context.delete(ref);
  }

  return (out, indices) => {
    const copier = PDFObjectCopier.for(src.context, out.context);
    const needed = new Map(indices.flatMap((index) => [...belongings[index]!]));
    for (const [ref, object] of needed) src.context.assign(ref, object);

    const copied = indices.map((index) => {
      const page = pages[index]!;
      const node = copier.copy(page.node);
      // The ref that links met so far already use for this page, or a new one.
      const ref = copier.copy(page.ref);
      out.context.assign(ref, node);
      return PDFPage.of(node, ref, out);
    });

    for (const ref of needed.keys()) src.context.delete(ref);
    return copied;
  };
}
