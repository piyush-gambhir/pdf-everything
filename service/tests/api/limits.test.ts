/** Many, large, slow and hostile requests: none may keep the others waiting or fill the memory. */
import { randomBytes } from 'node:crypto';
import { connect, type Socket } from 'node:net';
import { join } from 'node:path';
import { afterEach, beforeAll, describe, expect, it } from 'vitest';
import { longPdf, slowHtml } from '../documents.js';
import { eventually, sandbox as expected, start, type Service } from '../image.js';

const MB = 1024 * 1024;

/** What the process that listens may hold at most, whatever comes, in megabytes. */
const LISTENER = 150;

let service: Service;
let small: Buffer;
const sockets: Socket[] = [];

beforeAll(async () => {
  small = await longPdf(2);
});
afterEach(async () => {
  for (const socket of sockets.splice(0)) socket.destroy();
  await service?.stop();
});

const rotate = (file: Buffer | Uint8Array, signal?: AbortSignal) => {
  const body = new FormData();
  body.append('file', new Blob([file as Uint8Array<ArrayBuffer>]), 'a.pdf');
  body.append('options', '{"angle":90}');
  return fetch(`${service.api}/api/v1/organize/rotate`, { method: 'POST', body, signal });
};
const html = (text: string) =>
  fetch(`${service.api}/api/v1/render/html`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ html: text }),
  });

/** Sends the head of a request and as much of its body as is given. */
function open(address: string, head: string, body: Buffer | string = ''): Promise<Socket> {
  const { hostname, port } = new URL(address);
  return new Promise((resolve, reject) => {
    const socket = connect(Number(port), hostname, () => {
      sockets.push(socket);
      socket.write(`${head}\r\nhost: x\r\n\r\n`);
      socket.write(body, () => resolve(socket));
    });
    socket.once('error', reject);
  });
}

/** Valid, and large because of a file in it that no page uses. */
async function largePdf(size: number): Promise<Buffer> {
  const { PDFDocument, PDFName } = await import('pdf-lib');
  const doc = await PDFDocument.create();
  doc.addPage();
  const stream = doc.context.stream(randomBytes(size));
  doc.catalog.set(PDFName.of('Extra'), doc.context.register(stream));
  return Buffer.from(await doc.save({ useObjectStreams: false }));
}

