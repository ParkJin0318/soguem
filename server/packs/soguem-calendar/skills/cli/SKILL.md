---
name: cli
description: >-
  soguem 앱이 받아 둔 일정을 `soguem calendar` CLI 로 읽는다. "오늘 일정", "이번 주 일정", "다음 회의 언제야",
  "목요일에 뭐 있어" 같은 요청이 오면 사용한다. 읽기 전용이고 soguem 서버(캘린더 모듈을 켠)가 답한다.
allowed-tools: >-
  Bash(soguem calendar today:*) Bash(soguem calendar list:*) Bash(soguem commands:*)
  Read
---

# 일정 (soguem CLI)

`soguem calendar` 는 떠 있는 soguem 앱 데몬에 붙어 앱이 ICS 피드에서 받아 둔 일정을 읽는다. 10분보다 낡았으면 앱이 다시 받고 답한다.

## 먼저 알아야 할 것

- 앱을 꺼도 soguem 서버는 남고, 내려가 있으면 CLI 가 깨운다. 서버가 설치되어 있지 않으면 종료 코드 4 로 끝난다(`soguem 서버가 떠 있지 않습니다`) — 앱을 한 번 열거나 레포의 scripts/install-server.sh 를 돌려 달라고 말하고 멈춘다.
- 「이 서버에서 쓸 수 없는 명령입니다」는 앱 설정에서 캘린더 모듈을 켜지 않았다는 뜻이다. 「앱에 일정 피드가 없습니다」는 설정에 ICS 주소가 없다는 뜻이다.
- 모르는 플래그는 실행 전에 거절된다(종료 코드 2) — 정확한 인자는 `soguem calendar <커맨드> --help`.

## 커맨드

| 커맨드 | 용도 |
|---|---|
| `soguem calendar today` | 오늘 일정 |
| `soguem calendar list [--from YYYY-MM-DD] [--days 7]` | 날짜별로 묶은 일정 (날수 1~62) |

- 시각은 앱이 정한 시간대로 그린다. 기계가 읽을 때는 `--format json` 이다.
- 일정을 만들거나 바꾸는 커맨드는 없다.
