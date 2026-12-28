import { Scissors } from 'lucide-react';
import { SplitOptionsSchema, type SplitOptions } from '@pdf-everything/types';
import { SplitOptionsForm } from './forms/split-form';
import { singlePdfInput, type ToolDefinition } from './types';

export const splitTool: ToolDefinition<SplitOptions> = {
  id: 'split',
  category: 'organize',
  title: 'Split PDF',
  description: 'Split a PDF into multiple files by page ranges or one-per-page.',
  Icon: Scissors,
  ...singlePdfInput,
  endpoint: '/api/v1/organize/split',
  schema: SplitOptionsSchema,
  defaultOptions: { mode: 'ranges', ranges: ['1'] },
  OptionsForm: SplitOptionsForm,
  responseType: 'multi-files',
};
