/** Starts containers of the image under test, `PDF_IMAGE` or `pdf-everything:local`. */
import { execFile, spawnSync } from 'node:child_process';
import { chmodSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { userInfo } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';

export const image = process.env.PDF_IMAGE ?? 'pdf-everything:local';
const run = promisify(execFile);
/** More arguments for `docker run`, to test the same on a system with less (`lambda/check.sh`). */
const more = process.env.PDF_DOCKER_ARGS?.split(' ') ?? [];
/** What protects the workers there. */
export const sandbox = more.includes('SANDBOX=limits')
  ? { policy: 'limits', state: 'limits' }
  : { policy: 'required', state: 'locked' };

export async function docker(...args: string[]): Promise<string> {
  const { stdout } = await run('docker', args, { maxBuffer: 64 << 20 });
  return stdout.trim();
}

export interface Service {
  name: string;
  /** The addresses of the public API and of the two internal protocols. */
  api: string;
  render: string;
  tools: string;
  /** The directory of stored files. */
  storage: string;
  logs(): string;
  /** The open files of the process that listens. */
  openFiles(): Promise<string[]>;
  /** The names of all processes in the container. */
  processes(): Promise<string[]>;
  /** The most memory that the process that listens has held, in megabytes. */
  mostMemory(): Promise<number>;
  stop(): Promise<void>;
}

let count = 0;

/** Beside the tests: Docker in a virtual machine may not see the temporary directory of the system. */
function scratch(): string {
  const directory = join(import.meta.dirname, '.storage');
  mkdirSync(directory, { recursive: true });
  return directory;
}

export async function start(
  env: Record<string, string> = {},
  {
    memory = '2g',
    args = [] as string[],
    storage: given = undefined as string | undefined,
    seccomp = '',
  } = {},
): Promise<Service> {
  const name = `pdf-everything-test-${process.pid}-${count++}`;
  const storage = given ?? mkdtempSync(join(scratch(), 'storage-'));
  if (!given) chmodSync(storage, 0o777);
  const { uid, gid } = userInfo();
  // The documents of these tests are no proven templates.
  const all = { ACCEPT_UNPROVEN_TEMPLATES: 'true', ...env };
  const environment = Object.entries(all).flatMap(([key, value]) => ['--env', `${key}=${value}`]);
  await docker(
    ...['run', '--detach', '--name', name, '--read-only', '--cap-drop', 'ALL'],
    ...['--security-opt', 'no-new-privileges', '--memory', memory, '--cpus', '2'],
    ...['--user', `${uid}:${gid}`, '--volume', `${storage}:/app/storage`],
    ...['--publish', '127.0.0.1::3001', '--publish', '127.0.0.1::8010'],
    ...[
      '--publish',
      '127.0.0.1::8020',
      '--add-host',
      'host.docker.internal:host-gateway',
      ...environment,
      ...more,
      ...(seccomp ? ['--security-opt', `seccomp=${seccomp}`] : []),
      image,
      ...args,
    ],
  );
  const beside = (command: string) =>
    docker(
      ...['run', '--rm', '--pid', `container:${name}`, '--cap-add', 'SYS_PTRACE'],
      ...['alpine:3.25.1', 'sh', '-c', command],
    );
  const service: Service = {
    name,
    api: '',
    render: '',
    tools: '',
    storage,
    logs: () => {
      const { stdout, stderr } = spawnSync('docker', ['logs', name], { encoding: 'utf8' });
      return stdout + stderr;
    },
    openFiles: async () => (await beside('ls -l /proc/1/fd')).split('\n'),
    processes: async () =>
      (await beside('for p in /proc/[0-9]*; do tr "\\0" " " < $p/cmdline; echo; done'))
        .split('\n')
        .map((line) => /pdf-everything (\S+)/.exec(line)?.[1] ?? '')
        .filter(Boolean),
    mostMemory: async () => {
      const kilobytes = /VmHWM:\s+(\d+) kB/.exec(await beside('cat /proc/1/status'))?.[1];
      return Number(kilobytes) / 1024;
    },
    stop: async () => {
      await docker('rm', '--force', name);
      if (!given) rmSync(storage, { recursive: true, force: true });
    },
  };
  try {
    const address = async (port: number) =>
      `http://${(await docker('port', name, `${port}/tcp`)).split('\n')[0]}`;
    [service.api, service.render, service.tools] = (await Promise.all(
      [3001, 8010, 8020].map(address),
    )) as [string, string, string];
    for (let attempt = 0; ; attempt++) {
      const only = args[0] === 'serve' && args.length === 2 && args[1];
      const url =
        only === 'tools' || only === 'render'
          ? `${service[only]}/ready`
          : `${service.api}/api/ready`;
      const ready = await fetch(url, {
        signal: AbortSignal.timeout(15_000),
      }).then(
        (response) => response.ok,
        () => false,
      );
      if (ready) return service;
      const running = await docker('inspect', '--format', '{{.State.Running}}', name);
      if (attempt === 100 || running !== 'true') throw new Error('It is not ready.');
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  } catch (error) {
    const logs = service.logs();
    await service.stop();
    throw new Error(`${image} did not start: ${String(error)}\n${logs}`);
  }
}

export async function eventually(check: () => boolean | Promise<boolean>, what = 'It happens') {
  for (let attempt = 0; attempt < 200; attempt++) {
    if (await check()) return;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  throw new Error(`${what}: not within ten seconds.`);
}
