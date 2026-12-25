import 'reflect-metadata';
import type { NestExpressApplication } from '@nestjs/platform-express';
import { randomBytes } from 'node:crypto';
import { once } from 'node:events';
import { mkdtempSync, readdirSync, readlinkSync, rmSync, truncateSync } from 'node:fs';
import { get, request, type IncomingMessage } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join, relative } from 'node:path';
import { Readable } from 'node:stream';
import { buffer } from 'node:stream/consumers';
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import type { FileMeta } from '@pdf-everything/types';
import type { StorageService } from '../src/files/storage/storage.service.js';

// A relative path with a dot directory, like the default ./storage under a hidden folder.
const root = mkdtempSync(join(tmpdir(), '.pdf-everything-downloads-'));
process.env.STORAGE_DIR = relative(process.cwd(), root);

const { NestFactory } = await import('@nestjs/core');
const { AppModule } = await import('../src/app.module.js');
const { AllExceptionsFilter } = await import('../src/common/filters/all-exceptions.filter.js');
const { STORAGE } = await import('../src/files/storage/storage.service.js');

const MB = 1024 * 1024;

describe('file download', () => {
  let app: NestExpressApplication;
  let storage: StorageService;
  let origin: string;
  let file: FileMeta;
  const bytes = randomBytes(1000);
  const errors: unknown[][] = [];

  const url = (id = file.id) => `${origin}/v1/files/${id}/content`;
  const diskPath = (meta: FileMeta) => join(root, meta.sha256.slice(0, 2), meta.sha256);
  const store = (content: Buffer, originalName = 'my report.pdf') =>
    storage.put({ buffer: content, originalName, mime: 'application/pdf' });

  /** A response whose body is not read until the test asks for it. */
  async function start(id: string, headers: Record<string, string> = {}): Promise<IncomingMessage> {
    const req = get(url(id), { agent: false, headers });
    const [res] = (await once(req, 'response')) as [IncomingMessage];
    return res;
  }

  function openStoredFiles(): number {
    return readdirSync('/proc/self/fd').filter((fd) => {
      try {
        const target = readlinkSync(`/proc/self/fd/${fd}`);
        return target.startsWith(root) && !target.includes('.metadata.sqlite');
      } catch {
        return false;
      }
    }).length;
  }

  beforeAll(async () => {
    app = await NestFactory.create<NestExpressApplication>(AppModule, {
      logger: { log() {}, warn() {}, error: (...args: unknown[]) => errors.push(args) },
    });
    app.useGlobalFilters(new AllExceptionsFilter());
    await app.listen(0, '127.0.0.1');
    origin = `http://127.0.0.1:${(app.getHttpServer().address() as AddressInfo).port}`;
    storage = app.get<StorageService>(STORAGE);
    file = await store(bytes);
  });

  beforeEach(() => {
    errors.length = 0;
  });

  afterAll(async () => {
    await app.close();
    rmSync(root, { recursive: true, force: true });
  });

  it('sends the whole file, without making it more cacheable', async () => {
    const response = await fetch(url());
    expect(response.status).toBe(200);
    expect(Buffer.from(await response.arrayBuffer())).toEqual(bytes);
    const {
      date,
      connection,
      'keep-alive': keepAlive,
      ...headers
    } = Object.fromEntries(response.headers);
    expect(headers).toEqual({
      'accept-ranges': 'bytes',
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
      const response = await start(file.id, { 'if-none-match': etag });
      expect(response.statusCode).toBe(304);
      expect(response.headers.etag).toBe(`"${file.sha256}"`);
      expect(response.headers['content-length']).toBeUndefined();
      expect(await buffer(response)).toHaveLength(0);
    }
    const changed = await start(file.id, { 'if-none-match': '"other"' });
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
    const damaged = await store(Buffer.from('damaged'));
    truncateSync(diskPath(damaged), 3);
    expect((await fetch(url(damaged.id))).status).toBe(500);
    expect(errors).toHaveLength(1);
  });

  it('finishes a download that has started when the file is deleted', async () => {
    const content = randomBytes(32 * MB);
    const large = await store(content);
    const response = await start(large.id);
    expect(await storage.delete(large.id)).toBe(true);
    expect((await fetch(url(large.id))).status).toBe(404);
    expect((await buffer(response)).equals(content)).toBe(true);
  });

  it('drops the connection and logs once when reading fails after the headers', async () => {
    vi.spyOn(storage, 'read').mockResolvedValueOnce(
      Readable.from(
        (async function* () {
          yield bytes.subarray(0, 10);
          throw new Error('disk failure');
        })(),
      ),
    );
    const response = await start(file.id);
    expect(response.statusCode).toBe(200);
    await expect(buffer(response)).rejects.toThrow('aborted');
    await vi.waitFor(() => expect(errors).toHaveLength(1));
    expect((await fetch(url())).status).toBe(200);
  });

  it.runIf(process.platform === 'linux')(
    'closes the file, without logging, when clients disconnect',
    async () => {
      const large = await store(randomBytes(32 * MB));
      const downloads = await Promise.all(Array.from({ length: 10 }, () => start(large.id)));
      expect(openStoredFiles()).toBe(10);
      for (const response of downloads) response.destroy();

      // Gone before the response starts.
      for (let i = 0; i < 10; i++) {
        const req = request(url(large.id), { agent: false });
        req.on('error', () => {}).end();
        await once(req, 'finish');
        setTimeout(() => req.destroy(), i % 4);
      }
      await fetch(url(), { method: 'HEAD' });

      await vi.waitFor(() => expect(openStoredFiles()).toBe(0), 5000);
      expect(errors).toEqual([]);
      expect((await fetch(url())).status).toBe(200);
    },
  );
});
