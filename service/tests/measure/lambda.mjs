// Measures the Lambda image as Lambda runs it: one event at a time, and everything stopped between
// the answer and the next event.
//   HTML='<!doctype html><p>x' node service/tests/measure/lambda.mjs IMAGE [PROCESSORS] [MEGABYTES]
//
// "ahead" is how the program works: it starts the process for the next document before it answers,
// and that start is cut in two by the stop. "on demand" ends that process while everything is
// stopped, so that the next event has to start one.
import { execFileSync } from 'node:child_process';
import { createServer } from 'node:http';

const [image, processors = '1', memory = '512'] = process.argv.slice(2);
const name = `pdf-lambda-measure-${process.pid}`;
const docker = (...args) => execFileSync('docker', args, { encoding: 'utf8' }).trim();
const html =
  process.env.HTML ??
  `<!doctype html><h1>Invoice 1042</h1><table>${'<tr><td>Item<td>12.50'.repeat(25)}</table>`;
const event = JSON.stringify({
  version: '2.0',
  routeKey: '$default',
  rawPath: '/v1/render/html',
  rawQueryString: '',
  headers: { 'content-type': 'application/json' },
  requestContext: {
    http: {
      method: 'POST',
      path: '/v1/render/html',
      protocol: 'HTTP/1.1',
      sourceIp: '127.0.0.1',
      userAgent: 'x',
    },
    requestId: 'r',
    stage: '$default',
    timeEpoch: 0,
  },
  body: JSON.stringify({ html }),
  isBase64Encoded: false,
});

let give;
let answered;
const server = createServer((request, response) => {
  if (request.url.endsWith('/invocation/next')) {
    give = () => {
      response.writeHead(200, {
        'lambda-runtime-aws-request-id': 'r1',
        'lambda-runtime-deadline-ms': '4102444800000',
        'lambda-runtime-invoked-function-arn': 'arn',
      });
      response.end(event);
    };
    answered?.();
    return;
  }
  const parts = [];
  request.on('data', (part) => parts.push(part));
  request.on('end', () => {
    const { statusCode } = JSON.parse(Buffer.concat(parts));
    if (statusCode !== 200) throw new Error(`It answered ${statusCode}.`);
    response.writeHead(202).end();
  });
});
await new Promise((resolve) => server.listen(0, '0.0.0.0', resolve));
const ready = () => new Promise((resolve) => (answered = resolve));

const first = ready();
const began = performance.now();
docker(
  ...[
    'run',
    '--detach',
    '--name',
    name,
    '--read-only',
    '--user',
    '993:990',
    '--cpus',
    processors,
    '--memory',
    `${memory}m`,
  ],
  ...['--add-host', 'host.docker.internal:host-gateway'],
  ...['-e', `AWS_LAMBDA_RUNTIME_API=host.docker.internal:${server.address().port}`],
  ...['-e', 'ACCEPT_UNPROVEN_TEMPLATES=true'],
  ...['-e', 'AWS_LAMBDA_FUNCTION_NAME=f', '-e', 'AWS_LAMBDA_FUNCTION_VERSION=1'],
  ...['-e', `AWS_LAMBDA_FUNCTION_MEMORY_SIZE=${memory}`],
  ...['-e', 'AWS_LAMBDA_LOG_GROUP_NAME=g', '-e', 'AWS_LAMBDA_LOG_STREAM_NAME=s', image],
);
await first;
console.log(`start to ready: ${(performance.now() - began).toFixed(0)} ms, with docker run`);
const median = (list) => list.sort((a, b) => a - b)[list.length >> 1];
try {
  for (const way of ['ahead', 'on demand']) {
    const times = [];
    for (let i = 0; i < 25; i++) {
      docker('pause', name);
      if (way === 'on demand') {
        // It takes effect when everything goes on.
        docker(
          ...['run', '--rm', '--pid', `container:${name}`, 'alpine:3.25.1', 'sh', '-c'],
          'for p in /proc/[0-9]*; do grep -q worker[-]render $p/cmdline && kill -9 ${p#/proc/}; done; true',
        );
      }
      docker('unpause', name);
      if (way === 'on demand') await new Promise((resolve) => setTimeout(resolve, 5));
      const done = ready();
      const start = performance.now();
      give();
      await done;
      times.push(performance.now() - start);
    }
    console.log(
      `${way}: median ${median(times).toFixed(0)} ms, most ${Math.max(...times).toFixed(0)} ms`,
    );
  }
  const lines = docker('logs', name)
    .split('\n')
    .filter((line) => line.includes('"render"'));
  const waits = (kind) =>
    median(
      lines
        .map((line) => JSON.parse(line))
        .filter((line) => line.worker === kind && line.ms)
        .map((line) => line.ms.worker),
    );
  console.log(`wait for the process: ${waits('warm')} ms ahead, ${waits('launch')} ms on demand`);
} finally {
  docker('rm', '--force', name);
  server.close();
  server.closeAllConnections();
}
