// Runs the tests of workers/pdf-core-worker, unchanged, against a running pdf-tools: what they
// import from that worker is replaced by calls over HTTP. The tests here run along with them.
import { dirname, resolve } from 'node:path';

const here = import.meta.dirname;
const core = resolve(here, '../../../pdf-core-worker');

/** These look inside the TypeScript worker. protocol.test.ts covers the same from outside. */
const inside = ['admission.test.ts', 'disconnect.test.ts'];

export default {
  root: resolve(here, '../../..'),
  plugins: [
    {
      name: 'pdf-tools',
      enforce: 'pre',
      resolveId(source, importer) {
        if (!importer) return null;
        if (dirname(importer).startsWith(resolve(core, 'tests'))) {
          if (/^(\.\.\/)+(core|http)\//.test(source)) return resolve(here, 'client.ts');
        }
        // Packages come from the TypeScript worker, which has them installed.
        if (importer.startsWith(here) && /^[a-z@]/.test(source) && !source.startsWith('node:')) {
          return this.resolve(source, resolve(core, 'package.json'), { skipSelf: true });
        }
        return null;
      },
    },
  ],
  test: {
    include: ['pdf-core-worker/tests/**/*.test.ts', 'pdf-tools/tests/blackbox/*.test.ts'],
    exclude: inside.map((name) => `pdf-core-worker/tests/${name}`),
    // Left out: other scripts work now; no code is there to spy on, for which tests/forms.rs has
    // a test of its own; and looks.test.ts compares the looks without those that are outdated.
    testNamePattern: new RegExp(
      `^(?!.*(${[
        'still report characters the font cannot show',
        'measure an amount of text',
        'does not rescan the form',
        'multiline field appearances( >)? match pdf-lib',
        'multiline field appearances( >)? are drawn for fields',
      ].join('|')})).*$`,
    ),
    environment: 'node',
    testTimeout: 60_000,
    // The server takes two operations at once.
    fileParallelism: false,
  },
};
