import { FileText } from 'lucide-react';
import { ExtractTextOptionsSchema, type ExtractTextOptions } from '@pdf-everything/types';
import { ExtractTextOptionsForm } from './forms/extract-text-form';
import { singlePdfInput, type ToolDefinition } from './types';

export const extractTextTool: ToolDefinition<ExtractTextOptions> = {
  id: 'extract-text',
  category: 'convert-from',
  title: 'Extract Text',
  description: 'Pull all text out of a PDF as a downloadable .txt file.',
  Icon: FileText,
  ...singlePdfInput,
  endpoint: '/api/v1/convert-from/extract-text',
  schema: ExtractTextOptionsSchema,
  defaultOptions: { preserveBlankLines: false },
  OptionsForm: ExtractTextOptionsForm,
  responseType: 'text',
};
