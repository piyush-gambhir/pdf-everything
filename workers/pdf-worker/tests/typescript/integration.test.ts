import { execFileSync } from 'node:child_process';
import { createServer, type Server } from 'node:http';
import puppeteer from 'puppeteer-core';
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import {
  RenderLimitError,
  countPdfPages,
  prepareBrowser,
  renderHtmlToPdf,
  resolveChromiumPath,
  shutdownBrowser,
  type RenderTimings,
} from '../../core/html.js';
import { rcaTemplate } from '../../core/templates/rca.js';
import { createHttpServer } from '../../deploy/docker/http.js';

const chromium = process.env.RUN_BROWSER_INTEGRATION === '1' ? resolveChromiumPath() : null;

afterAll(() => shutdownBrowser());

function getServerOrigin(server: Server): string {
  const address = server.address();
  if (!address || typeof address === 'string') {
    throw new Error('Server is not listening.');
  }
  return `http://127.0.0.1:${address.port}`;
}

async function expectPdf(response: Response) {
  expect(response.status).toBe(200);
  expect(response.headers.get('content-type')).toBe('application/pdf');
  const pdf = Buffer.from(await response.arrayBuffer());
  expect(pdf.subarray(0, 5).toString('ascii')).toBe('%PDF-');
  expect(pdf.length).toBeGreaterThan(100);
}

describe.skipIf(!chromium)('integration: real Chromium rendering', () => {
  let server: Server;
  let origin: string;

  beforeAll(async () => {
    server = await createHttpServer({ port: 0, apiToken: null });
    origin = getServerOrigin(server);
  });

  afterAll(() => new Promise<void>((resolve) => server.close(() => resolve())));

  it('renders HTML', async () => {
    const response = await fetch(`${origin}/v1/render/html`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        html: '<!DOCTYPE html><html><body><h1>HTML integration test</h1></body></html>',
      }),
    });
    await expectPdf(response);
  }, 30_000);

  it('renders both the RCA label and the incident heading stripe', async () => {
    const html = rcaTemplate('<h1>Incident</h1>', 'Report');
    const pdf = await renderHtmlToPdf(
      html,
      {},
      {
        postProcess: () => {
          const heading = document.querySelector('h1')!;
          const label = getComputedStyle(heading, '::before');
          const stripe = getComputedStyle(heading, '::after');
          if (!label.content.includes('ROOT CAUSE ANALYSIS') || label.position === 'absolute') {
            throw new Error('The report label must occupy its own line');
          }
          if (stripe.content === 'none' || !stripe.backgroundImage.includes('linear-gradient')) {
            throw new Error('Missing incident heading stripe');
          }
        },
      },
    );
    expect(countPdfPages(pdf)).toBe(1);
  }, 30_000);

  it('renders Markdown through the shared HTML renderer', async () => {
    const response = await fetch(`${origin}/v1/render/markdown`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({
        markdown: '# Markdown integration test\n\nRendered through the shared browser core.',
      }),
    });
    await expectPdf(response);
  }, 30_000);
});

const pageBreaks = (count: number) =>
  Array.from(
    { length: count },
    (_, i) => `<div style="break-before:page">page ${i + 2}</div>`,
  ).join('');

