/** The tests of the upload limits of the NestJS gateway, against the image. */
import { PDFDocument } from 'pdf-lib';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { start, type Service } from '../image.js';

function form(fields: Record<string, string | Blob>): FormData {
  const body = new FormData();
  for (const [name, value] of Object.entries(fields)) body.append(name, value);
  return body;
}

describe('gateway upload limits', () => {
  let service: Service;
  let origin: string;

  beforeAll(async () => {
    service = await start({ MAX_UPLOAD_MB: '1' });
    origin = `${service.api}/api`;
  });
  afterAll(() => service?.stop());

  it.each([{}, 'bad-id', ['one', 'two'], [''], [42]].map((fileIds) => ({ fileIds })))(
    'validates $fileIds before a single-PDF lookup',
    async ({ fileIds }) => {
      const response = await fetch(`${origin}/v1/organize/rotate`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ fileIds, options: { angle: 90 } }),
      });
      expect(response.status).toBe(400);
    },
  );

  it('stores an upload within the limit', async () => {
    const response = await fetch(`${origin}/v1/files`, {
      method: 'POST',
      body: form({ file: new Blob([new Uint8Array(512 * 1024)]) }),
    });
    expect(response.status).toBe(201);
    expect((await response.json()).size).toBe(512 * 1024);
  });

  it('refuses a larger upload by its declared length, as a problem', async () => {
    const response = await fetch(`${origin}/v1/files`, {
      method: 'POST',
      body: form({ file: new Blob([new Uint8Array(1024 * 1024 + 1)]) }),
    });
    expect(response.status).toBe(413);
    expect(response.headers.get('content-type')).toMatch(/application\/problem\+json/);
    expect((await response.json()).detail).toBe('Uploads are limited to 1 MB.');
  });

  it('refuses a multipart upload that does not declare its length', async () => {
    const encoded = new Response(form({ file: new Blob(['x']) }));
    const response = await fetch(`${origin}/v1/files`, {
      method: 'POST',
      headers: { 'content-type': encoded.headers.get('content-type')! },
      body: encoded.body,
      duplex: 'half',
    } as RequestInit);
    expect(response.status).toBe(411);
  });

  it('refuses a file on a render route, and still reads its options field', async () => {
    const renders = () => service.logs().split('"msg":"render"').length - 1;
    const before = renders();
    const withFile = await fetch(`${origin}/v1/render/html`, {
      method: 'POST',
      body: form({ options: '{"html":"<p>x</p>"}', file: new Blob(['x']) }),
    });
    expect(withFile.status).toBe(400);
    expect(renders()).toBe(before);

    const response = await fetch(`${origin}/v1/render/html`, {
      method: 'POST',
      body: form({ options: '{"html":"<p>x</p>"}' }),
    });
    expect(response.status).toBe(200);
    const pdf = await PDFDocument.load(await response.arrayBuffer());
    expect(pdf.getPageCount()).toBe(1);
  });
});
