import { fileURLToPath } from 'node:url';
import { SKIPPED } from './skipped.ts';

const here = (path: string) => fileURLToPath(new URL(path, import.meta.url));

export default {
  root: here('../../../pdf-worker/'),
  resolve: {
    alias: [{ find: /^.*\/deploy\/docker\/http\.js$/, replacement: here('./rust-server.ts') }],
  },
  test: {
    include: ['tests/typescript/http.test.ts'],
    testNamePattern: new RegExp(`^(?!.*(?:${Object.keys(SKIPPED).join('|')}))`),
  },
};