describe.skipIf(!chromium)('integration: the renderer is sealed', () => {
  let probe: Server;
  let probeOrigin: string;
  const hits: string[] = [];

  beforeAll(async () => {
    probe = createServer((req, res) => {
      hits.push(req.url ?? '');
      res.end('reached');
    });
    await new Promise<void>((resolve) => probe.listen(0, '127.0.0.1', resolve));
    probeOrigin = getServerOrigin(probe);
  });

  afterAll(() => new Promise<void>((resolve) => probe.close(() => resolve())));

  it('fetches nothing, keeps the document through a refresh, and still loads data: URIs', async () => {
    const url = (path: string) => `${probeOrigin}/${path}`;
    const pdf = await renderHtmlToPdf(`<!doctype html><html><head>
      <link rel="stylesheet" href="${url('stylesheet')}">
      <link rel="preconnect" href="${url('preconnect')}">
      <link rel="prefetch" href="${url('prefetch')}">
      <style>@import url("${url('import')}");
        @font-face { font-family: Remote; src: url("${url('font')}"); }
        body { font-family: Remote; background: url("${url('background')}"); }</style>
      <meta http-equiv="refresh" content="0;url=${url('refresh')}">
      <script src="${url('script')}"></script>
      </head><body><p>page 1</p>
      <img src="${url('image')}"><iframe src="${url('frame')}"></iframe>
      <object data="${url('object')}"></object>
      <img src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==">
      ${pageBreaks(2)}</body></html>`);
    await new Promise((resolve) => setTimeout(resolve, 500));
    expect(hits).toEqual([]);
    expect(countPdfPages(pdf)).toBe(3);
    expect(pdf.toString('latin1')).toContain('/Subtype /Image');
  }, 30_000);

  it('does not run page scripts, but runs trusted post-processing', async () => {
    const html = `<!doctype html><body><p>page 1</p>
      <script>document.body.insertAdjacentHTML('beforeend', ${JSON.stringify(pageBreaks(4))});</script></body>`;
    expect(countPdfPages(await renderHtmlToPdf(html))).toBe(1);

    const postProcessed = await renderHtmlToPdf(
      html,
      {},
      {
        postProcess: () => {
          const div = document.createElement('div');
          div.style.breakBefore = 'page';
          div.textContent = 'added by the template';
          document.body.append(div);
        },
      },
    );
    expect(countPdfPages(postProcessed)).toBe(2);
  }, 30_000);

  it('enforces the page, size and time limits', async () => {
    const fivePages = `<!doctype html><body><p>page 1</p>${pageBreaks(4)}</body>`;
    await expect(renderHtmlToPdf(fivePages, {}, { limits: { maxPages: 4 } })).rejects.toMatchObject(
      { code: 'page_limit_exceeded' },
    );
    expect(countPdfPages(await renderHtmlToPdf(fivePages, {}, { limits: { maxPages: 5 } }))).toBe(
      5,
    );

    await expect(
      renderHtmlToPdf('<p>x</p>', {}, { limits: { maxOutputBytes: 100 } }),
    ).rejects.toMatchObject({ code: 'output_too_large' });

    const late = renderHtmlToPdf('<p>x</p>', {}, { limits: { deadlineMs: 5 } });
    await expect(late).rejects.toBeInstanceOf(RenderLimitError);
    await expect(late).rejects.toMatchObject({ code: 'render_timeout' });
  }, 60_000);
});

function browserPid(): number | undefined {
  const rows = execFileSync('ps', ['-A', '-o', 'pid=,ppid=,stat='], { encoding: 'utf8' });
  for (const row of rows.trim().split('\n')) {
    const [pid, ppid, stat] = row.trim().split(/\s+/);
    if (Number(ppid) === process.pid && !stat?.startsWith('Z')) return Number(pid);
  }
  return undefined;
}

async function until(condition: () => boolean): Promise<void> {
  for (let i = 0; i < 100 && !condition(); i++) {
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  expect(condition()).toBe(true);
}

describe.skipIf(!chromium)('integration: one browser serves every render', () => {
  it('reuses the browser, and starts a new one after it dies', async () => {
    await prepareBrowser();
    const first = browserPid();
    expect(first).toBeDefined();
    expect(countPdfPages(await renderHtmlToPdf('<p>one</p>'))).toBe(1);
    expect(countPdfPages(await renderHtmlToPdf('<p>two</p>'))).toBe(1);
    expect(browserPid()).toBe(first);

    process.kill(-first!, 'SIGKILL');
    await until(() => browserPid() !== first);
    expect(countPdfPages(await renderHtmlToPdf('<p>three</p>'))).toBe(1);
    expect(browserPid()).not.toBe(first);
  }, 60_000);

  it('a render past its deadline leaves the browser working for the next', async () => {
    await prepareBrowser();
    const before = browserPid();
    const rows = '<tr><td>row</td><td>cell</td><td>cell</td></tr>'.repeat(20_000);
    const heavy = `<!doctype html><table>${rows}</table>`;
    await expect(renderHtmlToPdf(heavy, {}, { limits: { deadlineMs: 300 } })).rejects.toMatchObject(
      { code: 'render_timeout' },
    );
    expect(countPdfPages(await renderHtmlToPdf('<p>after</p>'))).toBe(1);
    expect(browserPid()).toBe(before);
  }, 60_000);
});

describe.skipIf(!chromium)('integration: a client that disconnects', () => {
  it('gives up its page at any step, while its neighbour and the browser go on', async () => {
    await shutdownBrowser();
    const launch = vi.spyOn(puppeteer, 'launch');
    const log = vi.spyOn(console, 'log').mockImplementation(() => undefined);
    const unhandled: unknown[] = [];
    const onUnhandled = (reason: unknown) => unhandled.push(reason);
    process.on('unhandledRejection', onUnhandled);
    const server = await createHttpServer({
      port: 0,
      apiToken: null,
      maxActiveRenders: 2,
      logRenderTimings: true,
    });
    const render = (html: string, signal?: AbortSignal) =>
      fetch(`${getServerOrigin(server)}/v1/render/html`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ html }),
        signal,
      });
    const table = (rows: number) =>
      `<!doctype html><table>${'<tr><td>row</td><td>cell</td></tr>'.repeat(rows)}</table>`;
    const outcomes = () => log.mock.calls.map(([line]) => JSON.parse(String(line)).outcome);
    try {
      let round = 0;
      for (const leaveAfterMs of [0, 30, 100, 300, 600]) {
        const client = new AbortController();
        const abandoned = render(table(60_000), client.signal).catch(() => 'left');
        const neighbour = render(table(500));
        await new Promise((resolve) => setTimeout(resolve, leaveAfterMs));
        client.abort();
        expect(await abandoned).toBe('left');
        await expectPdf(await neighbour);
        round++;
        await vi.waitFor(
          () => expect(outcomes().filter((outcome) => outcome === 'ok')).toHaveLength(round),
          { timeout: 5_000 },
        );
        // The abandoned render keeps its slot until its page has closed.
        const browser = await launch.mock.results[0]?.value;
        await vi.waitFor(async () => expect(await browser.pages()).toHaveLength(1), {
          timeout: 10_000,
        });
      }
      await vi.waitFor(async () => expect((await render('<p>next</p>')).status).toBe(200));
      expect(outcomes()).toContain('cancelled');
      expect(outcomes().filter((o) => o !== 'ok' && o !== 'cancelled')).toEqual([]);

      expect(launch).toHaveBeenCalledOnce();
      const browser = await launch.mock.results[0]?.value;
      await vi.waitFor(async () => expect(await browser.pages()).toHaveLength(1), {
        timeout: 5_000,
      });
      expect(unhandled).toEqual([]);
    } finally {
      process.off('unhandledRejection', onUnhandled);
      log.mockRestore();
      launch.mockRestore();
      await new Promise<void>((resolve) => server.close(() => resolve()));
    }
  }, 60_000);
});

