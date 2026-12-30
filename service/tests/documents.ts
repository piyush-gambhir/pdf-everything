/** Made-up documents for the tests. */
import { PDFDocument, StandardFonts } from 'pdf-lib';

/** Takes several seconds to render. */
export const slowHtml = `<!doctype html><table>${'<tr><td>row<td>cell<td>cell'.repeat(100_000)}</table>`;

export async function longPdf(pages: number, words = 'lorem ipsum dolor sit amet '.repeat(8)) {
  const doc = await PDFDocument.create();
  const font = await doc.embedFont(StandardFonts.Helvetica);
  for (let page = 1; page <= pages; page++) {
    doc.addPage().drawText(`Page ${page} ${words}`, { font, size: 9, x: 20, y: 400 });
  }
  return Buffer.from(await doc.save());
}
