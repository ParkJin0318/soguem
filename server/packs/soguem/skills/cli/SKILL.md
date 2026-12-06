---
name: cli
description: >-
  `soguem` CLI 자체를 다룬다 — 서버·프록시·CA·도구 진단(doctor), 커맨드 찾기(commands), soguem 서버의 상태(server),
  폰 원격 PWA 의 serve·연결 코드(remote), 터미널 claude 에 싣는 팩 링크(packs), 앱 설정의 말투 스킬(voice). "soguem 가 안 돼", "self signed certificate",
  "어떤 커맨드가 있어", "서버 떠 있어?", "터미널에 soguem 스킬이 안 보여", "폰 연결 코드" 같은 요청이 오면 사용한다. 출력·쓰기·종료 코드 규약도 여기 있다.
allowed-tools: >-
  Bash(soguem doctor:*) Bash(soguem voice:*) Bash(soguem commands:*) Bash(soguem permissions:*)
  Bash(soguem server status:*) Bash(soguem remote status:*) Bash(soguem packs status:*)
  Read
---

# soguem CLI 공통

`soguem` 는 soguem 서버의 연산을 부르는 CLI 다 — vault 의 쓰기 도구와 앱의 데이터 모두 서버가 부르고 CLI 는 플래그를 인자로 바꿔 넘긴 뒤 답을 그린다. 서버는 앱을 꺼도 남고 내려가 있으면 CLI 가 깨운다. 도메인마다 스킬이 따로 있다: 앱 데이터는 `soguem-calendar:cli`·`soguem-meeting:cli`, 지식 검색·vault 도구는 `soguem-knowledge:cli`.

## 규약 (모든 커맨드에 같다)

- **정확한 인자는 `soguem <네임스페이스> <커맨드> --help`** 가 정본이다. 전체 목록은 `soguem commands`, 기계 판독은 `soguem commands --format json`(플래그의 선택지·별칭·필수 여부까지).
- 출력 기본은 **compact**(표·마크다운). `--format json` 은 기계용, `--format md` 는 붙여넣기용이다. `--fields a,b.c` 로 json 필드를 줄이고 `-n` 으로 개수를 줄인다.
- 긴 출력은 파일로 저장되고 경로와 읽는 법만 나온다. 일부러 파일로 받으려면 `--spool-threshold 1`, 그대로 받으려면 `--no-spool`.
- **되돌릴 수 없는 커맨드(삭제·서버 내리기)는 `--confirm` 없이는 dry-run** 이다. 사용자가 시키지 않은 쓰기는 하지 않는다.
- 실패하면 stderr 의 `hint:` 가 다음 행동이다.

## 커맨드

| 커맨드 | 용도 |
|---|---|
| `soguem doctor [env]` | 서버의 프록시·CA·도구 진단(바깥을 부르는 것이 서버라 서버 환경을 본다, 맨 앞 `server` 줄이 어느 서버인지). `env` 그룹은 CLI 와 서버의 판(`protocol`), 셸에만 건 env(`env.shell`), 서버가 못 찾는 도구(`tools`)도 본다. 실패 항목이 있으면 종료 코드 1, 서버에 닿지 못하면 4 |
| `soguem voice` | 앱 설정의 말투 스킬과 그 폴더. 위키 쪽(`soguem-knowledge:page-write`)이 이 스킬을 부른다. 비었으면 `skill` 이 null 이고 말투 단계를 건너뛴다 |
| `soguem permissions` | 읽기 커맨드의 Claude Code 허용 규칙 생성 |
| `soguem server status` | soguem 서버(앱을 꺼도 남는 launchd 에이전트)가 도는지, CLI 가 붙는지, 앱이 붙어 있는지 |
| `soguem server start` · `stop --confirm` · `restart --confirm` | 서버 띄우기 · 내리기 · 다시 띄우기. 내리기와 다시 띄우기는 도는 세션을 끊는다 — 사람이 시킬 때만 |
| `soguem server setup [--vault <폴더>] [--module wiki] [--models] [--wait] --confirm` | 앱이 없는 맥의 서버 설정과 지식 검색 모델 설치 — 사람이 시킬 때만. 앱이 있는 맥은 앱의 설정 화면에서 한다 |
| `soguem remote status` · `serve --confirm` · `pair [--reset --confirm]` | 폰 원격(PWA): 리스너·Tailscale·serve 주소·허용 로그인 보기 · `tailscale serve` 로 https 주소 걸기(443 의 다른 serve 를 덮는다) · 10분짜리 연결 코드 만들기(`--reset` 은 연결한 폰을 모두 끊는다). serve 와 reset 은 사람이 시킬 때만. 모듈이 꺼져 있으면 `soguem server setup --module remote --confirm` |
| `soguem packs status` · `soguem packs link` | 앱 밖 터미널 claude 에 팩을 싣는 링크(`~/.claude/skills/<팩>`)의 지금 · 서버에 맞추게 하기. 서버가 기동 때와 설정 저장 때 스스로 맞추고, 끈 팩은 앱 설정의 「기능 > 플러그인」 쪽 「스킬 팩」 카드에서 고른다 |
| `soguem session hook pre-tool-use --agent <claude\|agy>` | 앱 세션의 에이전트가 거는 관문 훅이다. 직접 부르지 않는다 — 발신 명령의 권한 창은 이 훅이 띄운다 |

## 문제가 생기면

- 먼저 `soguem doctor <그룹>` — 실패한 항목마다 다음 조치가 같이 나온다.
- `self signed certificate in certificate chain`: 사내 MITM CA 를 못 찾은 것이다. `soguem doctor env` 의 `tls` 줄에서 실어 보낸 CA 를 보고, 빠졌으면 `SOGUEM_CLI_CA_BUNDLE` 로 CA 를 준다. CA 를 읽는 것은 서버라 셸이 아니라 서버의 환경에 준다 — `launchctl setenv SOGUEM_CLI_CA_BUNDLE <CA 경로>` 뒤 `soguem server restart --confirm`. `NODE_EXTRA_CA_CERTS` 는 만지지 않는다.
- 셸에서는 되던 프록시가 커맨드에서 안 먹으면 `soguem doctor env` 의 `env.shell` 줄을 본다. 서버는 셸의 env 를 물려받지 않는다 — 줄의 안내대로 서버의 환경에 준다.
- 「이 서버에서 쓸 수 없는 명령입니다」나 stderr 의 「참고: … 옛것입니다」는 CLI 와 서버의 판이 어긋난 것이다. 안내가 가리키는 쪽(CLI 재설치·앱 재설치)을 사람에게 전한다 — 판이 같은데 없다면 그 모듈이 꺼져 있다.
