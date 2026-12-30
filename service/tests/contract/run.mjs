// Starts the image under test (PDF_IMAGE) and compares it with v0.2.0:
//   node service/tests/contract/run.mjs
import { spawnSync } from 'node:child_process';

const image = process.env.PDF_IMAGE ?? 'pdf-everything:local';
const name = `pdf-everything-contract-${process.pid}`;
const more = process.env.PDF_DOCKER_ARGS?.split(' ') ?? [];
const docker = (...args) => {
  const { status, stdout, stderr } = spawnSync('docker', args, { encoding: 'utf8' });
  if (status !== 0) throw new Error(stderr);
  return stdout.trim();
};

docker(
  ...['run', '--detach', '--name', name, '--read-only', '--cap-drop', 'ALL', '--memory', '2g'],
  ...['--env', 'ACCEPT_UNPROVEN_TEMPLATES=true'],
  ...['--publish', '127.0.0.1::3001', ...more, image],
);
let status = 1;
try {
  const origin = `http://${docker('port', name, '3001/tcp').split('\n')[0]}`;
  for (let attempt = 0; attempt < 100; attempt++) {
    const ready = await fetch(`${origin}/api/ready`).then(
      (response) => response.ok,
      () => false,
    );
    if (ready) break;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  const script = new URL('./contract.mjs', import.meta.url).pathname;
  ({ status } = spawnSync(process.execPath, [script, 'check', origin], { stdio: 'inherit' }));
} finally {
  docker('rm', '--force', '--volumes', name);
}
process.exit(status ?? 1);
