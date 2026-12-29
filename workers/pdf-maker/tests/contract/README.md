The tests of the Chromium worker, run against the Rust one: `vitest.config.ts` takes
`workers/pdf-worker/tests/typescript/http.test.ts` as it is and swaps the server that it starts
for the `pdf-maker` binary (`rust-server.ts`). `skipped.ts` lists the tests that look inside the
Chromium worker, which tests/http.rs covers from outside.

```bash
cargo build
pnpm --dir ../pdf-worker install --frozen-lockfile
pnpm --dir ../pdf-worker exec vitest run --config ../pdf-maker/tests/contract/vitest.config.ts
```
