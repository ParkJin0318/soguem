# soguem

A macOS app (Tauri) and a phone PWA for running Claude Code and Antigravity (agy) sessions, with meetings, wiki, calendar, Git and other tool tabs beside them. One local server (Rust + a bundled PostgreSQL) owns all state; the Mac window, the PWA and the `soguem` CLI are clients of it, so they never disagree about a session.

## Layout

`rust/` is one Cargo workspace. Crate paths below are under `rust/crates/`.

- Server: `soguem-server/` boots and wires the daemon (`soguem-server/src/main.rs`), `server-*` hold the shared machinery, `feature-<module>/` is one built-in module each. `server/packs/` at the repo root are the skill packs handed to agents.
- Agent drivers live in their own repo, github.com/ParkJin0318/agent-drivers, pinned to a tag in `rust/Cargo.toml`. They are the only code that knows a particular agent. The server uses the `agent-drivers` crate alone; the agent protocol it owns (`agent-protocol`) reaches the rest through the re-exports in `shared-session`. To change a driver, change that repo, tag it, and move the pin here (while working on both, `[patch]` the pin to your checkout in `rust/.cargo/local.toml` and pass `--config .cargo/local.toml`).
- The dependency points one way: the drivers never name soguem. What is ours goes in from `server-engine/src/agents.rs`: the app name (`claim_app_name`, which also names the agy plugin mark `.soguem-pack`), the gate hook command (`gate_command_for`, handed to the session wiring and `headless_runner`), and where we implement the ledger's `hosted` rows (`soguem-server/tests/agent_coverage.rs`, which also fails if the drivers mention soguem).
- `soguem-ui/` — Mac UI (Dioxus). `soguem-shell/` — Tauri main process. `soguem-pwa/` — phone PWA, talks to `feature-remote` (127.0.0.1:47615). `ui-*` and `view-<module>/` mirror the server split. `meeting-audio/` — helper that records meeting audio and transcribes it with TinyASR.
- `shared-*` — protocols and pure logic used on both sides; their packages are the fixed list in `xtask/tests/support/layers.rs`.
- `soguem-cli/` and `soguem-tools/` — the `soguem` CLI and its MCP server.
- `*/src/addons.rs` — private extension slots, loaded only at the joints listed in `xtask/tests/architecture.rs:177`.
- `xtask/` — page builds, dev server, checks and evaluations. `rust/vendor/` — patched Dioxus crates and TinyASR (`rust/vendor/README.md`).
- `scripts/` at the repo root — build PostgreSQL, sign, package and install the `.app`.

## Rules the tests enforce

`cargo test -p xtask --test architecture` fails on these. Fix the design the message points at instead of working around the check.

- Dependency layers (`xtask/tests/support/layers.rs:79`): `core` < `feature` < `app`; features never depend on each other; `soguem-ui`, `soguem-shell` and `soguem-pwa` never depend on each other; server and client never depend on each other; `shared-*` depend only on `shared-*` (plus the drivers' protocol). `soguem-shell` sees only `shared-*` (UI code is another runtime). On the server, `server-data` < `server-engine` < the rest; in the UI, `ui-base` < `ui-kit` < `ui-session`. A new crate needs its place there.
- `feature-*` and `view-*` must match `BUILTIN_MODULE_IDS` (`shared-base/src/catalog.rs:15`) one to one. A new module needs a catalog entry, both crates, an installer in `soguem-server/src/modules.rs:78` and a view in `soguem-ui/src/views.rs:14`.
- Agent tool names, wire formats and run-result envelopes stay inside the drivers; no code here branches on the agent's name or calls a definition's `connect` (only the drivers' `AgentSession` does). Never launch `claude -p`.
- Connection abilities are read only by the session controller (`server-session/src/live_session_controller.rs`, `features.rs`).
- The CLI touches the outside world only through `soguem-tools/src/app/client.rs`; everything else asks the server.
- UI uses the design-system kit (`ui-kit/`): no native `select` (use `Select`, `ui-kit/src/kit/fields.rs:213`).

## Commands

Run cargo in `rust/`.

- Check before committing: `cargo fmt --check && cargo clippy --workspace --all-targets && cargo test --workspace`, with `--features xtask/agents,xtask/server` when a check or evaluation script changed.
- Build: `cargo xtask ui` (Mac UI), `cargo xtask pwa` (PWA), into `rust/dist/`. The first build needs the `wasm32-unknown-unknown` target and downloads its tools into `rust/.tools/`.
- First time: `scripts/build-postgres.sh` builds PostgreSQL (+ pgvector) into `~/Library/Caches/soguem/postgres`; the server and the database tests fail without it.
- Dev run: start `client` (5173) or `pwa` (5174) from `.claude/launch.json`, then `cargo build -p soguem-server -p meeting-audio && SOGUEM_UI_URL=http://localhost:5173 cargo run -p soguem-shell`. The shell starts the server built beside it (`soguem-shell/src/launch.rs:101`).
- Data: repo runs use `SOGUEM_HOME`, else `~/Library/Application Support/soguem-dev` (`server-data/src/paths.rs:18`), kept apart from the installed app's `soguem` folder. `cargo run -p xtask --features server -- seed-dev-data` copies the live data into the dev folder.
- Prompt goldens: `UPDATE_GOLDEN=1 cargo test -p server-session -p soguem-server --test prompts --test meeting_prompts --test onboarding_prompts` (`server-session/tests/prompts.rs`).
- Design tokens: after changing tokens run `cargo xtask design-tokens`; `xtask/tests/design_tokens.rs:8` compares its output.
- Install on this Mac: `scripts/install-app.sh` (replaces `/Applications/soguem.app`). Release: push to the `release` branch (`.github/workflows/desktop-release.yml`).

## Conventions

- UI text and errors the app shows go through `t!("English text")` (`shared-base/src/i18n.rs`). The English is the key; translations live in `shared-base/src/locales/<locale>/` (`shared.json` for `shared-*`, `ui.json` for the client, `server.json` for the server), and `shared-base/tests/messages.rs` fails on a missing, unused or mismatched entry. The drivers keep their own catalog (`agent_protocol::i18n`), loaded beside ours; `shared-base/src/i18n.rs` hands them our translator with `set_translator`. One whole sentence per message with `{name}` and `{n, plural, ...}` placeholders; params carry numbers and user data, never words to translate. English is the default; the user picks the language in Settings > General.
- In the server and `shared-*` call `t!` at call time, never in a `static`: the server's locale changes when settings are saved (`soguem-server/src/main.rs:104`). The page loads catalogs before the app (`ui-base/src/ui/locale_boot.rs`) and reloads on a language change (`ui-base/src/ui/locale.rs`). A new language needs a `Locale` with its `intl_tag` (`shared-base/src/i18n.rs:14`), its catalog folder and an entry in the loaders (`shared-base/src/locales.rs`).
- Agent prompts, CLI output, logs and test names stay Korean. Tests run in Korean.
- UI work follows the `soguem-design:ui` skill (`server/packs/soguem-design/`).