describe('the service under load', () => {
  it('says how its workers are locked up', async () => {
    service = await start();
    for (const url of [`${service.api}/api`, service.render, service.tools]) {
      const health = await fetch(`${url}/health`);
      expect(health.headers.get('x-pdf-sandbox')).toBe(expected.state);
      const { sandbox } = await (await fetch(`${url}/ready`)).json();
      expect(sandbox).toMatchObject(expected);
      for (const worker of ['render', 'edit', 'text']) {
        expect(sandbox.workers[worker]).toMatchObject({
          ...(expected.state === 'locked' && {
            systemCalls: 'enforced',
            endsWithParent: 'enforced',
          }),
          nothingNew: 'enforced',
          memoryLimit: 'enforced',
          cpuLimit: 'enforced',
        });
      }
    }
    expect(service.logs()).toContain('"msg":"sandbox"');
  });

  it('does not serve when one of its engines does not start, and says which', async () => {
    await expect(start({ PDFIUM_LIBRARY: '/nowhere.so' })).rejects.toThrow('text extraction');
  });

  it('starts one worker of each kind however many ask whether it is ready', async () => {
    service = await start({ MAX_ACTIVE_OPERATIONS: '1' });
    // The one that waited is busy, so another has to start.
    const work = rotate(await longPdf(3000));
    const answers = await Promise.all(
      Array.from({ length: 100 }, () => fetch(`${service.tools}/ready`)),
    );
    expect(new Set(answers.map((answer) => answer.status))).toEqual(new Set([200]));
    const workers = (await service.processes()).filter((name) => name === 'worker-edit');
    expect(workers.length).toBeLessThanOrEqual(2);
    expect((await work).status).toBe(200);
  });

  it('keeps nothing of requests that it refuses', async () => {
    service = await start({ WORKER_API_TOKEN: 'secret', API_TOKEN: 'secret' });
    const body = Buffer.alloc(20 * MB, 32);
    const refused = async (url: string, status: number) => {
      const response = await fetch(url, { method: 'POST', body });
      await response.text();
      expect(response.status).toBe(status);
    };
    await Promise.all(
      Array.from({ length: 10 }, () => [
        refused(`${service.tools}/v1/execute/merge`, 401),
        refused(`${service.render}/v1/render/html`, 401),
        refused(`${service.api}/api/v1/nothing`, 404),
      ]).flat(),
    );
    expect(await service.mostMemory()).toBeLessThan(LISTENER);
  });

  it('passes large files on without holding them', async () => {
    service = await start();
    const file = await largePdf(90 * MB);
    const [one, other] = await Promise.all([
      rotate(file),
      fetch(`${service.tools}/v1/execute/rotate`, {
        method: 'POST',
        body: JSON.stringify({ files: [file.toString('base64')], options: { angle: 90 } }),
      }),
    ]);
    expect([one.status, other.status]).toEqual([200, 200]);
    expect((await one.arrayBuffer()).byteLength).toBeGreaterThan(90 * MB);
    expect(((await other.json()) as { data: string }).data.length).toBeGreaterThan(120 * MB);
    expect(await service.mostMemory()).toBeLessThan(LISTENER);
  });

  it('does not wait for clients that read slowly', async () => {
    service = await start();
    const file = await largePdf(30 * MB);
    const body = JSON.stringify({ files: [file.toString('base64')], options: { angle: 90 } });
    // More results than operations may run at once, and nobody takes them.
    for (let i = 0; i < 6; i++) {
      const head = `POST /v1/execute/rotate HTTP/1.1\r\ncontent-length: ${body.length}`;
      const socket = await open(service.tools, head, body);
      await new Promise((resolve) => socket.once('readable', resolve));
    }
    const began = Date.now();
    expect((await rotate(small)).status).toBe(200);
    expect(Date.now() - began).toBeLessThan(3000);
    expect(await service.mostMemory()).toBeLessThan(LISTENER);
  });

  it('does not wait for clients that send slowly', async () => {
    service = await start();
    const head = (path: string) =>
      `POST ${path} HTTP/1.1\r\ncontent-type: multipart/form-data; boundary=x\r\ncontent-length: 90000000`;
    const start_ =
      '--x\r\nContent-Disposition: form-data; name="file"; filename="a.pdf"\r\n\r\n%PDF-1.5';
    for (let i = 0; i < 20; i++) {
      await open(service.api, head('/api/v1/organize/rotate'), start_);
    }
    for (let i = 0; i < 5; i++) await open(service.tools, head('/v1/execute/merge'), '{');
    for (let i = 0; i < 5; i++) await open(service.render, head('/v1/render/html'), '{');
    const answers = await Promise.all([
      rotate(small),
      html('<p>x'),
      fetch(`${service.api}/api/health`),
    ]);
    expect(answers.map((answer) => answer.status)).toEqual([200, 200, 200]);
  });

  it('answers small requests while large ones run, and says when it is full', async () => {
    service = await start();
    const long = await longPdf(5000);
    const heavy = [rotate(long), html(slowHtml), html(slowHtml)];
    await new Promise((resolve) => setTimeout(resolve, 200));
    const began = Date.now();
    const light = await Promise.all([rotate(small), html('<p>x')]);
    expect(light.map((answer) => answer.status)).toEqual([200, 200]);
    expect(Date.now() - began).toBeLessThan(3000);
    const many = await Promise.all(Array.from({ length: 30 }, () => rotate(long)));
    const busy = many.filter((answer) => answer.status === 503);
    expect(busy.length).toBeGreaterThan(0);
    expect((await busy[0]!.json()).title).toBe('worker_busy');
    expect(many.every((answer) => [200, 503].includes(answer.status))).toBe(true);
    // The large documents have too many pages, or want more than their share of the memory.
    for (const answer of await Promise.all(heavy))
      expect([200, 413, 422, 503]).toContain(answer.status);
    expect((await rotate(small)).status).toBe(200);
  });

  it('says that it has no room when its space for waiting files is used', async () => {
    service = await start({ MAX_SPOOL_BYTES: String(8 * MB) });
    const response = await rotate(await largePdf(10 * MB));
    expect(response.status).toBe(503);
    expect((await response.json()).title).toBe('storage_full');
    expect((await rotate(small)).status).toBe(200);
  });

  it('goes on after a document that wants all memory or never ends', async () => {
    service = await start({ MAX_RENDER_MEMORY_BYTES: '100000000', RENDER_DEADLINE_MS: '4000' });
    const answer = await html(slowHtml);
    expect(answer.status).toBe(413);
    expect(await answer.json()).toMatchObject({
      title: 'needs_more_memory',
      detail: expect.stringContaining('MAX_RENDER_MEMORY_BYTES'),
    });
    expect((await html('<p>x')).status).toBe(200);
  });

  it('reads JSON that is small but would be large as values without filling the memory', async () => {
    service = await start();
    const zeros = `[${'0,'.repeat(3_500_000)}0]`;
    const answers = await Promise.all(
      Array.from({ length: 12 }, () =>
        fetch(`${service.api}/api/v1/render/html`, {
          method: 'POST',
          headers: { 'content-type': 'application/json' },
          body: `{"html":${zeros}}`,
        }),
      ),
    );
    expect(answers.map((answer) => answer.status)).toEqual(Array(12).fill(400));
    expect(await service.mostMemory()).toBeLessThan(LISTENER);
  });

  it('survives hundreds of downloads that nobody reads', async () => {
    service = await start({}, { memory: '1g' });
    const body = new FormData();
    body.append('file', new Blob([randomBytes(20 * MB)]), 'a.pdf');
    const stored = await fetch(`${service.api}/api/v1/files`, { method: 'POST', body });
    const { id } = await stored.json();
    const { hostname, port } = new URL(service.api);
    for (let i = 0; i < 300; i++) {
      const socket = connect(Number(port), hostname, () =>
        socket.write(`GET /api/v1/files/${id}/content HTTP/1.1\r\nhost: x\r\n\r\n`),
      );
      socket.on('error', () => undefined);
      socket.pause();
      sockets.push(socket);
    }
    await new Promise((resolve) => setTimeout(resolve, 5000));
    expect(await service.mostMemory()).toBeLessThan(LISTENER);
    // They lose their connection after half a minute; then others are served.
    const next = await fetch(`${service.api}/api/health`, { signal: AbortSignal.timeout(75_000) });
    expect(next.status).toBe(200);
    expect((await rotate(small)).status).toBe(200);
  });

  it('takes no more options than fit on a page beside a file', async () => {
    service = await start();
    const body = new FormData();
    body.append('file', new Blob([small as Uint8Array<ArrayBuffer>]), 'a.pdf');
    body.append('options', JSON.stringify({ angle: 90, other: 'x'.repeat(MB) }));
    const response = await fetch(`${service.api}/api/v1/organize/rotate`, { method: 'POST', body });
    expect(response.status).toBe(413);
  });

  it('has a limit for all stored files, and says that it needs 1 GB', async () => {
    service = await start({ MAX_STORAGE_BYTES: String(5 * MB) });
    const store = (size: number) => {
      const body = new FormData();
      body.append('file', new Blob([randomBytes(size)]), 'a.pdf');
      return fetch(`${service.api}/api/v1/files`, { method: 'POST', body });
    };
    expect((await store(3 * MB)).status).toBe(201);
    const refused = await store(3 * MB);
    expect(refused.status).toBe(503);
    expect((await refused.json()).title).toBe('storage_full');
    await expect(start({}, { memory: '512m' })).rejects.toThrow('at least 1 GB');
  });

  it('renders Chinese in every script and weight within 512 MB', async () => {
    service = await start({}, { memory: '512m', args: ['serve', 'render'] });
    const text = '发票 总计 1,287.00 ' + '付款条件与说明'.repeat(20);
    for (let i = 0; i < 25; i++) {
      const family = i % 2 ? 'sans-serif' : 'serif';
      const response = await fetch(`${service.render}/v1/render/html`, {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({
          html: `<!doctype html><html lang=zh><p style="font-family:Brand,${family}">${text}<b>${text}</b>`,
        }),
      });
      expect(response.status, await response.text()).toBe(200);
    }
  });

  it('stops at the largest result, whether one file or many', async () => {
    service = await start({ MAX_OUTPUT_BYTES: '5000' });
    const body = new FormData();
    const file = await longPdf(60);
    body.append('file', new Blob([file as Uint8Array<ArrayBuffer>]), 'a.pdf');
    body.append('options', '{"mode":"each"}');
    const split = await fetch(`${service.api}/api/v1/organize/split`, { method: 'POST', body });
    for (const answer of [split, await rotate(file)]) {
      expect(answer.status).toBe(422);
      expect((await answer.json()).title).toBe('output_too_large');
    }
    expect((await rotate(small)).status).toBe(200);
  });

  // That of AWS Fargate, which has no Landlock and lacks a call that the program would use.
  it.skipIf(expected.state === 'limits')('works on a kernel of version 5.10', async () => {
    const seccomp = join(import.meta.dirname, 'kernel-5.10.json');
    service = await start({}, { seccomp });
    expect((await html('<!doctype html><p>x')).status).toBe(200);
    expect((await rotate(small)).status).toBe(200);
    const { sandbox } = await (await fetch(`${service.render}/ready`)).json();
    expect(sandbox.state).toBe('locked');
    expect(sandbox.workers.render.landlock).toBe('missing');
  });
});
