import { Stamp } from 'lucide-react';
import { WatermarkOptionsSchema, type WatermarkOptions } from '@pdf-everything/types';
import { WatermarkOptionsForm } from './forms/watermark-form';
import { singlePdfInput, type ToolDefinition } from './types';

export const watermarkTool: ToolDefinition<WatermarkOptions> = {
  id: 'watermark',
  category: 'edit',
  title: 'Add Watermark',
  description: 'Stamp diagonal text across every page (DRAFT, CONFIDENTIAL, etc.)',
  Icon: Stamp,
  ...singlePdfInput,
  endpoint: '/api/v1/edit/watermark',
  schema: WatermarkOptionsSchema,
  defaultOptions: {
    text: 'DRAFT',
    position: 'middle-center',
    fontSize: 80,
    opacity: 0.25,
    rotation: -45,
  },
  OptionsForm: WatermarkOptionsForm,
  responseType: 'binary',
};
