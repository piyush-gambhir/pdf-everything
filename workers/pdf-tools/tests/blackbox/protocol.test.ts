import { connect } from 'node:net';
import { PDFDocument, StandardFonts } from 'pdf-lib';
import { beforeAll, describe, expect, it } from 'vitest';
import { origin, post } from './client.js';

async function pagesPdf(count: number, words = ''): Promise<Buffer> {
  const doc = await PDFDocument.create();
  const font = await doc.embedFont(StandardFonts.Helvetica);
  for (let i = 0; i < count; i++) doc.addPage().drawText(`P${i + 1} ${words}`, { font, size: 9 });
  return Buffer.from(await doc.save());
}

/** A request whose body is still on its way, which holds one of the two places. */
function hold(): Promise<{ end: () => void }> {
  const { hostname, port } = new URL(origin);
  return new Promise((resolve, reject) => {
    const socket = connect(Number(port), hostname, () => {
      socket.write(
        'POST /v1/execute/merge HTTP/1.1\r\nhost: x\r\nexpect: 100-continue\r\ncontent-length: 100\r\n\r\n',
      );
    });
    // The server asks for the body once the request has its place.
    socket.once('data', (data) => {
      if (data.toString().startsWith('HTTP/1.1 100')) resolve({ end: () => socket.destroy() });
      else reject(new Error(data.toString()));
    });
    socket.on('error', reject);
  });
}

const eventually = async (check: () => Promise<boolean>) => {
  for (let i = 0; i < 100; i++) {
    if (await check()) return;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  throw new Error('It did not happen.');
};

describe('the internal protocol', () => {
  let small: Buffer;
  beforeAll(async () => {
    small = await pagesPdf(2);
  });

  it('has the routes of the TypeScript worker', async () => {
    const get = async (path: string) => (await fetch(origin + path)).json();
    expect(await get('/')).toMatchObject({ status: 'ok', service: 'pdf-core-worker' });
    expect(await get('/ready')).toEqual({ status: 'ready' });
    expect((await get('/v1/operations')).operations).toHaveLength(17);
    expect((await fetch(`${origin}/v1/execute/merge`)).status).toBe(404);
    const unknown = await post('unknown', [], {});
    expect(unknown.status).toBe(404);
    expect(await unknown.json()).toMatchObject({ error: 'unknown_operation' });
  });

  it('refuses the third operation, and takes it once a place is free', async () => {
    const held = [await hold(), await hold()];
    // Also a client that sends much gets to read the answer.
    const refused = await post('merge', [Buffer.alloc(8_000_000)], {});
    expect(refused.status).toBe(503);
    expect(refused.headers.get('retry-after')).toBe('1');
    expect(await refused.json()).toMatchObject({ error: 'worker_busy' });
    for (const request of held) request.end();
    await eventually(async () => (await post('merge', [small], {})).status === 200);
  });

  it('frees the place of an operation that fails, and of one whose client leaves', async () => {
    const long = await pagesPdf(3000);
    const ranges = Array.from({ length: 300 }, () => '1-3000');
    for (let i = 0; i < 4; i++) {
      expect((await post('merge', [Buffer.from('x')], {})).status).toBe(422);
      const client = new AbortController();
      const reply = post('split', [long], { mode: 'ranges', ranges }, client.signal);
      setTimeout(() => client.abort(), 60);
      await expect(reply).rejects.toMatchObject({ name: 'AbortError' });
    }
    await eventually(async () => {
      const both = await Promise.all([post('merge', [small], {}), post('merge', [small], {})]);
      return both.every((reply) => reply.status === 200);
    });
  });

  it('answers with the statuses and codes of the TypeScript worker', async () => {
    const cases: Array<[string, Buffer[], unknown, number, string]> = [
      ['merge', [], {}, 422, 'EMPTY_INPUT'],
      ['images-to-pdf', [], {}, 422, 'EMPTY_INPUT'],
      ['rotate', [Buffer.from('no pdf')], { angle: 90 }, 422, 'INVALID_PDF'],
      ['extract-text', [Buffer.from('no pdf')], {}, 422, 'INVALID_PDF'],
      ['reorder', [small], { order: [1, 3] }, 422, 'PAGE_OUT_OF_RANGE'],
      ['reorder', [small], { order: [1, 1] }, 400, 'bad_request'],
      ['extract-pages', [small], { pages: '9' }, 422, 'EMPTY_INPUT'],
      ['remove-pages', [small], { pages: '1-2' }, 422, 'EMPTY_INPUT'],
      ['rotate', [small], { angle: 45 }, 400, 'bad_request'],
      ['watermark', [small], {}, 400, 'bad_request'],
      ['crop', [small], [], 400, 'bad_request'],
    ];
    for (const [operation, files, options, status, error] of cases) {
      const reply = await post(operation, files, options);
      expect([operation, reply.status]).toEqual([operation, status]);
      expect(await reply.json()).toEqual({ error, message: expect.any(String) });
    }
    for (const body of ['', 'x', '[]', '{}', '{"files":[1]}']) {
      const reply = await fetch(`${origin}/v1/execute/merge`, { method: 'POST', body });
      expect(reply.status).toBe(400);
    }
  });

  it('refuses a body over the limit', async () => {
    const reply = await fetch(`${origin}/v1/execute/merge`, {
      method: 'POST',
      body: Buffer.alloc(150 * 1024 * 1024 + 1, 32),
    });
    expect(reply.status).toBe(413);
    expect(await reply.json()).toMatchObject({ error: 'payload_too_large' });
  });
});
