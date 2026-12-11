<p align="center">
  <img src=".github/assets/icon.png" width="128" height="128" alt="soguem app icon">
</p>

<h1 align="center">soguem</h1>

<p align="center">
  A macOS home for your coding agents.<br>
  Run Claude Code and Antigravity sessions side by side with your meetings, wiki, calendar and Git,<br>
  and pick them up from your phone.
</p>

<p align="center">
  <b>English</b> · <a href="README.ko.md">한국어</a>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-15%2B-1c1c1c?logo=apple&logoColor=white" alt="macOS 15+">
  <img src="https://img.shields.io/badge/Apple%20silicon-arm64-1c1c1c" alt="Apple silicon">
  <img src="https://img.shields.io/badge/Bun-1.4-1c1c1c?logo=bun&logoColor=white" alt="Bun 1.4">
  <img src="https://img.shields.io/badge/Electron-45-1c1c1c?logo=electron&logoColor=white" alt="Electron 45">
  <img src="https://img.shields.io/badge/TypeScript-1c1c1c?logo=typescript&logoColor=white" alt="TypeScript">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshot-dark.png">
    <img src=".github/assets/screenshot.png" width="800" alt="soguem new session screen: a sidebar with tabs and running sessions, and a folder picker asking where to start">
  </picture>
</p>

## Why soguem

Agent sessions tend to scatter across terminal tabs, and the context they need (what was said in a meeting, what the wiki says, what is on the calendar) lives in other apps. soguem puts them in one window and keeps one local server as the owner of everything, so the Mac app, the phone and the CLI always see the same session.

## Features

- **Sessions.** Open Claude Code (`claude`) and Antigravity (`agy`) sessions in a folder, a repo or a fresh worktree. Sessions already running in your terminal show up too, and you can take them over.
- **Phone remote.** An iPhone and iPad PWA opens, continues and approves sessions over your tailnet (`tailscale serve`), with Web Push for anything waiting on you.
- **Meetings.** Records the call (microphone and system audio), transcribes it and labels speakers on the Mac, then has an agent write the summary note. Audio never leaves the machine.
- **Wiki and knowledge search.** Reads and searches a wiki vault and shows its link graph. The wiki, meetings and past sessions share one vector + full-text index that agents can query.
- **Calendar.** Shows ICS feeds by week and reminds you when a meeting starts.
- **Learning.** A tutor session builds a mastery path toward a goal and teaches it point by point, reads a PDF or a document beside you, and a question bank brings questions back on a spaced schedule.
- **Git.** Pick lines to commit, switch branches, read history, pull and push.
- **Tools beside the chat.** A built-in browser you share with the session, Android emulator and iOS Simulator screens, and Mac app control through the accessibility tree (attached apps only, asking first for apps you did not build).
- **Generated UI.** Sessions can answer with diagrams, charts, calculators and tables drawn inline.
- **Usage.** Plan limits and daily token counts for each agent in one tab.
- **Skill packs.** Bundled packs (design system, knowledge, meetings, calendar, generated UI, multi-agent sessions) load into app sessions. `soguem packs` links them into terminal agents as well.

## Architecture

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/architecture-dark.svg">
    <img src=".github/assets/architecture-light.svg" width="100%" alt="Architecture: the macOS app, phone PWA and soguem CLI connect to soguem-server, which runs modules on a session engine and knowledge index over a bundled PostgreSQL, launches Claude Code and Antigravity through drivers, and calls on-device models">
  </picture>
</p>

- **One server owns the state.** `soguem-server` is a Bun daemon that runs as a launchd agent and keeps everything in a bundled PostgreSQL with pgvector and pg_textsearch. It stays up when you quit the app, and the CLI wakes it when it is down.
- **Every UI is a client.** The Mac window subscribes to gateway topics (state, event, intent) over a local WebSocket. The PWA speaks the same protocol through a separate listener on port 47615 that is only published inside your tailnet, and the CLI calls the server over local HTTP.
- **Agents are behind drivers.** `drivers/claude` runs the `claude` CLI with stream-json over stdio, and `drivers/agy` runs `agy acp`. No code outside `drivers/` knows which agent it is talking to.
- **Features are modules.** Each tab is a module with a server half (`server/feature/<id>`) and a client half (`client/feature/<id>`), listed in [`shared/catalog.ts`](shared/catalog.ts).
- **Models run on the Mac.** llama.cpp for embeddings and reranking, mlx-whisper for transcription, sherpa-onnx for speaker diarization, and a Swift helper for meeting audio capture.

## Requirements

