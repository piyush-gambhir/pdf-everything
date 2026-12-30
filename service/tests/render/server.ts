/** Stands in for `createHttpServer` of pdf-worker: the same settings, another program. */
import type { Server } from 'node:http';
import { start } from '../image.js';

interface Options {
  apiToken: string | null;
  maxRequestBytes?: number;
  maxActiveRenders?: number;
  logRenderTimings?: boolean;
  limits?: { maxPages?: number };
}

export async function createHttpServer(options: Options): Promise<Server> {
  const settings = {
    API_TOKEN: options.apiToken,
    MAX_RENDER_REQUEST_BYTES: options.maxRequestBytes,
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
  const service = await start(env);
  return {
    address: () => ({ address: '127.0.0.1', port: Number(new URL(service.render).port) }),
    close: (done?: () => void) => void service.stop().then(done),
  } as unknown as Server;
}
