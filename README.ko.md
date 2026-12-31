<p align="center">
  <img src=".github/assets/icon.png" width="128" height="128" alt="soguem 앱 아이콘">
</p>

<h1 align="center">soguem</h1>

<p align="center">
  코딩 에이전트를 위한 macOS 앱.<br>
  Claude Code·Antigravity 세션을 미팅·위키·캘린더·Git 옆에서 돌리고,<br>
  폰에서 이어받는다.
</p>

<p align="center">
  <a href="README.md">English</a> · <b>한국어</b>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-15%2B-1c1c1c?logo=apple&logoColor=white" alt="macOS 15+">
  <img src="https://img.shields.io/badge/Apple%20silicon-arm64-1c1c1c" alt="Apple silicon">
  <img src="https://img.shields.io/badge/Rust-1.100-1c1c1c?logo=rust&logoColor=white" alt="Rust 1.100">
  <img src="https://img.shields.io/badge/Tauri-2-1c1c1c?logo=tauri&logoColor=white" alt="Tauri 2">
  <img src="https://img.shields.io/badge/Dioxus-0.7-1c1c1c" alt="Dioxus 0.7">
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/screenshot-dark.png">
    <img src=".github/assets/screenshot.png" width="800" alt="soguem 새 세션 화면: 탭과 실행 중인 세션이 있는 사이드바, 어디에서 시작할지 묻는 폴더 고르기">
  </picture>
</p>

## 왜 soguem 인가

에이전트 세션은 터미널 탭 여기저기에 흩어지기 쉽고, 세션에 필요한 맥락(미팅에서 나온 말, 위키에 적힌 것, 캘린더 일정)은 다른 앱에 있다. soguem 은 이것들을 한 창에 모으고 로컬 서버 하나가 모든 상태를 갖게 해서, 맥 앱·폰·CLI 가 늘 같은 세션을 본다.

## 기능

- **세션.** Claude Code(`claude`)·Antigravity(`agy`) 세션을 폴더·레포·새 worktree 에서 연다. 터미널에서 이미 돌고 있는 세션도 목록에 뜨고 이어받을 수 있다.
- **폰 원격.** 아이폰·아이패드 PWA 로 세션을 열고 이어 가고 승인한다. tailnet 안(`tailscale serve`)에서만 열리고, 손이 필요한 일은 Web Push 로 알린다.
- **미팅.** 통화(마이크와 시스템 오디오)를 녹음해 맥에서 전사하고 화자를 나눈 뒤, 에이전트가 요약 노트를 쓴다. 오디오는 기기 밖으로 나가지 않는다.
- **위키와 지식 검색.** 위키 vault 를 읽고 찾고 링크 그래프로 본다. 위키·미팅·지난 세션이 벡터 + 전문 검색 색인 하나를 같이 쓰고, 에이전트도 이 색인으로 찾는다.
- **캘린더.** ICS 피드의 일정을 주 단위로 보고 미팅 시작을 알린다.
- **Git.** 줄 단위로 골라 커밋하고 브랜치·기록·가져오기·푸시를 다룬다.
- **대화 옆의 도구.** 세션과 같이 보는 내장 브라우저, Android 에뮬레이터·iOS 시뮬레이터 화면, 손쉬운 사용 정보로 맥 앱 조작(세션에 붙인 앱만, 직접 만든 앱이 아니면 조작마다 묻는다).
- **생성 UI.** 세션이 다이어그램·차트·계산기·표를 대화 안에 그려 답한다.
- **사용량.** 에이전트별 요금제 한도와 날짜별 토큰을 한 탭에서 본다.
- **스킬 팩.** 디자인 시스템·지식·미팅·캘린더·생성 UI·멀티 에이전트 세션 팩이 앱 세션에 실린다. `soguem packs` 로 터미널 에이전트에도 링크한다.

