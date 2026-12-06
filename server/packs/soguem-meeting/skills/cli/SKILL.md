---
name: cli
description: >-
  soguem 앱이 녹음·정리한 미팅을 `soguem meeting` CLI 로 찾고 읽고 내보내고 고친다 — 요약·전사·화자 이름·제목.
  "지난 회의 요약", "미팅 전사 보여줘", "회의록 찾아줘", "그 회의에서 뭐라고 했지", "화자 이름 바꿔줘", "이 미팅 위키로 내보내줘" 같은 요청이 오면 사용한다. 그 모듈을 켠 soguem 서버가 답한다.
allowed-tools: >-
  Bash(soguem meeting list:*) Bash(soguem meeting show:*) Bash(soguem commands:*)
  mcp__knowledge__search mcp__knowledge__get
  Read
---

# 미팅 (soguem CLI)

`soguem meeting` 은 떠 있는 soguem 앱 데몬에 붙어 앱이 녹음·전사·요약한 미팅을 다룬다. 바꾼 것은 앱 화면에 바로 보인다.
미팅은 앱 DB 에만 있다. 앱은 위키(vault)에 미팅을 쓰지 않는다 — 위키에 둘 미팅만 `export` 로 markdown 한 장을 써서 그 위키의 절차로 넣는다.

## 먼저 알아야 할 것

- 앱을 꺼도 soguem 서버는 남고, 내려가 있으면 CLI 가 깨운다. 서버가 설치되어 있지 않으면 종료 코드 4 로 끝난다(`soguem 서버가 떠 있지 않습니다`) — 앱을 한 번 열거나 레포의 scripts/install-server.sh 를 돌려 달라고 말하고 멈춘다.
- 「이 서버에서 쓸 수 없는 명령입니다」는 앱 설정에서 미팅 모듈을 켜지 않았다는 뜻이다.
- id 는 목록이 보여 준 앞 여덟 자를 그대로 넘긴다. 여럿 맞으면 오류가 맞은 id 를 보여 준다.
- 전사는 길어 파일로 저장되고 경로만 나온다. 미팅을 찾거나 미팅 안에서 무엇을 말했는지 찾을 때는 grep 대신 지식 검색(`mcp__knowledge__search` 에 sources: meeting, 한 미팅 안이면 `within: meeting:<id 앞 8자>`)을 쓴다 — 요약 절과 전사 구간을 순위대로 돌려준다.
- 모르는 플래그는 실행 전에 거절된다(종료 코드 2) — 정확한 인자는 `soguem meeting <커맨드> --help`.

## 커맨드

| 읽기 | 내보내기 (파일 한 장) | 고치기 (바로 실행) | 지우기 (`--confirm`) |
|---|---|---|---|
| `meeting list [검색어] [-n 20]` · `meeting show <id> [--part summary\|transcript\|all]` | `meeting export <id> [--out <파일>] [--force]` | `meeting rename <id> <제목>` · `meeting speaker <id> <라벨> <이름>` · `meeting speaker <id> <라벨> --clear` | `meeting delete <id>` |

- `meeting show` 의 요약은 앱에 저장된 것이다. 전사는 붙인 화자 이름으로 다시 그린 것이고, 화자 라벨은 「화자」 줄의 괄호에 있다.
- `meeting export` 는 머리(일시·길이·화자)·요약·전사를 markdown 한 장으로 쓰고 쓴 경로를 낸다. `--out` 이 없으면 지금 디렉터리의 「날짜-제목.md」다. 있는 파일은 덮지 않는다(`--force`). 사용자가 내보내 달라고 할 때만 쓰고, 위키에 넣는 일(원본 넣기·쪽 쓰기)은 그 위키 레포의 절차를 따른다. 화자 이름을 먼저 붙여 두면 전사에 이름으로 나간다.

## 하지 않는 것

- **녹음은 없다.** 녹음 시작·정지·재처리는 앱에서 한다.
- **지우기는 사람에게 묻는다.** `delete` 는 `--confirm` 없이 지울 미팅만 보여 주고 멈춘다. 녹음 파일까지 지워 되돌릴 수 없으니 미리보기를 보이고 허락을 받은 뒤에 `--confirm` 을 붙인다. 내보낸 markdown 파일은 지우지 않는다.
