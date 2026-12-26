import 'reflect-metadata';
import { Logger } from '@nestjs/common';
import type { NestExpressApplication } from '@nestjs/platform-express';
import { mkdtempSync, readdirSync, rmSync } from 'node:fs';
import { Agent, createServer, request, type ServerResponse } from 'node:http';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

const PDF = Buffer.from('%PDF-1.4');

/** Stands in for both workers: it holds every call until the test answers it. */
const calls: Array<{ path: string; res: ServerResponse; dropped: boolean }> = [];
const worker = createServer((req, res) => {
  req.resume().on('end', () => {
    const call = { path: req.url ?? '', res, dropped: false };
    res.on('close', () => (call.dropped = !res.writableFinished));
    calls.push(call);
  });
});
await new Promise<void>((resolve) => worker.listen(0, '127.0.0.1', resolve));

const workerOrigin = `http://127.0.0.1:${(worker.address() as AddressInfo).port}`;
const storage = mkdtempSync(join(tmpdir(), 'pdf-everything-disconnect-'));
process.env.STORAGE_DIR = storage;
process.env.PDF_CORE_WORKER_URL = workerOrigin;
process.env.PDF_RENDER_WORKER_URL = workerOrigin;
process.env.PDF_RENDER_WORKER_TIMEOUT_MS = '1000';

const { NestFactory } = await import('@nestjs/core');
const { AppModule } = await import('../src/app.module.js');
const { AllExceptionsFilter } = await import('../src/common/filters/all-exceptions.filter.js');

function answer(res: ServerResponse): void {
  const body = { kind: 'pdf', data: PDF.toString('base64') };
  if (res.req.url?.startsWith('/v1/render')) res.end(PDF);
  else res.setHeader('content-type', 'application/json').end(JSON.stringify(body));
}

function upload(): FormData {
  const body = new FormData();
  body.append('files', new Blob([PDF], { type: 'application/pdf' }), 'a.pdf');
  return body;
}

describe('a client that disconnects', () => {
  let app: NestExpressApplication;
  let origin: string;
  const unhandled: unknown[] = [];
  const onUnhandled = (reason: unknown) => unhandled.push(reason);

  beforeAll(async () => {
    process.on('unhandledRejection', onUnhandled);
    app = await NestFactory.create<NestExpressApplication>(AppModule, {
      logger: false,
      bodyParser: false,
    });
    app.useBodyParser('json', { limit: '8mb' });
    app.setGlobalPrefix('api');
    app.useGlobalFilters(new AllExceptionsFilter());
    await app.listen(0, '127.0.0.1');
    origin = `http://127.0.0.1:${(app.getHttpServer().address() as AddressInfo).port}/api`;
  });

  afterAll(async () => {
    await app.close();
    await new Promise((resolve) => worker.close(resolve));
    rmSync(storage, { recursive: true, force: true });
    process.off('unhandledRejection', onUnhandled);
  });

  beforeEach(() => void (calls.length = 0));

  const render = (query = '', init: RequestInit = {}) =>
    fetch(`${origin}/v1/render/html${query}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ html: '<p>x</p>' }),
      ...init,
    });

  it.each([
    ['a JSON render', '/v1/render/html', (signal: AbortSignal) => render('', { signal })],
    [
      'a stored render',
      '/v1/render/html',
      (signal: AbortSignal) => render('?output=ref', { signal }),
    ],
    [
      'an uploaded merge',
      '/v1/execute/merge',
      (signal: AbortSignal) =>
        fetch(`${origin}/v1/organize/merge`, { method: 'POST', body: upload(), signal }),
    ],
  ])('stops the worker call of %s, without logging a failure', async (_name, path, send) => {
    const logged = vi.spyOn(Logger.prototype, 'error');
    const stored = readdirSync(storage, { recursive: true }).length;
    const client = new AbortController();
    const reply = send(client.signal);
    await vi.waitFor(() => expect(calls).toHaveLength(1));
    expect(calls[0]).toMatchObject({ path, dropped: false });

    client.abort();
    await expect(reply).rejects.toMatchObject({ name: 'AbortError' });
    await vi.waitFor(() => expect(calls[0]?.dropped).toBe(true));

    const next = render();
    await vi.waitFor(() => expect(calls).toHaveLength(2));
    answer(calls[1]!.res);
    expect((await next).status).toBe(200);
    expect(logged).not.toHaveBeenCalled();
    expect(readdirSync(storage, { recursive: true })).toHaveLength(stored);
    expect(unhandled).toEqual([]);
  });

  it('leaves the other requests alone, also on a reused connection', async () => {
    const agent = new Agent({ keepAlive: true, maxSockets: 1 });
    const post = () =>
      new Promise<{ status?: number; reused: boolean }>((resolve, reject) => {
        const req = request(`${origin}/v1/render/html`, {
          agent,
          method: 'POST',
          headers: { 'content-type': 'application/json' },
        });
        req.on('error', reject);
        req.on('response', (res) =>
          res
            .resume()
            .on('end', () => resolve({ status: res.statusCode, reused: req.reusedSocket })),
        );
        req.end(JSON.stringify({ html: '<p>x</p>' }));
      });
    try {
      for (const reused of [false, true, true]) {
        const client = new AbortController();
        const neighbour = render('', { signal: client.signal }).catch(() => 'left');
        await vi.waitFor(() => expect(calls).toHaveLength(1));
        const kept = post();
        await vi.waitFor(() => expect(calls).toHaveLength(2));
        client.abort();
        expect(await neighbour).toBe('left');
        await vi.waitFor(() => expect(calls[0]?.dropped).toBe(true));
        expect(calls[1]?.dropped).toBe(false);
        answer(calls[1]!.res);
        expect(await kept).toEqual({ status: 200, reused });
        calls.length = 0;
      }
    } finally {
      agent.destroy();
    }
  });

  it('still answers 504, and logs it, when the client waits but the worker does not answer', async () => {
    const logged = vi.spyOn(Logger.prototype, 'error');
    const response = await render();
    expect(response.status).toBe(504);
    expect((await response.json()).title).toBe('render_worker_timeout');
    expect(logged).toHaveBeenCalledOnce();
  });

  it('is not logged as a failure when it leaves during its upload', async () => {
    const logged = vi.spyOn(Logger.prototype, 'error');
    const encoded = new Response(upload());
    const body = Buffer.from(await encoded.arrayBuffer());
    const received = new Promise<void>((resolve) =>
      app.getHttpServer().once('request', (_req: unknown, res: ServerResponse) => {
        res.once('close', () => setImmediate(resolve));
      }),
    );
    const req = request(`${origin}/v1/organize/merge`, {
      method: 'POST',
      headers: {
        'content-type': encoded.headers.get('content-type')!,
        'content-length': body.length + 1_000,
      },
    });
    req.on('error', () => undefined);
    req.write(body.subarray(0, 100), () => setTimeout(() => req.destroy(), 50));
    await received;
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(calls).toHaveLength(0);
    expect(logged).not.toHaveBeenCalled();
    expect(unhandled).toEqual([]);
  });
});
