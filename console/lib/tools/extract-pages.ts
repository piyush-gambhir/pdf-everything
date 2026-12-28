import { FileOutput } from 'lucide-react';
import { ExtractPagesOptionsSchema, type ExtractPagesOptions } from '@pdf-everything/types';
import { ExtractPagesOptionsForm } from './forms/extract-pages-form';
import { singlePdfInput, type ToolDefinition } from './types';

export const extractPagesTool: ToolDefinition<ExtractPagesOptions> = {
  id: 'extract-pages',
  category: 'organize',
  title: 'Extract Pages',
  description: 'Pull specific pages out of a PDF into a new file.',
  Icon: FileOutput,
  ...singlePdfInput,
  endpoint: '/api/v1/organize/extract-pages',
  schema: ExtractPagesOptionsSchema,
  defaultOptions: { pages: '1' },
  OptionsForm: ExtractPagesOptionsForm,
  responseType: 'binary',
};
