# 여러 원본을 나눠 쓸 때

원본이 여럿이면 쪽 쓰기를 하위 에이전트에게 나눠 맡긴다. 위키 전체에 걸리는 일(index, 링크 잇기, 양쪽 contradicts, 커밋)은 모으는 쪽(메인 세션)이 한다.

## 순서

1. source 쪽: 원본을 4개 안팎씩 묶어 `soguem-knowledge:writer` 하나에 맡긴다. 각자 쪽마다 후보 메모를 남긴다(아래 틀).
2. 등록부: 모으는 쪽이 메모를 모아 두 source 이상에 나온 후보로 concept·entity·synthesis 쪽 목록을 만든다. 스크래치패드의 `registry.md` 에 쪽 경로·제목·읽을 source 쪽을 한 줄씩 쓴다. 이미 있는 쪽은 `mcp__knowledge__search` 로 확인해 더하기로 적는다.
3. 개념 쪽: 주제가 가까운 쪽을 5~7개씩 묶어 `soguem-knowledge:writer` 에 맡긴다. 등록부에 있는 쪽은 아직 없어도 링크해도 된다.
4. 잇기: `soguem-knowledge:writer` 하나가 링크·양쪽 contradicts·겹침을 모아 고친다. 1·3의 최종 답에 적힌 어긋남과 겹침이 입력이다. 새로 쓴 쪽마다 `mcp__knowledge__search` 로 주제를 찾아 같은 수치·주장을 다 풀어 쓴 다른 쪽이 있는지, `mcp__knowledge__links`(셸은 `soguem knowledge links`)로 빠진 링크가 있는지도 본다. 아직 커밋하지 않은 쪽은 색인에 없으니 `links` 에 `file`(쪽의 절대 경로)을 준다. 검토가 쪽마다 하던 일을 여기서 한 번에 한다(`review.md` 「호출」).
5. 검토: SKILL.md 5단계를 쪽마다 한다(`soguem-knowledge:reviewer`).
6. 반영: revise 이거나 반영할 권고가 있는 쪽마다 `soguem-knowledge:fixer` 를 띄운다(`review.md` 「결과 반영」). 1·3의 작성자를 깨우지 않는다.
7. 마무리: SKILL.md 6단계. 커밋은 하나로 한다(`ingest: 조사 자료 N건(raw/<날짜>-*)과 위키 M쪽`).

에이전트끼리 같은 파일을 고치지 않게 묶는다. 평가 질문처럼 위키 글에 스며들면 안 되는 파일이 있으면 지시에 열지 말라고 적는다.

## 띄우는 법

- `subagent_type` 은 `soguem-knowledge:writer`·`soguem-knowledge:reviewer`·`soguem-knowledge:fixer` 다. general-purpose 는 쓰지 않는다. 세 정의는 CLAUDE.md 와 쓰지 않는 도구를 싣지 않는다. general-purpose 는 첫 요청이 66K 토큰 남짓이었다(2026-10-28).
- 모델과 effort 는 정의 머리에 있다. 쓰기는 Opus 의 high, 검토는 Opus 의 xhigh 다. 고치기는 아직 재지 않아 세션 설정을 따른다. 2026-10-30 에 한 주치 기록을 다룬 쪽 하나를 모델 둘(Opus·Sonnet)과 effort 셋(xhigh·high·medium)의 여섯 안으로 따로 쓰고, 초안 여섯을 같은 여섯 안의 검토자로 모두 검토했다(36회). 판정자 하나가 지적을 원본과 대조해 오류 45개를 짚어 냈다.
  - 쓰기: Opus 초안의 오류는 xhigh 6·high 5·medium 4 로 effort 를 올려도 줄지 않았다. Sonnet 초안은 8·10·12 로 Opus 의 두 배였다. high 는 xhigh 보다 26% 쌌다($3.93 → $2.90). medium 은 쪽이 가장 짧고 큰 오류가 하나 있어 고르지 않았다.
  - 검토: 오류 45개 가운데 Opus xhigh 가 58%, Sonnet xhigh 가 53%, Opus high 가 44%, Sonnet high 가 33%, Opus medium 이 27%, Sonnet medium 이 16% 를 짚었다. 검토는 effort 를 내리면 놓치는 오류가 크게 는다. 검토자 하나는 많아야 6할을 짚고, 모델이 다른 두 검토자(Opus high + Sonnet xhigh)를 함께 띄우면 76% 였다. 판정은 36회 모두 revise 라 판정만으로는 쪽의 질을 가르지 못한다.
  - 값은 vault 의 eval/results 에 있다. 쪽 하나로 잰 결과라 쓰기 쪽은 설정마다 초안이 하나뿐이다.