## 구조

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/architecture-dark.svg">
    <img src=".github/assets/architecture-light.svg" width="100%" alt="구조도: macOS 앱·폰 PWA·soguem CLI 가 soguem-server 에 붙고, 서버는 번들 PostgreSQL 위의 세션 엔진·지식 색인으로 모듈을 돌리며, 드라이버로 Claude Code·Antigravity 를 띄우고 맥 안의 모델을 부른다">
  </picture>
</p>

- **상태는 서버 하나가 갖는다.** `soguem-server` 는 launchd 에이전트로 뜨는 Rust 데몬이고, 모든 것을 번들 PostgreSQL(pgvector·pg_textsearch)에 둔다. 앱을 꺼도 남고, 내려가 있으면 CLI 가 깨운다.
- **화면은 모두 클라이언트다.** 맥 창은 로컬 WebSocket 으로 gateway 의 토픽(state·event·intent)을 구독한다. PWA 는 같은 프로토콜을 47615 포트의 별도 리스너로 쓰고 이 리스너는 tailnet 안에만 열린다. CLI 는 로컬 HTTP 로 서버를 부른다.
- **에이전트는 드라이버 뒤에 있다.** 드라이버는 따로 떨어진 레포 [`agent-drivers`](https://github.com/ParkJin0318/agent-drivers) 에 있다. 그 안의 `agent-claude` 는 `claude` CLI 를 stdio 위 stream-json 으로, `agent-agy` 는 `agy acp` 를 띄운다. 이 레포의 코드는 상대가 어느 에이전트인지 모른다.
- **기능은 모듈이다.** 탭 하나가 모듈 하나이고 서버쪽(`feature-<id>`)과 화면쪽(`view-<id>`)이 짝을 이룬다. 목록은 [`shared-base/src/catalog.rs`](rust/crates/shared-base/src/catalog.rs).
- **모델은 맥에서 돈다.** 임베딩·재순위는 llama.cpp, 화자 분리는 sherpa-onnx 가 맡고, 미팅 오디오 캡처와 전사(TinyASR)는 Rust 헬퍼가 맡는다.

## 요구 사항

- macOS 15 이상의 Apple silicon 맥
- 에이전트 CLI 하나 이상(설치하고 로그인한 것): [Claude Code](https://claude.com/claude-code) 또는 Antigravity(`agy`)
- [GitHub CLI](https://cli.github.com)(`gh auth login` 으로 로그인한 것). 아래 설치 명령과 앱의 업데이터가 이것으로 릴리스를 받는다
- 소스 빌드: [Rust](https://rustup.rs) 1.100, Xcode Command Line Tools. 화면을 처음 빌드할 때 wasm-bindgen·wasm-opt·Tailwind 를 `rust/.tools/` 에 받는다
- 선택: 폰 원격에는 [Tailscale](https://tailscale.com), 지식 검색·전사를 켤 때 llama.cpp·uv·ffmpeg 를 설치하는 데 [Homebrew](https://brew.sh)

## 설치

[GitHub Releases](https://github.com/ParkJin0318/soguem/releases/latest) 의 최신 빌드를 설치한다.

```sh
cd "$(mktemp -d)" &&
gh release download -R ParkJin0318/soguem -p 'soguem-*.zip' &&
ditto -x -k soguem-*.zip /Applications &&
open /Applications/soguem.app
```

한 번만 하면 된다. 그 뒤로는 앱이 같은 릴리스에서 업데이트를 확인한다. 릴리스 빌드는 자체 서명이고 공증을 받지 않았다([보안과 개인정보](#보안과-개인정보) 참고).

처음 열면 온보딩이 켤 에이전트와 모듈을 묻고 필요한 것을 설치한다. 앱은 CLI 를 `~/.local/bin/soguem` 에 링크한다.

```sh
soguem doctor                 # 서버·프록시·CA·도구 진단
soguem knowledge search "…"   # 위키·미팅·지난 세션 검색
soguem meeting list           # 녹음한 미팅
soguem commands               # 나머지 전부
```

### 소스에서 빌드하기

```sh
git clone https://github.com/ParkJin0318/soguem.git
cd soguem
rustup target add wasm32-unknown-unknown

scripts/build-postgres.sh          # 한 번: PostgreSQL + pgvector 를 ~/Library/Caches/soguem/postgres 에 짓는다
scripts/make-signing-identity.sh   # 선택: 로컬 서명 신원. 재설치해도 마이크·오디오 권한이 유지된다
scripts/install-app.sh             # 빌드·서명하고 /Applications/soguem.app 을 교체한다
```

설치 전에 soguem 을 종료한다. 설치 스크립트는 서버를 내리고 DB 를 `~/soguem-backup` 에 먼저 복사한다(최근 3개만 남긴다).

### 앱 없이 폰 원격 쓰기

앱을 빌드할 수 없는 맥(Xcode 없음)은 `scripts/install-server.sh` 로 서버만 세워도 폰 PWA 를 쓸 수 있다.

```sh
(cd rust && cargo xtask pwa)                    # 한 번: 서버가 내주는 PWA 파일
soguem server setup --module remote --confirm   # 폰 원격 모듈 켜기(서버가 다시 뜬다)
soguem remote serve --confirm                   # tailscale serve: 이 맥의 https -> 127.0.0.1:47615
soguem remote pair                              # 여섯 자리 연결 코드, 10분 뒤 만료
```

같은 tailnet 로그인의 폰에서 출력된 `https://<맥>.<tailnet>.ts.net` 을 열고 코드를 넣은 뒤 홈 화면에 추가한다. `soguem remote status` 는 리스너·serve 주소·허용 로그인(따로 정하지 않으면 이 맥의 tailnet 로그인)을 보이고, `soguem remote pair --reset --confirm` 은 연결한 폰을 모두 끊는다. `remote serve` 는 이 맥의 443 에 걸린 다른 serve 설정을 덮는다.

## 보안과 개인정보

- **에이전트 권한.** Claude Code 세션은 `--allow-dangerously-skip-permissions` 를 붙여 띄운다. 그래서 터미널에서 그 플래그를 줄 때처럼 모드 고르기에 권한 건너뛰기(Bypass Permissions)가 보인다. soguem 이 스스로 켜지는 않는다.
- **문서에 없는 Claude Code 인터페이스.** 드라이버는 문서에 있는 stream-json 플래그 말고도 `CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS`·`CLAUDE_CODE_ARTIFACT` 를 켜고, effort·fast mode·ultracode 를 `apply_flag_settings` 제어 요청으로 바꾼다([`agent-claude`](https://github.com/ParkJin0318/agent-drivers/tree/main/rust/crates/agent-claude)). 공개 API 가 아니라서 Claude Code 업데이트로 바뀌거나 깨질 수 있다.
- **문서에 없는 Antigravity 인터페이스.** 드라이버는 stdio 로 붙는 `agy acp` 말고도 `127.0.0.1` 의 Antigravity 내부 서비스 `exa.language_server_pb.LanguageServerService` 를 직접 부른다. 단계 진행 받기, 피드백을 붙인 단계 거절, 갈라 열기(`/fork`), 되감기(`/rewind`), 곁가지 질문(`/btw`), 단계 취소, 이름 바꾸기, 요금제 한도, MCP 서버 제어가 이 길로 간다. `agy` 를 띄울 때 `ANTIGRAVITY_SERVER_CSRF_TOKEN` 에 드라이버가 만든 토큰을 넣고, 서버의 포트는 `~/.gemini/antigravity-cli/log` 의 agy 로그에서 찾는다([`language_server.rs`](https://github.com/ParkJin0318/agent-drivers/blob/main/rust/crates/agent-agy/src/language_server.rs)). 갈라 열기·되감기·곁가지 질문은 임시 대화를 만들어 쓰고 끝나면 지운다. 앱이 열었지만 프롬프트를 한 번도 보내지 않은 세션도 지운다. 세션을 다시 그릴 때는 `~/.gemini/antigravity-cli` 의 SQLite 데이터베이스를 읽기 전용으로 열고 그 안의 protobuf 기록을 필드 번호로 푼다([`conversation_db.rs`](https://github.com/ParkJin0318/agent-drivers/blob/main/rust/crates/agent-agy/src/conversation_db.rs)). 모두 공개 API 가 아니라서 Antigravity 업데이트로 바뀌거나 깨질 수 있다.
- **앱 밖의 파일.** 세션 목록·이어 열기·사용량을 위해 `~/.claude/projects` 의 Claude Code transcript 와 `~/.gemini/antigravity-cli` 의 Antigravity 데이터를 읽는다. Claude Code 의 파일에 쓰는 곳도 있다. 세션 이름을 바꾸면 그 transcript 에 `custom-title` 줄을 덧붙이고, 앱에서 보낸 프롬프트는 터미널 기록에도 보이도록 `~/.claude/history.jsonl` 에 더하며(긴 붙여넣기는 `~/.claude/paste-cache`), `/vim`·`/keybindings` 는 CLI 와 같은 설정 파일을 고친다.
- **폰 원격.** PWA 리스너는 `127.0.0.1:47615` 에만 붙고, 다른 기기는 `tailscale serve` 로만 닿는다. 허용한 tailnet 로그인과 페어링 쿠키가 있어야 들어오고, Tailscale Funnel 이 켜져 있으면 tailnet 으로 들어온 요청을 막는다.
- **코드 서명.** `scripts/make-signing-identity.sh` 는 자체 서명 인증서 `soguem-dev` 를 만들어 login 키체인에 코드 서명 용도로만 신뢰 등록한다. 릴리스 빌드는 Apple Developer ID 가 아닌 자체 서명 인증서 `soguem-release` 로 서명하고 공증(notarization)을 받지 않아서, `scripts/install-release.sh` 가 quarantine 표식을 직접 지운다. 첫 설치는 레포가 게시한 빌드를 그대로 믿는다. 그 뒤로 업데이터는 체크섬이 릴리스 명세와 맞고 서명이 설치본과 같은 빌드만 받는다.
- **업데이트.** 앱과 `scripts/install-release.sh` 는 GitHub CLI 로 릴리스를 받는다. `gh` 를 설치하고 로그인(`gh auth login`)해 두어야 한다.
- **기기 안 모델.** 지식 검색·전사·문서 추출·화자 구분은 처음 쓸 때 모델을 받는다(llama.cpp 용 Hugging Face GGUF 모델, TinyASR, PaddleOCR-VL, sherpa-onnx). 이 레포에 들어 있지 않고 모델마다 라이선스와 약관이 따로 있으니, 재배포하려면 모델 카드를 먼저 확인한다.

## 개발

```sh
cd rust
cargo fmt --check && cargo clippy --workspace --all-targets
cargo test --workspace                   # 테스트 하나는 node 나 bun 이 있어야 한다
cargo xtask ui                           # 맥 화면
cargo xtask pwa                          # 폰 PWA
```

레포에서 돌리려면 [`.claude/launch.json`](.claude/launch.json) 의 `client`(5173) 또는 `pwa`(5174) 개발 서버를 띄우고 `rust/` 에서 `cargo build -p soguem-server -p meeting-audio && SOGUEM_UI_URL=http://localhost:5173 cargo run -p soguem-shell` 을 실행한다. shell 은 이 체크아웃에서 빌드한 서버를 띄우고, 데이터는 `SOGUEM_HOME` 또는 `~/Library/Application Support/soguem-dev` 에 둬서 설치된 앱과 섞이지 않는다.

화면마다 서버 없이 보는 fixture 가 있다. 부품 모음은 `http://localhost:5173/#/kit/fixture/light`, 위 스크린샷은 `#/session/fixture/home` 이다.

[`xtask/tests/architecture.rs`](rust/crates/xtask/tests/architecture.rs) 가 의존 층과 모듈 짝을 검사한다. 검사하는 규칙은 [`CLAUDE.md`](CLAUDE.md) 에 있다.

릴리스: `release` 브랜치에 push 하면 [`desktop-release.yml`](.github/workflows/desktop-release.yml) 이 검사·서명·게시하고, 앱이 업데이트를 확인하는 `desktop-latest` 채널을 갱신한다. 게시된 최신 빌드는 `scripts/install-release.sh <owner/repo>` 로 설치한다.

## 레포 구성

| 경로 | 담는 것 |
|---|---|
| `rust/crates/soguem-server/`, `server-*`, `feature-<id>/` | 데몬. `soguem-server` 기동, `server-*` 공용 기계, `feature-<id>/` 모듈 하나씩 |
| `server/packs/` | 스킬 팩 |
| `rust/crates/soguem-ui/` | 맥 화면(Dioxus 0.7, Tailwind 4) |
| `rust/crates/soguem-shell/` | Tauri 메인 프로세스: 창·알림·미팅 위젯·서버 연결 |
| `rust/crates/soguem-pwa/` | 아이폰·아이패드 PWA |
| `rust/crates/ui-*`, `view-<id>/` | 화면 기계와 모듈별 화면, 서버 구성과 같은 짝. 부품은 `ui-kit/` |
| `rust/crates/meeting-audio/` | 미팅 오디오 Rust 헬퍼 |
| `rust/crates/shared-*` | 모든 쪽이 같이 쓰는 프로토콜과 순수 로직 |
| `rust/crates/soguem-cli/`, `soguem-tools/` | `soguem` CLI 와 MCP 서버 |
| `rust/crates/*/src/addons.rs` | 비공개 확장 자리 |
| `rust/crates/xtask/` | 화면 빌드·개발 서버·디자인 토큰·고지·구조 테스트 |
| `rust/vendor/` | [고친](rust/vendor/README.md) Dioxus 크레이트 셋 |
| `scripts/` | PostgreSQL 빌드·서명·패키징·설치·릴리스 |

## 라이선스

[MIT](LICENSE). 함께 실린 바깥 파일은 각자의 라이선스를 따른다. Pretendard·Geist 폰트는 SIL Open Font License(폰트 파일 옆)이고, [`generated_ui/vendor/`](rust/crates/ui-session/src/generated_ui/vendor/NOTICE.md) 의 코드는 `NOTICE.md` 에 출처와 라이선스를 적어 두었다. [`rust/vendor/`](rust/vendor/README.md) 의 고친 Dioxus 크레이트와 TinyASR 는 Apache-2.0 으로 쓴다. Wikipedia 에서 발췌한 테스트 fixture 는 CC BY-SA 4.0 을 따른다([`NOTICE.md`](rust/crates/server-data/resources/wiki/tests/fixtures/NOTICE.md)).

패키징한 앱은 함께 실은 것(Rust 크레이트와 표준 라이브러리, PostgreSQL, pgvector, pg_textsearch, 폰트)의 라이선스를 `soguem.app/Contents/Resources/licenses/` 에 담는다. 패키징할 때 [`cargo xtask notices`](rust/crates/xtask/src/notices.rs) 가 모은다.

## 상표

soguem 은 독립 프로젝트이고 Anthropic·Google 과 제휴하거나 그 보증·후원을 받지 않는다. Claude 와 Claude Code 는 Anthropic, PBC 의 상표이고 Antigravity 는 Google 의 제품이며, 그 밖의 이름은 각 소유자의 것이다. soguem 은 사용자가 직접 설치하고 로그인한 에이전트 CLI 를 띄울 뿐이라 그 사용에는 각 제공자의 약관이 그대로 적용된다.
