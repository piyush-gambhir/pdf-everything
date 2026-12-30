import { spawn } from 'node:child_process';
import { createServer, type AddressInfo, type Server } from 'node:net';
import { fileURLToPath } from 'node:url';

interface Options {
  apiToken: string | null;
  maxRequestBytes?: number;
  maxActiveRenders?: number;
  logRenderTimings?: boolean;
  limits?: { maxPages?: number; maxOutputBytes?: number; deadlineMs?: number };
}

const root = fileURLToPath(new URL('../../', import.meta.url));

async function freePort(): Promise<number> {
  const server = createServer();
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve));
  const { port } = server.address() as AddressInfo;
  await new Promise((resolve) => server.close(resolve));
  return port;
}

/** Stands in for `createHttpServer` of pdf-worker: the same settings, another program. */
export async function createHttpServer(options: Options): Promise<Server> {
  const port = await freePort();
  const settings: Record<string, string | number | null | undefined> = {
    PORT: port,
    // The documents of these tests are no templates.
    ACCEPT_UNPROVEN_TEMPLATES: 'true',
    FONTS_DIR: process.env.FONTS_DIR ?? `${root}fonts/built`,
    API_TOKEN: options.apiToken,
    MAX_REQUEST_BYTES: options.maxRequestBytes,
    MAX_ACTIVE_RENDERS: options.maxActiveRenders,
    MAX_PDF_PAGES: options.limits?.maxPages,
    MAX_PDF_BYTES: options.limits?.maxOutputBytes,
    RENDER_DEADLINE_MS: options.limits?.deadlineMs,
    RENDER_TIMING_LOG: options.logRenderTimings ? 'true' : 'false',
  };
  const env = Object.fromEntries(
    Object.entries(settings)
      .filter(([, value]) => value != null)
      .map(([name, value]) => [name, String(value)]),
  );
  const program = process.env.PDF_MAKER ?? `${root}target/debug/pdf-maker`;
  const child = spawn(program, [], { env, stdio: ['ignore', 'ignore', 'inherit'] });
  for (let attempt = 0; ; attempt++) {
    const ready = await fetch(`http://127.0.0.1:${port}/ready`).then(
      (response) => response.ok,
      () => false,
    );
    if (ready) break;
    if (attempt > 200 || child.exitCode !== null) throw new Error('pdf-maker did not start');
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  return {
    address: () => ({ address: '127.0.0.1', family: 'IPv4', port }),
    close: (done?: () => void) => {
      child.once('exit', () => done?.());
      child.kill();
    },
  } as unknown as Server;
}