- 한 번에 10개 안팎을 한 메시지에서 함께 띄우고, 다 돌아오면 다음 묶음을 띄운다. 사용량 한도에 걸리면 돌던 에이전트가 모두 멈추고, 몇 시간 뒤 깨울 때마다 그 에이전트의 대화 전체를 캐시에 다시 쓴다. 2026-10-27 에 68개를 한꺼번에 띄웠다가 이렇게 깨운 몫이 쓰기 토큰의 21% 였다. 멈춘 에이전트는 깨워 잇는 편이 처음부터 다시 쓰는 것보다 싸다. 묶음을 작게 두면 멈춰 있는 에이전트가 줄어든다.
- 끝난 하위 에이전트를 SendMessage 로 다시 깨워 일을 더 시키지 않는다. 5분이 지나면 캐시가 사라져 깨운 에이전트가 대화 전체를 다시 캐시에 쓴다. 더 할 일은 새 에이전트에게 필요한 것만 넘겨 맡긴다.

## 지시 틀

에이전트 정의가 vault 안내와 공통 금지(raw/·index·스타일시트를 고치지 않는다, `soguem wiki index`·`add`·git 을 돌리지 않는다, 검토를 띄우지 않는다)를 이미 준다. 지시에는 이 일의 것만 쓴다.

`{스킬}` 에는 knowledge 팩의 스킬 폴더를 절대 경로로 넣는다(SKILL.md 머리의 `$SK`). `{말투 스킬 폴더}` 에는 `soguem voice --format json` 의 path 를 넣고, null 이면 「없음」이라 적는다. 하위 에이전트는 스킬을 부르지 않고 이 경로의 파일을 읽는다.

```text
너는 vault 위키의 {source | concept·entity·synthesis} 쪽을 쓴다. 다른 에이전트가 다른 쪽을 함께 쓰고 있다. 오늘은 {YYYY-MM-DD} 다.
knowledge 팩의 스킬 폴더: {스킬}
말투 스킬 폴더: {말투 스킬 폴더}

## 먼저 읽을 것
- {스킬}/page-write/SKILL.md 의 2~4단계와 {스킬}/page-write/references/judgment.md
- 틀: {스킬}/page-write/templates/{종류}.html
- 쪽 규칙: {스킬}/vault/references/wiki.md
- 쪽 모양: {스킬}/page-design/SKILL.md 의 「컴포넌트」「읽기 좋게 짜는 법」
- 도표: {스킬}/page-diagramming/SKILL.md. 처리 방식 표의 도표 칸을 정할 때 머리 문단과 「무엇을 그리나」, 그리기로 했으면 전체
- {source 쪽이면} 추출본의 머리 블록 읽기: {스킬}/extract/SKILL.md 「추출 뒤에 할 일」, 전사본이면 {스킬}/transcribe/SKILL.md 「전사 뒤에 할 일」
- 말투: {말투 스킬 폴더}/SKILL.md 의 위키 쪽 절차. 「없음」이면 건너뛴다

## 네 쪽
{쪽 경로 | 제목 | 읽을 근거. 한 줄에 하나}
등록부: {스크래치패드}/registry.md. 등록부에 있는 쪽만 링크한다. 아직 없는 쪽은 다른 에이전트가 쓰는 중이다.

## 격리
- 네 쪽 파일과 네 메모 파일만 고친다.
- 한쪽에만 걸리는 contradicts 는 달지 않고 최종 답에 적는다.
- {열면 안 되는 파일. 없으면 이 줄을 지운다}

## 메모 (source 쪽을 쓸 때)
{스크래치패드}/notes-<slug>.json 에 다른 원본에도 나올 만한 개체·개념 후보를 8개까지 쓴다.
{"slug": "<slug>", "candidates": [{"name": "표준 이름", "kind": "entity|concept", "aka": ["다른 이름"], "facts": ["이 원본이 말하는 사실 한 줄 (N쪽)"]}]}

## 검증
고치는 동안은 훅이 돌려주는 verify 결과를 본다. 끝낼 때 쪽마다 `soguem wiki verify <쪽>` 을 한 번 돌려 error 를 없애고 warn 을 판정한다. 등록부의 아직 없는 쪽을 가리키는 「가리키는 파일이 없다」는 무시한다.

## 최종 답 (짧게)
처리 방식 표(도표 칸까지), 쓴 쪽과 본문 글자 수, 남긴 warn 과 이유, 찾은 어긋남(쪽과 무엇이 다른지), 겹침, 원본 문제(깨진 OCR 등).
```
