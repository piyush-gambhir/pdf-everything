import { dirname, resolve } from 'node:path';
import type { Plugin } from 'vitest/config';
import { defineConfig } from 'vitest/config';

const here = import.meta.dirname;
const root = resolve(here, '../..');
const operations = resolve(here, 'operations');

/** The tests of the operations call functions of a library. Here these are requests over HTTP. */
const overHttp: Plugin = {
  name: 'operations-over-http',
  enforce: 'pre',
  resolveId(source, importer) {
    const inside = importer && dirname(importer).startsWith(operations);
    return inside && /^(\.\.\/)+(core|http)\//.test(source)
      ? resolve(operations, 'client.ts')
      : null;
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
        root: here,
        plugins: [overHttp],
        test: {
          ...common,
          name: 'operations',
          include: ['operations/**/*.test.ts'],
          // They looked at the TypeScript worker, or at faults of it.
          testNamePattern:
            /^(?!.*(?:still report characters the font cannot show|measure an amount of text|does not rescan the form|multiline field appearances( >)? (?:match pdf-lib|are drawn for fields)))/,
          globalSetup: [resolve(here, 'tools/servers.ts')],
        },
      },
      {
        root: here,
        test: { ...common, name: 'render', include: ['render/*.test.ts'] },
      },
    ],
  },
});
