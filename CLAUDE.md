# soguem

A macOS app (Electron) and a phone PWA for running Claude Code and Antigravity (agy) sessions, with meetings, wiki, calendar, Git and other tool tabs beside them. One local server (Bun + a bundled PostgreSQL) owns all state; the Mac window, the PWA and the `soguem` CLI are clients of it, so they never disagree about a session.

## Layout

- `server/` — the daemon. `app/` boots and wires it (`server/app/main.ts`), `core/` holds the shared machinery, `feature/<module>/` is one built-in module each, `packs/` are the skill packs handed to agents.
- Agent drivers live in their own repo and npm package, `@parkjin/agent-drivers` (github.com/ParkJin0318/agent-drivers), pinned to an exact version in `server/package.json`. They are the only code that knows a particular agent. The server imports the package entry alone; the agent protocol it owns (`protocol/*`) reaches the rest through the re-exports in `shared/session/`. To change a driver, change that repo, release, and bump the pin here (`npm link` it while working on both).
- The dependency points one way: the package never names soguem. What is ours goes in from `server/core/engine/agents.ts`: the app name (`setAppName`, which also names the agy plugin mark `.soguem-pack`), the gate hook command (`gateCommandFor`, handed to `wireSession` and `HeadlessRunner`), and where we implement the ledger's `hosted` rows (`tests/agent-coverage.test.ts`, which also fails if the installed package mentions soguem).
- `client/app/` — Mac UI (React + Vite). `client/shell/` — Electron main process. `client/pwa/` — phone PWA, talks to `server/feature/remote` (127.0.0.1:47615). `client/core/` and `client/feature/<module>/` mirror the server split. `client/native/` — Swift meeting-audio helper.
- `shared/` — protocols and pure logic used on both sides; its only packages are `zod` and the drivers' `protocol/*` and `locales/*`.
- `tools/` — the `soguem` CLI. A separate package with its own lockfile, outside the root workspaces.
- `addons/` — private extension slots, loaded only at the joints listed in `tests/support/layers.ts:13`.
- `scripts/` — build PostgreSQL, sign, package and install the `.app`.

## Rules the tests enforce

`tests/architecture.test.ts` fails on these. Fix the design the message points at instead of working around the check.

- Import layers (`tests/support/layers.ts`): `core` < `feature` < `app`/`shell`/`pwa`; features never import each other; `app`, `shell` and `pwa` never import each other; `server` and `client` never import each other; `shared` imports only `shared` (plus the drivers' protocol); the drivers package is imported only by name. `client/shell` sees only `shared` (UI code is another runtime). Inside `server/core`, `domain` < `data` < `engine` < the rest.
- `server/feature/` and `client/feature/` must match `BUILTIN_MODULE_IDS` (`shared/catalog.ts:4`) one to one. A new module needs a catalog entry, both folders and an installer in `server/app/modules.ts:29`.
- Agent tool names, wire formats and run-result envelopes stay inside the drivers; no code here branches on the agent's name or calls a definition's `connect` (only the drivers' `AgentSession` does). Never import `@anthropic-ai/claude-agent-sdk` or launch `claude -p`.
- Connection abilities are read only by the session controller (`server/core/session/live-session-controller.ts`, `features.ts`).
- The CLI touches the outside world only through `tools/src/app/client.ts`; everything else asks the server.
- UI uses the design-system kit (`client/core/designsystem/`): no native `<select>` (use `Select`, `client/core/designsystem/kit.tsx:429`), no StyleX or motion.

## Commands

- Check before committing: `bun run typecheck && bun run test`, then `cd tools && bun test && bun run typecheck` (root tests skip `tools/`).
- Build: `bun run build` (Mac UI), `bun run build:pwa` (PWA).
- First time: `scripts/build-postgres.sh` builds PostgreSQL (+ pgvector) into `~/Library/Caches/soguem/postgres`; the server and the database tests fail without it.
- Dev run: start `client` (5173) or `pwa` (5174) from `.claude/launch.json`, then `cd client/shell && bun run dev`. The shell starts the server from this repo (`client/shell/main.ts:47`).
- Data: repo runs use `SOGUEM_HOME`, else `~/Library/Application Support/soguem-ts` (`server/core/data/paths.ts:11`), kept apart from the installed app's `soguem` folder. `bun server/scripts/seed-dev-data.ts` copies the live data into the dev folder.
- Prompt goldens: `UPDATE_GOLDEN=1 bun test server/tests/prompts` (`server/tests/prompts/golden.test.ts:7`).
- Design tokens: after changing tokens run `bun server/scripts/design-tokens.ts`; `tests/design-pack.test.ts:12` compares its output.
- Swift helper: `client/native/test.sh`.
- Install on this Mac: `scripts/install-app.sh` (replaces `/Applications/soguem.app`). Release: push to the `release` branch (`.github/workflows/desktop-release.yml`).

## Conventions

- UI text and errors the app shows go through `t("English text")` (`shared/i18n.ts`). The English is the key; translations live in `shared/locales/<locale>/` (`shared.json` for `shared/`, `ui.json` for `client/`, `server.json` for `server/`), and `tests/i18n.test.ts` fails on a missing, unused or mismatched entry. The drivers package keeps its own catalog (`@parkjin/agent-drivers/locales/`), loaded beside ours; `shared/i18n.ts` hands them our `t` with `setTranslator`. One whole sentence per message with `{name}` and `{n, plural, ...}` placeholders; params carry numbers and user data, never words to translate. English is the default; the user picks the language in Settings > General.
- Under `server` and `shared` call `t()` at call time, never at module top level: the server's locale changes when settings are saved (`server/core/host/host.ts` `localeFn`). Client code may call it at top level; catalogs load before the app (`client/core/ui/locale-boot.ts`) and the page reloads on a language change (`client/core/ui/locale.ts`). A new language needs `LOCALES` and `INTL_TAGS` (`shared/i18n.ts`), its catalog folder and loaders (`shared/locales/ui.ts`, `shared/locales/server.ts`).
- Agent prompts, CLI output, logs and test names stay Korean. Tests run in Korean (`bunfig.toml` preload).
- UI work follows the `soguem-design:ui` skill (`server/packs/soguem-design/`).
