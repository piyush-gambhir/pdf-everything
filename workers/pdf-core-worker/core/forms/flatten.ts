import { loadPdf, savePdf } from '../shared/load.js';
import { updateFieldAppearances } from './appearances.js';

export async function flattenForm(input: Buffer | Uint8Array): Promise<Buffer> {
  const doc = await loadPdf(input);
  const form = doc.getForm();
  updateFieldAppearances(form);
  form.flatten({ updateFieldAppearances: false });
  return savePdf(doc);
}
