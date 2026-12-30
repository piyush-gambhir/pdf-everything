/**
 * What happens to a request whose client leaves. The gateway was tested with workers that were
 * replaced by a stand-in; here the work is real, and takes some seconds.
 */
import { readdirSync } from 'node:fs';
import { Agent, request } from 'node:http';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { longPdf, slowHtml } from '../documents.js';
import { eventually, start, type Service } from '../image.js';

describe('a client that disconnects', () => {
  let service: Service;
  let pdf: Buffer;

  beforeAll(async () => {
    pdf = await longPdf(8000);
    service = await start({
      MAX_ACTIVE_RENDERS: '2',
      MAX_ACTIVE_OPERATIONS: '1',
      PDF_RENDER_WORKER_TIMEOUT_MS: '700',
    });
  });
  afterAll(() => service?.stop());

  const errors = () =>
    service
      .logs()
      .split('\n')
      .filter((line) => line.startsWith('pdf-everything: '));
  const cancelled = () => service.logs().split('"outcome":"cancelled"').length - 1;
  const stored = () => readdirSync(service.storage, { recursive: true }).length;

  const render = (query = '', html = '<p>x</p>', signal?: AbortSignal) =>
    fetch(`${service.api}/api/v1/render/html${query}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ html }),
      signal,
    });
  const split = (file: Buffer, signal?: AbortSignal) => {
    const body = new FormData();
    body.append('file', new Blob([file], { type: 'application/pdf' }), 'a.pdf');
    body.append('options', '{"mode":"each"}');
    return fetch(`${service.api}/api/v1/organize/split`, { method: 'POST', body, signal });
  };

  it.each([
    ['a JSON render', (signal: AbortSignal) => render('', slowHtml, signal)],
    ['a stored render', (signal: AbortSignal) => render('?output=ref', slowHtml, signal)],
  ])('stops the work of %s, without logging a failure', async (_name, send) => {
    const [failures, ended, files] = [errors().length, cancelled(), stored()];
    const client = new AbortController();
    const reply = send(client.signal);
    setTimeout(() => client.abort(), 500);
    await expect(reply).rejects.toMatchObject({ name: 'AbortError' });
    await eventually(() => cancelled() === ended + 1, 'The render ends');

    expect((await render()).status).toBe(200);
    expect(errors()).toHaveLength(failures);
    expect(stored()).toBe(files);
  });

  it('stops the work of an upload, and gives its place to the next', async () => {
    const [failures, files] = [errors().length, stored()];
    const client = new AbortController();
    const reply = split(pdf, client.signal);
    setTimeout(() => client.abort(), 150);
    await expect(reply).rejects.toMatchObject({ name: 'AbortError' });
    await eventually(async () => {
      const next = await split(pdf.subarray(0, 100));
      return next.status === 422;
    }, 'The place is free');
    expect(errors()).toHaveLength(failures);
    expect(stored()).toBe(files);
  });

  it('leaves the other requests alone, also on a reused connection', async () => {
    const agent = new Agent({ keepAlive: true, maxSockets: 1 });
    const post = () =>
      new Promise<{ status?: number; reused: boolean }>((resolve, reject) => {
        const req = request(`${service.api}/api/v1/render/html`, {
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
        const ended = cancelled();
        const client = new AbortController();
        const neighbour = render('', slowHtml, client.signal).catch(() => 'left');
        await new Promise((resolve) => setTimeout(resolve, 200));
        const kept = post();
        client.abort();
        expect(await neighbour).toBe('left');
        expect(await kept).toEqual({ status: 200, reused });
        await eventually(() => cancelled() === ended + 1, 'The neighbour ends');
      }
    } finally {
      agent.destroy();
    }
  });

  it('still answers 504, and logs it, when the client waits but the work takes too long', async () => {
    const response = await render('', slowHtml);
    expect(response.status).toBe(504);
    expect(await response.json()).toMatchObject({
      title: 'render_worker_timeout',
      detail: 'The PDF render worker did not answer within 700 ms.',
    });
    await eventually(() => errors().some((line) => line.includes('504')), 'It is logged');
  });

  it('is not logged as a failure when it leaves during its upload', async () => {
    const failures = errors().length;
    const req = request(`${service.api}/api/v1/organize/merge`, {
      method: 'POST',
      headers: { 'content-type': 'multipart/form-data; boundary=x', 'content-length': 5000 },
    });
    req.on('error', () => undefined);
    req.write('--x\r\nContent-Disposition: form-data; name="files"; filename="a.pdf"\r\n\r\n%PDF');
    setTimeout(() => req.destroy(), 100);
    await new Promise((resolve) => setTimeout(resolve, 400));
    expect(errors()).toHaveLength(failures);
  });
});
