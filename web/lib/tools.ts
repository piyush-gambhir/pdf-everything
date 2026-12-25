export interface Tool {
  id: string;
  title: string;
  description: string;
  endpoint: string;
}

export interface ToolGroup {
  label: string;
  tools: Tool[];
}

export const TOOL_GROUPS: ToolGroup[] = [
  {
    label: 'Organize',
    tools: [
      { id: 'merge', title: 'Merge', description: 'Combine up to 50 PDFs, in order.', endpoint: 'organize/merge' },
      { id: 'split', title: 'Split', description: 'By page ranges, or one file per page.', endpoint: 'organize/split' },
      { id: 'rotate', title: 'Rotate', description: 'Turn all or some pages by 90, 180 or 270°.', endpoint: 'organize/rotate' },
      { id: 'remove-pages', title: 'Remove pages', description: 'Drop the pages you name.', endpoint: 'organize/remove-pages' },
      { id: 'extract-pages', title: 'Extract pages', description: 'Keep only the pages you name.', endpoint: 'organize/extract-pages' },
      { id: 'reorder', title: 'Reorder', description: 'Put pages in a new sequence.', endpoint: 'organize/reorder' },
      { id: 'crop', title: 'Crop', description: 'Trim margins, measured in points.', endpoint: 'organize/crop' },
    ],
  },
  {
    label: 'Edit',
    tools: [
      { id: 'watermark', title: 'Watermark', description: 'Stamp text at any angle and opacity.', endpoint: 'edit/watermark' },
      { id: 'page-numbers', title: 'Page numbers', description: 'Four formats, nine positions.', endpoint: 'edit/page-numbers' },
      { id: 'metadata', title: 'Metadata', description: 'Set title, author, subject and keywords.', endpoint: 'edit/metadata' },
    ],
  },
  {
    label: 'Convert',
    tools: [
      { id: 'images-to-pdf', title: 'Images to PDF', description: 'One image per page, fitted to size.', endpoint: 'convert-to/images-to-pdf' },
      { id: 'html-to-pdf', title: 'HTML to PDF', description: 'Rendered by headless Chromium.', endpoint: 'render/html' },
      { id: 'markdown-to-pdf', title: 'Markdown to PDF', description: 'GitHub, academic and RCA templates.', endpoint: 'render/markdown' },
      { id: 'extract-text', title: 'Extract text', description: 'Get plain text from the document.', endpoint: 'convert-from/extract-text' },
    ],
  },
  {
    label: 'Forms',
    tools: [
      { id: 'forms-fill', title: 'Fill form', description: 'Set field values from JSON.', endpoint: 'forms/fill' },
      { id: 'forms-extract', title: 'Extract form data', description: 'List fields with types and values.', endpoint: 'forms/extract' },
      { id: 'forms-flatten', title: 'Flatten form', description: 'Make filled values permanent.', endpoint: 'forms/flatten' },
    ],
  },
  {
    label: 'Page size',
    tools: [
      { id: 'resize-pages', title: 'Resize pages', description: 'Scale from 10% to 400%.', endpoint: 'misc/resize-pages' },
      { id: 'page-size-convert', title: 'Convert page size', description: 'A3, A4, A5, Letter or Legal.', endpoint: 'misc/page-size-convert' },
    ],
  },
];
