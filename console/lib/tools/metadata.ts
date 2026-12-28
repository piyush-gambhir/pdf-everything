import { Tag } from 'lucide-react';
import { MetadataOptionsSchema, type MetadataOptions } from '@pdf-everything/types';
import { MetadataOptionsForm } from './forms/metadata-form';
import { singlePdfInput, type ToolDefinition } from './types';

export const metadataTool: ToolDefinition<MetadataOptions> = {
  id: 'metadata',
  category: 'edit',
  title: 'Edit Metadata',
  description: 'Set title, author, subject, keywords, creator, and producer fields.',
  Icon: Tag,
  ...singlePdfInput,
  endpoint: '/api/v1/edit/metadata',
  schema: MetadataOptionsSchema,
  defaultOptions: {},
  OptionsForm: MetadataOptionsForm,
  responseType: 'binary',
};
