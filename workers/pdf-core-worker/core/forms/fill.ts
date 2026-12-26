import {
  PDFCheckBox,
  PDFDropdown,
  PDFOptionList,
  PDFRadioGroup,
  PDFTextField,
  type PDFField,
  type PDFForm,
} from 'pdf-lib';
import type { FormsFillOptions, FormFieldValue } from '@pdf-everything/types';
import { loadPdf, savePdf } from '../shared/load.js';
import { updateFieldAppearances } from './appearances.js';

export type { FormsFillOptions, FormFieldValue };

// form.getFieldMaybe() rebuilds and scans every field on each call, so look names up once.
function indexFields(form: PDFForm): Map<string, PDFField> {
  const byName = new Map<string, PDFField>();
  try {
    for (const field of form.getFields()) {
      const name = field.getName();
      if (!byName.has(name)) byName.set(name, field);
    }
  } catch {
    // A malformed field hides itself and the fields after it; earlier ones can still be filled.
  }
  return byName;
}

export async function fillForm(
  input: Buffer | Uint8Array,
  opts: FormsFillOptions,
): Promise<{ pdf: Buffer; filled: string[]; missing: string[] }> {
  const doc = await loadPdf(input);
  const form = doc.getForm();
  const fields = indexFields(form);
  const filled: string[] = [];
  const missing: string[] = [];

  for (const [name, value] of Object.entries(opts.fields)) {
    const field = fields.get(name);
    if (!field) {
      missing.push(name);
      continue;
    }
    if (field instanceof PDFTextField && typeof value === 'string') {
      field.setText(value);
      filled.push(name);
    } else if (field instanceof PDFCheckBox && typeof value === 'boolean') {
      if (value) field.check();
      else field.uncheck();
      filled.push(name);
    } else if (field instanceof PDFRadioGroup && typeof value === 'string') {
      field.select(value);
      filled.push(name);
    } else if (field instanceof PDFDropdown && typeof value === 'string') {
      field.select(value);
      filled.push(name);
    } else if (field instanceof PDFOptionList && Array.isArray(value)) {
      field.select(value);
      filled.push(name);
    } else {
      missing.push(name);
    }
  }

  updateFieldAppearances(form);
  if (opts.flatten) form.flatten({ updateFieldAppearances: false });

  return { pdf: await savePdf(doc), filled, missing };
}
