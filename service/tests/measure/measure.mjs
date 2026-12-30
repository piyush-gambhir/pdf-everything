// Measures the service against the three of v0.2.0 over the public API:
//   node service/tests/measure/measure.mjs NEW_IMAGE [results.json]
// Both get the same two processors and 2 GB in all, run one after the other, and have no way to the
// internet. The requests come from a container beside them.
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';

const [image = 'pdf-everything:local', out] = process.argv.slice(2);
const old = (name) => `ghcr.io/piyush-gambhir/pdf-everything-${name}:0.2.0`;
const node = 'node:26.15.1-bookworm-slim';
const id = `pdf-measure-${process.pid}`;
const docker = (args, input) =>
  execFileSync('docker', args, { encoding: 'utf8', input, maxBuffer: 1 << 26 }).trim();

const stacks = {
  'v0.2.0': [
    ['core', old('pdf-core-worker'), []],
    ['render', old('pdf-worker'), []],
    [
      'api',
      old('api'),
      [
        '-e',
        `PDF_CORE_WORKER_URL=http://${id}-core:8020`,
        '-e',
        `PDF_RENDER_WORKER_URL=http://${id}-render:8010`,
      ],
    ],
  ],
  // The documents are no proven templates: this measures the engine, not the way to a browser.
  service: [['api', image, ['-e', 'ACCEPT_UNPROVEN_TEMPLATES=true']]],
};
const client = readFileSync(new URL('./client.mjs', import.meta.url), 'utf8');
const results = {};
docker(['network', 'create', '--internal', id]);
try {
  for (const [stack, containers] of Object.entries(stacks)) {
    const names = containers.map(([role]) => `${id}-${role}`);
    try {
      // The three share what the one has: processors by a common set, memory is only counted.
      for (const [role, from, more] of containers) {
        docker([
          ...[
            'run',
            '--detach',
            '--name',
            `${id}-${role}`,
            '--network',
            id,
            '--cpuset-cpus',
            '0,1',
          ],
          ...['--memory', '2g', ...more, from],
        ]);
      }
      const ids = names.map((name) => docker(['inspect', '--format', '{{.Id}}', name]));
      const printed = docker(
        [
          ...['run', '--rm', '--interactive', '--network', id, '--cpuset-cpus', '2,3'],
          ...['--volume', '/sys/fs/cgroup:/cgroup:ro', '-e', `API=http://${id}-api:3001`],
          ...['-e', `GROUPS=${ids.join(',')}`, node, 'node', '--input-type=module', '-'],
        ],
        client,
      );
      results[stack] = JSON.parse(printed.split('\n').at(-1));
    } finally {
      docker(['rm', '--force', '--volumes', ...names]);
    }
  }
} finally {
  docker(['network', 'rm', id]);
}
const [before, after] = Object.values(results);
const rows = Object.keys(before).map((name) => [name, before[name], after[name]]);
for (const [name, a, b] of rows) console.log(`| ${name} | ${a} | ${b} |`);
if (out) writeFileSync(out, `${JSON.stringify(results, null, 2)}\n`);
