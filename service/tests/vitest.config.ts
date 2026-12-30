import { dirname, resolve } from 'node:path';
import type { Plugin } from 'vitest/config';
import { defineConfig } from 'vitest/config';
import { SKIPPED } from './render/skipped.js';

const here = import.meta.dirname;
const root = resolve(here, '../..');
const core = resolve(root, 'workers/pdf-core-worker');
const operations = resolve(root, 'service/crates/pdf-tools/tests/blackbox');

const without = (names: string[]) => new RegExp(`^(?!.*(?:${names.join('|')}))`);

/**
 * Runs the tests of pdf-core-worker unchanged: what they import from that worker is replaced by
 * calls over HTTP. Packages come from the tests here.
 */
const overHttp: Plugin = {
  name: 'operations-over-http',
  enforce: 'pre',
  resolveId(source, importer) {
    if (!importer) return null;
    if (
      dirname(importer).startsWith(resolve(core, 'tests')) &&
      /^(\.\.\/)+(core|http)\//.test(source)
    ) {
      return resolve(operations, 'client.ts');
    }
    const outside = importer.startsWith(core) || importer.startsWith(operations);
    if (outside && /^[a-z@]/.test(source) && !source.startsWith('node:')) {
      return this.resolve(source, resolve(here, 'package.json'), { skipSelf: true });
    }
    return null;
  },
};

const common = { environment: 'node', testTimeout: 90_000, hookTimeout: 90_000 } as const;

export default defineConfig({
  test: {
    // Each file starts containers of its own, which should not wait for each other.
    fileParallelism: false,
    projects: [
      {
        root: here,
        test: { ...common, name: 'api', include: ['api/*.test.ts'] },
      },
      {
        root: here,
        resolve: { alias: { '@': resolve(root, 'console') } },
        test: { ...common, name: 'console', include: ['console/*.test.ts'] },
      },
      {
        root,
        plugins: [overHttp],
        test: {
          ...common,
          name: 'operations',
          include: [
            'workers/pdf-core-worker/tests/**/*.test.ts',
            'service/crates/pdf-tools/tests/blackbox/*.test.ts',
          ],
          // These look inside the TypeScript worker. protocol.test.ts covers the same from outside.
          exclude: ['admission', 'disconnect'].map(
            (name) => `workers/pdf-core-worker/tests/${name}.test.ts`,
          ),
          // Left out: other scripts work now; no code is there to spy on, for which forms.rs has a
          // test of its own; and looks.test.ts compares the looks without those that are outdated.
          testNamePattern: without([
            'still report characters the font cannot show',
            'measure an amount of text',
            'does not rescan the form',
            'multiline field appearances( >)? match pdf-lib',
            'multiline field appearances( >)? are drawn for fields',
          ]),
          globalSetup: [resolve(here, 'tools/servers.ts')],
        },
      },
      {
        // The HTTP tests of pdf-worker, unchanged but for the server that they start.
        root: resolve(root, 'workers/pdf-worker'),
        resolve: {
          alias: [
            {
              find: /^.*\/deploy\/docker\/http\.js$/,
              replacement: resolve(here, 'render/server.ts'),
            },
            { find: 'vitest', replacement: resolve(here, 'node_modules/vitest') },
          ],
        },
        test: {
          ...common,
          name: 'render',
          include: ['tests/typescript/http.test.ts'],
          testNamePattern: without(Object.keys(SKIPPED)),
        },
      },
    ],
  },
});
