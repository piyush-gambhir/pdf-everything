import { FormInput } from 'lucide-react';
import { FormsFillOptionsSchema, type FormsFillOptions } from '@pdf-everything/types';
import { FormsFillOptionsForm } from './forms/forms-fill-form';
import { singlePdfInput, type ToolDefinition } from './types';

export const formsFillTool: ToolDefinition<FormsFillOptions> = {
  id: 'forms-fill',
  category: 'forms',
  title: 'Fill Form',
  description: 'Set field values in a fillable PDF form. Optionally flatten the result.',
  Icon: FormInput,
  ...singlePdfInput,
  endpoint: '/api/v1/forms/fill',
  schema: FormsFillOptionsSchema,
  defaultOptions: { fields: {}, flatten: false },
  OptionsForm: FormsFillOptionsForm,
  responseType: 'binary',
};