- An Apple silicon Mac on macOS 15 or later
- At least one agent CLI, installed and signed in: [Claude Code](https://claude.com/claude-code) or Antigravity (`agy`)
- The [GitHub CLI](https://cli.github.com), signed in with `gh auth login`. The install command below and the app's updater download releases with it
- To build from source: [Bun](https://bun.sh) 1.4, Node.js 24 and the Xcode Command Line Tools
- Optional: [Tailscale](https://tailscale.com) for the phone remote, and [Homebrew](https://brew.sh) so setup can install llama.cpp, uv and ffmpeg when you turn on knowledge search or transcription

## Install

Install the latest build from [GitHub Releases](https://github.com/ParkJin0318/soguem/releases/latest):

```sh
cd "$(mktemp -d)" &&
gh release download -R ParkJin0318/soguem -p 'soguem-*.zip' &&
ditto -x -k soguem-*.zip /Applications &&
open /Applications/soguem.app
```

You only do this once. After that, the app checks the same releases for updates. Release builds are self-signed and not notarized (see [Security and privacy](#security-and-privacy)).

On first launch, onboarding asks which agents and modules to turn on and sets up what they need. The app also links the CLI to `~/.local/bin/soguem`:

```sh
soguem doctor                 # check the server, proxy, CA and tools
soguem knowledge search "…"   # search the wiki, meetings and past sessions
soguem meeting list           # recorded meetings
soguem commands               # everything else
```

### Build from source

```sh
git clone https://github.com/ParkJin0318/soguem.git
cd soguem
npm install
(cd tools && bun install)

scripts/build-postgres.sh          # once: PostgreSQL + pgvector into ~/Library/Caches/soguem/postgres
scripts/make-signing-identity.sh   # optional: a stable local signature, so macOS keeps mic and audio permissions across reinstalls
scripts/install-app.sh             # build, sign and replace /Applications/soguem.app
```

Quit soguem before installing. The install scripts stop the server and copy the database to `~/soguem-backup` first (the last three copies are kept).

### Phone remote without the app

A Mac that cannot build the app (no Xcode) can run the server alone with `scripts/install-server.sh` and still use the phone PWA:

```sh
bun run build:pwa                               # once: the PWA files the server hands out
soguem server setup --module remote --confirm   # turn on the phone remote (the server restarts)
soguem remote serve --confirm                   # tailscale serve: https on this Mac -> 127.0.0.1:47615
soguem remote pair                              # a six-digit code, valid for 10 minutes
```

Open the printed `https://<mac>.<tailnet>.ts.net` on a phone signed in to the same tailnet login, enter the code and add the page to the home screen. `soguem remote status` shows the listener, serve address and allowed logins (the Mac's tailnet login unless you set others), and `soguem remote pair --reset --confirm` disconnects every phone. `remote serve` replaces whatever else is served on this Mac's port 443.

## Security and privacy

- **Agent permissions.** Claude Code sessions start with `--allow-dangerously-skip-permissions`, so the mode picker can offer Bypass Permissions the way the terminal does with that flag. soguem never switches it on by itself.
- **Undocumented Claude Code interfaces.** Besides the documented stream-json flags, the driver sets `CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS` and `CLAUDE_CODE_ARTIFACT` and sends `apply_flag_settings` control requests for effort, fast mode and ultracode ([`drivers/claude/`](drivers/claude/)). These are not public APIs, so a Claude Code update can change or break them.
- **Undocumented Antigravity interfaces.** Besides `agy acp` over stdio, the driver calls Antigravity's internal `exa.language_server_pb.LanguageServerService` on `127.0.0.1` for live step updates, denying a step with feedback, fork (`/fork`), rewind (`/rewind`), side questions (`/btw`), cancelling a step, renaming, plan quota and MCP server control. It starts `agy` with its own token in `ANTIGRAVITY_SERVER_CSRF_TOKEN` and finds the server's port in agy's log under `~/.gemini/antigravity-cli/log` ([`drivers/agy/language-server.ts`](drivers/agy/language-server.ts)). Fork, rewind and side questions work on temporary conversations, which the driver deletes afterwards, as it does a session the app opened but never prompted. To replay a session it opens agy's SQLite databases in `~/.gemini/antigravity-cli` read-only and decodes their protobuf records by field number ([`drivers/agy/conversation-db.ts`](drivers/agy/conversation-db.ts)). None of this is a public API, so an Antigravity update can change or break it.
- **Files outside the app.** soguem reads Claude Code transcripts in `~/.claude/projects` and Antigravity data in `~/.gemini/antigravity-cli` to list, resume and count sessions. It also writes to Claude Code's files in a few places: renaming a session appends a `custom-title` record to its transcript, prompts sent from the app are added to `~/.claude/history.jsonl` (long pastes to `~/.claude/paste-cache`) so terminal history sees them, and `/vim` and `/keybindings` edit the same settings files the CLI uses.
- **Phone remote.** The PWA listener binds to `127.0.0.1:47615`, and other devices reach it only through `tailscale serve`. A request needs a tailnet login you allowed and a pairing cookie, and tailnet requests are refused while Tailscale Funnel is on.
- **Code signing.** `scripts/make-signing-identity.sh` creates a self-signed `soguem-dev` certificate and adds it to your login keychain, trusted for code signing only. Release builds are signed with a self-signed `soguem-release` certificate, not an Apple Developer ID, and are not notarized, so `scripts/install-release.sh` clears the quarantine flag itself. The first install trusts whatever the repository publishes. After that, the updater accepts a build only when its checksum matches the release manifest and its signature matches the installed copy.
- **Updates.** The app and `scripts/install-release.sh` download releases with the GitHub CLI, so `gh` must be installed and signed in (`gh auth login`).
- **On-device models.** Knowledge search, transcription, document extraction and speaker labels download their models on first use (GGUF models from Hugging Face for llama.cpp, mlx-whisper, PaddleOCR-VL and sherpa-onnx). They are not part of this repository and each keeps its own license and terms, so check the model card before you redistribute one.

## Development

```sh
bun run typecheck && bun run test        # root packages
(cd tools && bun test && bun run typecheck)
bun run build                            # Mac UI
bun run build:pwa                        # phone PWA
```

To run from the repo, start the Vite dev server for `client` (port 5173) or `pwa` (port 5174) from [`.claude/launch.json`](.claude/launch.json), then `cd client/shell && bun run dev`. The shell starts the server from this checkout, and its data goes to `SOGUEM_HOME` or `~/Library/Application Support/soguem-ts`, apart from the installed app.

Screens have fixtures that need no server, for example `http://localhost:5173/#/kit/fixture/light` for the component gallery and `#/session/fixture/home` for the screen above.

[`tests/architecture.test.ts`](tests/architecture.test.ts) enforces the import layers and the module split. [`CLAUDE.md`](CLAUDE.md) lists the rules it checks.

Releases: pushing to the `release` branch runs [`desktop-release.yml`](.github/workflows/desktop-release.yml), which tests, signs and publishes a build and updates the `desktop-latest` channel the app checks for updates. `scripts/install-release.sh <owner/repo>` installs the latest published build.

## Repository layout

| Path | What it holds |
|---|---|
| `server/` | The daemon: `app/` boots it, `core/` is shared machinery, `feature/<id>/` one module each, `packs/` the skill packs |
| `drivers/` | The only code that knows a particular agent (`claude/`, `agy/`) |
| `client/app/` | Mac UI (React 19, Vite, Tailwind 4) |
| `client/shell/` | Electron main process: window, notifications, meeting widget, server connection |
| `client/pwa/` | iPhone and iPad PWA |
| `client/core/`, `client/feature/` | UI machinery and per-module screens, mirroring the server split; `client/core/designsystem/` is the component kit |
| `client/native/` | Swift meeting-audio helper |
| `shared/` | Protocols and pure logic used by every side |
| `tools/` | The `soguem` CLI and its MCP server |
| `addons/` | Private extension slots |
| `scripts/` | Build PostgreSQL, sign, package, install and release |

## License

[MIT](LICENSE). Bundled third-party files keep their own licenses: the Pretendard and Geist fonts are under the SIL Open Font License (next to each font file), and the code in [`client/core/session/generated-ui/vendor/`](client/core/session/generated-ui/vendor/NOTICE.md) lists its sources and licenses in `NOTICE.md`. A test fixture excerpted from Wikipedia is under CC BY-SA 4.0 ([`NOTICE.md`](server/core/data/integrations/wiki/resources/tests/fixtures/NOTICE.md)).

The packaged app carries the licenses of everything it bundles (Electron and Chromium, Bun, PostgreSQL, pgvector, pg_textsearch, npm packages and fonts) in `soguem.app/Contents/Resources/licenses/`, collected at packaging time by [`server/scripts/third-party-notices.ts`](server/scripts/third-party-notices.ts).

## Trademarks

soguem is an independent project. It is not affiliated with, endorsed by or sponsored by Anthropic or Google. Claude and Claude Code are trademarks of Anthropic, PBC, Antigravity is a Google product, and other names belong to their respective owners. soguem only launches the agent CLIs you installed and signed in to yourself, so your use of them stays under each provider's terms.
