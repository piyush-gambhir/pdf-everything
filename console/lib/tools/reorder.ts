import { ArrowUpDown } from 'lucide-react';
import { ReorderOptionsSchema, type ReorderOptions } from '@pdf-everything/types';
import { ReorderOptionsForm } from './forms/reorder-form';
import { singlePdfInput, type ToolDefinition } from './types';

export const reorderTool: ToolDefinition<ReorderOptions> = {
  id: 'reorder',
  category: 'organize',
  title: 'Reorder Pages',
  description: 'Rearrange the pages of a PDF in any order.',
  Icon: ArrowUpDown,
  ...singlePdfInput,
  endpoint: '/api/v1/organize/reorder',
  schema: ReorderOptionsSchema,
  defaultOptions: { order: [1] },
  OptionsForm: ReorderOptionsForm,
  responseType: 'binary',
};
