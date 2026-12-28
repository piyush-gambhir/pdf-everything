import { FileSearch } from 'lucide-react';
import { z } from 'zod';
import { FormsExtractOptionsForm } from './forms/forms-extract-form';
import { singlePdfInput, type ToolDefinition } from './types';

const NoOptionsSchema = z.object({});

export const formsExtractTool: ToolDefinition<Record<string, never>> = {
  id: 'forms-extract',
  category: 'forms',
  title: 'Extract Form Data',
  description: 'List every form field with its current value as JSON.',
  Icon: FileSearch,
  ...singlePdfInput,
  endpoint: '/api/v1/forms/extract',
  schema: NoOptionsSchema as never,
  defaultOptions: {},
  OptionsForm: FormsExtractOptionsForm,
  responseType: 'json',
};
