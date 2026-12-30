/**
 * The console against the service: every tool with the function that its page calls, the defaults
 * of its form, and what the page does with the answer. The console has no tests of its own.
 */
import { PDFDocument } from 'pdf-lib';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { start, type Service } from '../image.js';

const PIXEL = Buffer.from(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==',
  'base64',
);
/** What a visitor has to fill in, where the defaults of a form are not enough. */
const FILLED: Record<string, object> = {
  split: { mode: 'ranges', ranges: ['1-2', '3'] },
  'remove-pages': { pages: '2' },
  'extract-pages': { pages: '3,1' },
  reorder: { order: [3, 1, 2] },
  watermark: { text: 'DRAFT' },
  metadata: { title: 'Report' },
  'forms-fill': { fields: { name: 'Ada' }, flatten: false },
  'html-to-pdf': { html: '<h1>Hello</h1>' },
  'markdown-to-pdf': { markdown: '# Hello' },
};

const service: Service = await start();
process.env.NEXT_PUBLIC_API_ORIGIN = service.api;
const { TOOLS } = await import('../../../console/lib/tools/registry.js');
const api = await import('../../../console/lib/api.js');

describe('the console', () => {
  let pdf: Buffer;

  beforeAll(async () => {
    const doc = await PDFDocument.create();
    for (let i = 0; i < 3; i++) doc.addPage([400, 600]);
    const field = doc.getForm().createTextField('name');
    field.addToPage(doc.getPage(0), { x: 40, y: 400, width: 200, height: 30 });
    pdf = Buffer.from(await doc.save());
  });
  afterAll(() => service.stop());

  it('has all operations', () => expect(TOOLS).toHaveLength(19));

  it.each(TOOLS.map((tool) => [tool.id, tool] as const))('%s', async (id, tool) => {
    const image = tool.acceptExtensions.includes('.png');
    const file = image
      ? new File([PIXEL], 'pixel.png', { type: 'image/png' })
      : new File([new Uint8Array(pdf)], 'my file.pdf', { type: 'application/pdf' });
    const options = tool.schema.parse({ ...(tool.defaultOptions as object), ...FILLED[id] });
    const request = {
      endpoint: tool.endpoint,
      fileFieldName: tool.fileFieldName,
      files: tool.requiresFiles === false ? [] : Array(Math.max(1, tool.minFiles)).fill(file),
      options,
    };
    switch (tool.responseType) {
      case 'binary': {
        const blob = await api.postBinary(request);
        expect(blob.type).toBe('application/pdf');
        const doc = await PDFDocument.load(await blob.arrayBuffer());
        expect(doc.getPageCount()).toBeGreaterThan(0);
        break;
      }
      case 'multi-files': {
        const { files } = await api.postJson<{ files: Array<{ id: string }> }>(request);
        expect(files).toHaveLength(2);
        const content = await fetch(api.fileContentUrl(files[0]!.id));
        const doc = await PDFDocument.load(await content.arrayBuffer());
        expect(doc.getPageCount()).toBe(2);
        break;
      }
      case 'text':
        expect(typeof (await api.postText(request))).toBe('string');
        break;
      case 'json': {
        const { fields } = await api.postJson<{ fields: Array<{ name: string }> }>(request);
        expect(fields.map((field) => field.name)).toEqual(['name']);
        break;
      }
    }
  });

  it('shows the reason of a refusal', async () => {
    const rotate = TOOLS.find((tool) => tool.id === 'rotate')!;
    const request = {
      endpoint: rotate.endpoint,
      fileFieldName: rotate.fileFieldName,
      files: [new File(['no pdf'], 'a.pdf')],
      options: { angle: 90 },
    };
    await expect(api.postBinary(request)).rejects.toMatchObject({
      name: 'ApiError',
      problem: { status: 422, title: 'INVALID_PDF' },
    });
  });
});
