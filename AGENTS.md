<!-- BEGIN:turborepo-agent-rules -->

# This is NOT the Turborepo you know

Turborepo configuration, task behavior, and CLI commands can vary between installed versions and may differ from your training data. Resolve the `turbo` package from this file's directory or relevant workspace; in monorepos, it may not be visible from the repository root. For example, run `node -p "require.resolve('turbo/package.json')"` from a workspace that depends on `turbo`.

Read `docs/README.md` inside that installed package first, then read the relevant pages from its `docs/` directory before changing Turborepo configuration or commands. Heed deprecation notices. These bundled docs match the installed package version and are available without network access.

This block is written and re-added by `turbo` before repository-scoped commands when an AI agent is detected. In the Turborepo source repository, its template is defined in `crates/turborepo-cli/src/cli/agent_guidance.rs`. Removing the managed block while updates are enabled means a later qualifying invocation will add it again. Set `"agentGuidance": false` in the root `turbo.json` or `turbo.jsonc` to opt out; this does not remove an existing block. Keep the block committed with your work to avoid an uncommitted change on the next agent invocation.
<!-- END:turborepo-agent-rules -->

## Project Operations & Gotchas

- **Default branch:** `main`.
- **Hosting:** **static Cloudflare Workers only** (**no API is hosted**; do not deploy `service/` or `backend/`):
  - Marketing site (`web/`): `projects.piyushgambhir.com/pdf-everything`
  - PDF tools console (`console/`): `projects.piyushgambhir.com/pdf-everything/console` (must stage to `.cloudflare/assets/pdf-everything/console` with `NEXT_PUBLIC_BASE_PATH=/pdf-everything/console`)
- **Manual deploy only:** Merging to `main` does **NOT** auto-deploy. From `web/` or `console/`:
  ```bash
  CLOUDFLARE_ACCOUNT_ID=<piyushgambhir-account-id> pnpm run deploy
  ```
  - Always include **`run`** (`pnpm run deploy`, NOT `pnpm deploy`).
  - Run `wrangler whoami` and pick the `piyushgambhir` account (multiple accounts exist for other businesses).
- **Shared hub safety:** Other workers on `projects.piyushgambhir.com` outside this repo's `wrangler.jsonc` files are NOT part of this repo — **never delete or modify them**.
- **Service:** `service/` is the released product; read `service/README.md` before changing it. The public API must keep answering as `service/tests/contract/v0.2.0.json` records; list a deliberate difference in `differs.mjs` beside it.
- **Docker (Node images):** Always pass `--frozen-lockfile` on every `pnpm install` and remove legacy `pnpm deploy` (re-resolves ranges); copy the built `dist/` + `node_modules/` into a minimal non-root runtime stage (e.g. `RUN pnpm install --frozen-lockfile`, `RUN pnpm --filter @pdf-everything/backend build`, `RUN pnpm install --frozen-lockfile --prod` in a separate `deps` stage, or `turbo prune` when a lockfile is present). Do not run `docker build` to test edits when no lockfile is present.
- **Git & SSH signing:** Never bypass signing or hooks (`--no-gpg-sign`, `--no-verify`, `commit.gpgsign=false`). If SSH signing fails (`No private key found`), tell the user to run `SSH_AUTH_SOCK=/run/user/$(id -u)/openssh_agent ssh-add`.