describe.skipIf(!chromium)('integration: render timings', () => {
  it('reports every step of a render, and never the document', async () => {
    const reports: RenderTimings[] = [];
    const pdf = await renderHtmlToPdf(
      '<!doctype html><body><p>Passenger: Ada Lovelace</p></body>',
      {},
      { onTimings: (timings) => reports.push(timings) },
    );
    expect(reports).toHaveLength(1);
    const [timings] = reports;
    expect(timings).toMatchObject({ outcome: 'ok', pages: 1, bytes: pdf.length });
    for (const step of ['browser', 'newPage', 'setContent', 'pdf', 'validate', 'close', 'total'])
      expect(timings?.ms).toHaveProperty(step, expect.any(Number));
    expect(timings?.failedIn).toBeUndefined();
    expect(JSON.stringify(timings)).not.toContain('Lovelace');
  }, 30_000);

  it('names the step a render ran out of time in', async () => {
    const reports: RenderTimings[] = [];
    const rows = '<tr><td>row</td><td>cell</td></tr>'.repeat(20_000);
    await expect(
      renderHtmlToPdf(
        `<!doctype html><table>${rows}</table>`,
        {},
        {
          limits: { deadlineMs: 300 },
          onTimings: (timings) => reports.push(timings),
        },
      ),
    ).rejects.toMatchObject({ code: 'render_timeout' });
    expect(reports).toHaveLength(1);
    expect(reports[0]).toMatchObject({ outcome: 'render_timeout' });
    expect(['browser', 'newPage', 'setContent', 'pdf']).toContain(reports[0]?.failedIn);
  }, 30_000);

  it('logs one line per HTTP render when the server is asked to', async () => {
    const server = await createHttpServer({ port: 0, apiToken: null, logRenderTimings: true });
    const log = vi.spyOn(console, 'log').mockImplementation(() => undefined);
    try {
      const response = await fetch(`${getServerOrigin(server)}/v1/render/markdown`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ markdown: '# Ada Lovelace', options: { template: 'rca' } }),
      });
      expect(response.status).toBe(200);
      const lines = log.mock.calls.map(([line]) => JSON.parse(String(line)));
      expect(lines).toHaveLength(1);
      expect(lines[0]).toMatchObject({
        level: 'info',
        msg: 'render',
        route: 'markdown',
        outcome: 'ok',
      });
      expect(lines[0].ms).toHaveProperty('postProcess', expect.any(Number));
      expect(JSON.stringify(lines[0])).not.toContain('Lovelace');
    } finally {
      log.mockRestore();
      await new Promise<void>((resolve) => server.close(() => resolve()));
    }
  }, 30_000);
});
