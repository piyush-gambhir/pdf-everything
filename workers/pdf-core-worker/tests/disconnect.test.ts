import type { Server } from 'node:http';
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { extractText, mergePdfs, splitPdf } from '../core/index.js';
import { executeOperation } from '../http/dispatch.js';
import { createCoreWorkerServer } from '../http/server.js';
import { makePdf } from './fixtures.js';

const real = await vi.importActual<typeof import('../http/dispatch.js')>('../http/dispatch.js');
vi.mock('../http/dispatch.js', async (importOriginal) => {
  const original = await importOriginal<typeof import('../http/dispatch.js')>();
  return { ...original, executeOperation: vi.fn(original.executeOperation) };
});

describe('a caller that disconnects', () => {
  let server: Server;
  let origin: string;
  let pdf: string;
  const unhandled: unknown[] = [];
  const onUnhandled = (reason: unknown) => unhandled.push(reason);

  beforeAll(async () => {
    process.on('unhandledRejection', onUnhandled);
    pdf = (await makePdf(300)).toString('base64');
    server = await createCoreWorkerServer({ port: 0, apiToken: null, maxActiveOperations: 1 });
    const address = server.address();
    if (!address || typeof address === 'string') throw new Error('Expected TCP server address.');
    origin = `http://127.0.0.1:${address.port}`;
  });

  afterAll(async () => {
    await new Promise<void>((resolve) => server.close(() => resolve()));
    process.off('unhandledRejection', onUnhandled);
  });

  const execute = (
    operation: string,
    files: string[],
    options: unknown = {},
    signal?: AbortSignal,
  ) =>
    fetch(`${origin}/v1/execute/${operation}`, {
      method: 'POST',
      headers: { 'content-type': 'application/json' },
      body: JSON.stringify({ files, options }),
      signal,
    });

  /** Runs the real operation, and keeps what became of it. */
  function watchNext() {
    const watched: { run?: Promise<unknown>; signal?: AbortSignal } = {};
    vi.mocked(executeOperation).mockImplementationOnce((...args) => {
      watched.signal = args[3];
      const run = real.executeOperation(...args);
      watched.run = run;
      return run;
    });
    return watched;
  }

  it.each([
    ['extract-text', 1, {}],
    ['merge', 8, {}],
    ['split', 1, { mode: 'each' }],
  ])('stops %s before it is done, and frees its slot', async (operation, copies, options) => {
    const watched = watchNext();
    const client = new AbortController();
    const reply = execute(operation, Array<string>(copies).fill(pdf), options, client.signal);
    reply.catch(() => undefined);
    await vi.waitFor(() => expect(watched.run).toBeDefined(), { interval: 1 });
    client.abort();

    await expect(reply).rejects.toMatchObject({ name: 'AbortError' });
    await expect(watched.run).rejects.toMatchObject({ name: 'AbortError' });
    expect((await execute('merge', [pdf])).status).toBe(200);
    expect(unhandled).toEqual([]);
  });

  it('does not signal an operation whose caller stays', async () => {
    const watched = watchNext();
    const response = await execute('extract-text', [pdf]);
    expect(response.status).toBe(200);
    expect(((await response.json()) as { meta: unknown }).meta).toEqual({ pageCount: 300 });
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(watched.signal?.aborted).toBe(false);
  });
});

describe('cancellable operations', () => {
  it.each([
    ['extractText', (pdf: Buffer, signal: AbortSignal) => extractText(pdf, {}, signal)],
    ['mergePdfs', (pdf: Buffer, signal: AbortSignal) => mergePdfs([pdf, pdf, pdf], signal)],
    ['splitPdf', (pdf: Buffer, signal: AbortSignal) => splitPdf(pdf, { mode: 'each' }, signal)],
  ])('%s stops on its signal, and is unchanged by one that stays quiet', async (_name, run) => {
    const pdf = await makePdf(3);
    await expect(run(pdf, AbortSignal.abort())).rejects.toMatchObject({ name: 'AbortError' });
    await expect(run(pdf, new AbortController().signal)).resolves.toBeDefined();
  });
});
