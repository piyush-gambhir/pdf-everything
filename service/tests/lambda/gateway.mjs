// AWS Lambda and an API Gateway on this machine, for the Lambda image (PDF_LAMBDA_IMAGE):
//   node service/tests/lambda/gateway.mjs COMMAND [ARGUMENT...]
// It runs the command with one more argument, the address of the gateway, and ends as it does.
//
// The function has the memory of PDF_LAMBDA_MEMORY (512, in MB), the user that Lambda gives it, and
// a kernel that refuses what Lambda's does (seccomp.json, taken from a function in us-east-1).
import { spawn, spawnSync } from 'node:child_process';
import { createServer } from 'node:http';

const image = process.env.PDF_LAMBDA_IMAGE ?? 'pdf-everything-lambda:local';
const memory = process.env.PDF_LAMBDA_MEMORY ?? '512';
const name = `pdf-everything-lambda-${process.pid}`;
const profile = new URL('./seccomp.json', import.meta.url).pathname;

/** Requests that wait for the function, the function when it waits for one, and what it works on. */
const waiting = [];
const working = new Map();
let idle = null;
let count = 0;
let starts = 0;
let over = false;

function pass() {
  if (!idle || waiting.length === 0) return;
  const [function_, { event, answer }] = [idle, waiting.shift()];
  idle = null;
  const id = `request-${count++}`;
  working.set(id, answer);
  function_.writeHead(200, {
    'content-type': 'application/json',
    'lambda-runtime-aws-request-id': id,
    'lambda-runtime-deadline-ms': String(Date.now() + 120_000),
    'lambda-runtime-invoked-function-arn': 'arn:aws:lambda:us-east-1:000000000000:function:pdf',
  });
  function_.end(event);
}

async function read(request) {
  const parts = [];
  for await (const part of request) parts.push(part);
  return Buffer.concat(parts);
}

/** What the function asks of Lambda. */
const runtime = createServer(async (request, response) => {
  if (request.url.endsWith('/invocation/next')) {
    idle = response;
    response.on('close', () => idle === response && (idle = null));
    return pass();
  }
  const [, id, kind] = /\/invocation\/([^/]+)\/(response|error)$/.exec(request.url) ?? [];
  const body = await read(request);
  const answer = working.get(id);
  working.delete(id);
  response.writeHead(202).end();
  if (!answer) return;
  if (kind === 'error') return answer.writeHead(502).end(body);
  const { statusCode, headers, body: content, isBase64Encoded } = JSON.parse(body);
  answer.writeHead(statusCode, headers);
  answer.end(Buffer.from(content ?? '', isBase64Encoded ? 'base64' : 'utf8'));
});

/** What a caller asks of the gateway: a request as an event of its HTTP API. */
const gateway = createServer(async (request, response) => {
  const body = await read(request);
  const { pathname, search } = new URL(request.url, 'http://localhost');
  const event = JSON.stringify({
    version: '2.0',
    routeKey: '$default',
    rawPath: pathname,
    rawQueryString: search.slice(1),
    headers: request.headers,
    requestContext: {
      stage: '$default',
      requestId: 'request',
      timeEpoch: Date.now(),
      http: { method: request.method, path: pathname, protocol: 'HTTP/1.1', sourceIp: '127.0.0.1' },
    },
    body: body.toString('utf8'),
    isBase64Encoded: false,
  });
  if (Buffer.byteLength(event) > 6 << 20) return response.writeHead(413).end();
  waiting.push({ event, answer: response });
  pass();
});

const listen = (server, host) =>
  new Promise((resolve) => server.listen(0, host, () => resolve(server.address().port)));

function launch() {
  starts++;
  const api = `host.docker.internal:${runtime.address().port}`;
  const settings = {
    AWS_LAMBDA_RUNTIME_API: api,
    AWS_LAMBDA_FUNCTION_NAME: 'pdf',
    AWS_LAMBDA_FUNCTION_VERSION: '1',
    AWS_LAMBDA_FUNCTION_MEMORY_SIZE: memory,
    AWS_LAMBDA_LOG_GROUP_NAME: 'group',
    AWS_LAMBDA_LOG_STREAM_NAME: 'stream',
  };
  const container = spawn(
    'docker',
    [
      ...['run', '--rm', '--name', name, '--read-only', '--tmpfs', '/tmp', '--cap-drop', 'ALL'],
      ...['--security-opt', 'no-new-privileges', '--security-opt', `seccomp=${profile}`],
      ...['--user', '993:990', '--memory', `${memory}m`, '--memory-swap', `${memory}m`],
      ...['--add-host', 'host.docker.internal:host-gateway'],
      ...Object.entries(settings).flatMap(([key, value]) => ['--env', `${key}=${value}`]),
      ...(process.env.PDF_LAMBDA_ENV?.split(' ').flatMap((pair) => ['--env', pair]) ?? []),
      image,
    ],
    { stdio: ['ignore', process.env.PDF_LAMBDA_LOG ? 'inherit' : 'ignore', 'inherit'] },
  );
  // Lambda starts another environment for the next request, and answers what is lost with 502.
  container.on('exit', (code) => {
    for (const answer of working.values()) answer.writeHead(502).end(`it ended (${code})`);
    working.clear();
    if (over) return;
    console.error(`the environment ended (${code})`);
    if (starts > 20) process.exit(1);
    launch();
  });
}

await listen(runtime, '0.0.0.0');
const port = await listen(gateway, '127.0.0.1');
launch();
const [command, ...given] = process.argv.slice(2);
spawn(command, [...given, `http://127.0.0.1:${port}`], { stdio: 'inherit' }).on('exit', (code) => {
  over = true;
  spawnSync('docker', ['rm', '--force', name]);
  console.error(`environments: ${starts}`);
  process.exit(code ?? 1);
});
