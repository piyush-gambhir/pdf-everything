/** Documents of no proven template, with a real worker that has Chromium beside the service. */
import { createServer, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import { docker, eventually, start, type Service } from '../image.js';

const image =
  process.env.PDF_BROWSER_IMAGE ?? 'ghcr.io/piyush-gambhir/pdf-everything-pdf-worker:0.2.0';
const name = `pdf-everything-browser-${process.pid}`;
const invoice = '<!doctype html><title>x</title><h1>Invoice 1042</h1><p>Total 1,200.00</p>';

let service: Service;
let lambda: Server;
/** What the stand-in for AWS Lambda was sent. */
const invoked: { url?: string; signature?: string; event: Record<string, never> }[] = [];

beforeAll(async () => {
  await docker('run', '--detach', '--name', name, '--publish', '127.0.0.1::8010', image);
  const worker = `http://${(await docker('port', name, '8010/tcp')).split('\n')[0]}`;
  await eventually(
    () =>
      fetch(`${worker}/ready`).then(
        (answer) => answer.ok,
        () => false,
      ),
    'Chromium starts',
  );
  // Hands the event of an invocation to the worker, as the Lambda Web Adapter in its image does.
  lambda = createServer(async (request, response) => {
    const parts: Buffer[] = [];
    for await (const part of request) parts.push(part as Buffer);
    const event = JSON.parse(Buffer.concat(parts).toString());
    invoked.push({ url: request.url, signature: request.headers.authorization, event });
    const answer = await fetch(worker + event.rawPath, {
      method: event.requestContext.http.method,
      headers: { 'content-type': event.headers['content-type'] },
      body: event.body,
    });
    const body = Buffer.from(await answer.arrayBuffer()).toString('base64');
    response.end(
      JSON.stringify({
        statusCode: answer.status,
        headers: Object.fromEntries(answer.headers),
        body,
        isBase64Encoded: true,
      }),
    );
  });
  await new Promise<void>((resolve) => lambda.listen(0, '0.0.0.0', resolve));
});
afterEach(() => service?.stop());
afterAll(async () => {
  lambda?.close();
  await docker('rm', '--force', name);
});

const render = (kind: 'html' | 'markdown', text: string, query = '') =>
  fetch(`${service.api}/api/v1/render/${kind}${query}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ [kind]: text }),
  });

async function check() {
  const passed = await render('html', invoice);
  expect(passed.status, await passed.clone().text()).toBe(200);
  expect(passed.headers.get('content-type')).toBe('application/pdf');
  expect(passed.headers.get('x-pdf-renderer')).toBe('chromium');
  expect(passed.headers.get('x-pdf-renderer-reason')).toBe('template_not_proven');
  expect(Buffer.from(await passed.arrayBuffer()).toString('latin1')).toContain('Skia/PDF');

  const inside = await fetch(`${service.render}/v1/render/html`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ html: invoice }),
  });
  expect(inside.headers.get('x-pdf-renderer')).toBe('chromium');
  expect(inside.headers.get('x-pdf-renderer-reason')).toBe('template_not_proven');
  expect(inside.headers.get('x-pdf-page-count')).toBe('1');

  const stored = await (await render('html', invoice, '?output=ref')).json();
  expect(stored).toMatchObject({ mime: 'application/pdf' });

  // The Markdown templates are proven.
  const drawn = await render('markdown', '# Invoice 1042\n\nTotal 1,200.00');
  expect(drawn.headers.get('x-pdf-renderer')).toBe('fagus');
  expect(drawn.headers.get('x-pdf-renderer-reason')).toBeNull();
  const lines = service
    .logs()
    .split('\n')
    .filter((line) => line.includes('"msg":"render"'));
  const outcomes = lines.map((line) => JSON.parse(line)).map((line) => line.outcome);
  expect(outcomes).toEqual(['passed_on', 'passed_on', 'passed_on', 'ok']);
}

describe('a document of no proven template', () => {
  it('goes to the address of a browser worker', async () => {
    const address = await docker(
      'inspect',
      '--format',
      '{{.NetworkSettings.Networks.bridge.IPAddress}}',
      name,
    );
    service = await start({
      ACCEPT_UNPROVEN_TEMPLATES: 'false',
      BROWSER_WORKER_URL: `http://${address}:8010`,
    });
    await check();
  });

  it('goes to an AWS Lambda function that has a browser', async () => {
    const { port } = lambda.address() as AddressInfo;
    service = await start({
      ACCEPT_UNPROVEN_TEMPLATES: 'false',
      BROWSER_WORKER_FUNCTION: 'chromium',
      AWS_ENDPOINT_URL_LAMBDA: `http://host.docker.internal:${port}`,
      AWS_REGION: 'us-east-1',
      AWS_ACCESS_KEY_ID: 'example',
      AWS_SECRET_ACCESS_KEY: 'example',
    });
    await check();
    expect(invoked).toHaveLength(3);
    expect(invoked[0]!.url).toBe('/2015-03-31/functions/chromium/invocations');
    expect(invoked[0]!.signature).toContain('AWS4-HMAC-SHA256 Credential=example/');
    expect(invoked[0]!.event).toMatchObject({ version: '2.0', rawPath: '/v1/render/html' });
  });

  it('is refused with its reason when there is none', async () => {
    service = await start({ ACCEPT_UNPROVEN_TEMPLATES: 'false' });
    const answer = await render('html', invoice);
    expect(answer.status).toBe(422);
    const problem = await answer.json();
    expect(problem.title).toBe('needs_browser');
    expect(problem.errors[0].code).toBe('template_not_proven');
  });
});
