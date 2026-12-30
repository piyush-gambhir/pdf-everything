/** The download tests of the NestJS gateway, against the image. */
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { rmSync, truncateSync } from 'node:fs';
import { get, request, type IncomingMessage } from 'node:http';
import { join } from 'node:path';
import { buffer } from 'node:stream/consumers';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { eventually, start, type Service } from '../image.js';

interface FileMeta {
  id: string;
  sha256: string;
  size: number;
}

const MB = 1024 * 1024;

describe('file download', () => {
  let service: Service;
  let file: FileMeta;
  const bytes = randomBytes(1000);

  const files = () => `${service.api}/api/v1/files`;
  const url = (id = file.id) => `${files()}/${id}/content`;
  const diskPath = (meta: FileMeta) => join(service.storage, meta.sha256.slice(0, 2), meta.sha256);
  const store = async (content: Buffer, originalName = 'my report.pdf'): Promise<FileMeta> => {
    const body = new FormData();
    body.append('file', new Blob([content], { type: 'application/pdf' }), originalName);
    const response = await fetch(files(), { method: 'POST', body });
    expect(response.status).toBe(201);
    return response.json();
  };
  const errors = () =>
    service
      .logs()
      .split('\n')
      .filter((line) => line.startsWith('pdf-everything: '));

  /** A response whose body is not read until the test asks for it. */
  async function begin(id: string, headers: Record<string, string> = {}): Promise<IncomingMessage> {
    const req = get(url(id), { agent: false, headers });
    const [res] = (await once(req, 'response')) as [IncomingMessage];
    return res;
  }

  const openStoredFiles = async () =>
    (await service.openFiles()).filter((line) => /\/app\/storage\/[0-9a-f]{2}\//.test(line)).length;

  beforeAll(async () => {
    service = await start();
    file = await store(bytes);
  });
  afterAll(() => service?.stop());

  it('sends the whole file, without making it more cacheable', async () => {
    const response = await fetch(url());
    expect(response.status).toBe(200);
    expect(Buffer.from(await response.arrayBuffer())).toEqual(bytes);
    const {
      date,
      connection,
      'keep-alive': keepAlive,
      vary,
      ...headers
    } = Object.fromEntries(response.headers);
    // The gateway sent it too; its own test left the part out that adds it.
    expect(vary).toBe('Origin');
    expect(headers).toEqual({
      'accept-ranges': 'bytes',
      // What a stored file may do in a browser and in a cache is less than before.
      'cache-control': 'private, no-store',
      'x-content-type-options': 'nosniff',
      'content-disposition': 'attachment; filename="my%20report.pdf"',
      'content-length': '1000',
      'content-type': 'application/pdf',
      etag: `"${file.sha256}"`,
      'x-powered-by': 'Express',
    });
  });

  it('sends an empty file', async () => {
    const empty = await store(Buffer.alloc(0));
    const response = await fetch(url(empty.id));
    expect(response.status).toBe(200);
    expect(response.headers.get('content-length')).toBe('0');
    expect((await response.arrayBuffer()).byteLength).toBe(0);
  });

  it('answers HEAD with the headers only', async () => {
    const response = await fetch(url(), { method: 'HEAD', headers: { range: 'bytes=0-9' } });
    expect(response.status).toBe(200);
    expect(response.headers.get('content-length')).toBe('1000');
    expect(response.headers.get('etag')).toBe(`"${file.sha256}"`);
    expect((await response.arrayBuffer()).byteLength).toBe(0);
  });

  it('answers 304 when the client already has the file', async () => {
    for (const etag of [`"${file.sha256}"`, `W/"${file.sha256}"`, `"other", "${file.sha256}"`]) {
      // Not fetch: it adds Cache-Control: no-cache, which asks for the whole file.
      const response = await begin(file.id, { 'if-none-match': etag });
      expect(response.statusCode).toBe(304);
      expect(response.headers.etag).toBe(`"${file.sha256}"`);
      expect(response.headers['content-length']).toBeUndefined();
      expect(await buffer(response)).toHaveLength(0);
    }
    const changed = await begin(file.id, { 'if-none-match': '"other"' });
    expect(changed.statusCode).toBe(200);
    expect(await buffer(changed)).toHaveLength(1000);
  });

  it.each([
    ['bytes=0-99', 0, 99],
    ['bytes=900-', 900, 999],
    ['bytes=-100', 900, 999],
    ['bytes=990-5000', 990, 999],
    ['bytes=-5000', 0, 999],
  ])('resumes with %s', async (range, first, last) => {
    const response = await fetch(url(), { headers: { range } });
    expect(response.status).toBe(206);
    expect(response.headers.get('content-range')).toBe(`bytes ${first}-${last}/1000`);
    expect(response.headers.get('content-length')).toBe(String(last - first + 1));
    expect(Buffer.from(await response.arrayBuffer())).toEqual(bytes.subarray(first, last + 1));
  });

  it.each(['bytes=0-1,5-6', 'bytes=abc', 'bytes=-', 'bytes=9-5', 'items=0-5', 'bytes 0-5'])(
    'ignores the unsupported range "%s"',
    async (range) => {
      const response = await fetch(url(), { headers: { range } });
      expect(response.status).toBe(200);
      expect(Buffer.from(await response.arrayBuffer())).toEqual(bytes);
    },
  );

  it.each(['bytes=1000-', 'bytes=-0'])('refuses %s, outside the file', async (range) => {
    const response = await fetch(url(), { headers: { range } });
    expect(response.status).toBe(416);
    expect(response.headers.get('content-range')).toBe('bytes */1000');
    expect(response.headers.get('content-type')).toMatch(/application\/problem\+json/);
    expect(response.headers.get('content-disposition')).toBeNull();
  });

  it('resumes only the same content', async () => {
    const resume = (ifRange: string) =>
      fetch(url(), { headers: { range: 'bytes=500-', 'if-range': ifRange } });
    const statuses = [];
    for (const validator of [
      `"${file.sha256}"`,
      '"other"',
      `W/"${file.sha256}"`,
      new Date().toUTCString(),
    ]) {
      const response = await resume(validator);
      statuses.push([response.status, (await response.arrayBuffer()).byteLength]);
    }
    expect(statuses).toEqual([
      [206, 500],
      [200, 1000],
      [200, 1000],
      [200, 1000],
    ]);
  });

  it('answers 404 when the row or the stored bytes are missing', async () => {
    const unknown = await fetch(url('unknown'));
    expect(unknown.status).toBe(404);
    expect((await unknown.json()).detail).toBe('File unknown not found or expired');

    const lost = await store(Buffer.from('lost'));
    rmSync(diskPath(lost));
    for (const method of ['GET', 'HEAD']) {
      const response = await fetch(url(lost.id), { method });
      expect(response.status).toBe(404);
      expect(response.headers.get('content-type')).toMatch(/application\/problem\+json/);
      expect(response.headers.get('content-disposition')).toBeNull();
      expect(response.headers.get('etag')).not.toBe(`"${lost.sha256}"`);
    }
  });

  it('answers 500, not a short body, when the stored bytes are damaged', async () => {
    const before = errors().length;
    const damaged = await store(Buffer.from('damaged'));
    truncateSync(diskPath(damaged), 3);
    const response = await fetch(url(damaged.id));
    expect(response.status).toBe(500);
    // The path of the file is only for the log.
    expect(await response.text()).not.toContain(damaged.sha256);
    expect(errors()).toHaveLength(before + 1);
  });

  it('finishes a download that has started when the file is deleted', async () => {
    const content = randomBytes(32 * MB);
    const large = await store(content);
    const response = await begin(large.id);
    expect((await fetch(`${files()}/${large.id}`, { method: 'DELETE' })).status).toBe(204);
    expect((await fetch(url(large.id))).status).toBe(404);
    expect((await buffer(response)).equals(content)).toBe(true);
  });

  it('drops the connection and logs once when reading fails after the headers', async () => {
    const before = errors().length;
    const large = await store(randomBytes(32 * MB));
    const response = await begin(large.id);
    expect(response.statusCode).toBe(200);
    truncateSync(diskPath(large), 100);
    await expect(buffer(response)).rejects.toThrow('aborted');
    await eventually(() => errors().length === before + 1);
    expect((await fetch(url())).status).toBe(200);
  });

  it('closes the file, without logging, when clients disconnect', async () => {
    const before = errors().length;
    const large = await store(randomBytes(32 * MB));
    const downloads = await Promise.all(Array.from({ length: 10 }, () => begin(large.id)));
    expect(await openStoredFiles()).toBe(10);
    for (const response of downloads) response.destroy();

    // Gone before the response starts.
    for (let i = 0; i < 10; i++) {
      const req = request(url(large.id), { agent: false });
      req.on('error', () => {}).end();
      await once(req, 'finish');
      setTimeout(() => req.destroy(), i % 4);
    }
    await fetch(url(), { method: 'HEAD' });

    await eventually(async () => (await openStoredFiles()) === 0, 'The files are closed');
    expect(errors()).toHaveLength(before);
    expect((await fetch(url())).status).toBe(200);
  });
});
