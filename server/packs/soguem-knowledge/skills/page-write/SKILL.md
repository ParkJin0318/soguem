---
name: page-write
description: >-
  vault(`vault.json` 이 있는 레포)의 위키 쪽(wiki/ 의 source·entity·concept·synthesis HTML)을 쓰거나 고칠 때 먼저 읽는다. 원본을 넣은 뒤
  source 쪽 쓰기, 원본이 건드리는 개념·개체 쪽 고치기, 답을 synthesis 쪽으로 남기기, lint 후보 고치기, 여러 원본의 쪽 쓰기를 하위 에이전트에게
  나눠 맡기기를 다룬다. 찾기 → 처리 방식 정하기 → 틀로 쓰기·말투 → 결정적 검증(규칙·짜임·원본 대조) → 새 컨텍스트 검토 → index·check·커밋을
  한 줄로 묶는다. "source 쪽 써줘", "위키에 정리해줘", "이 원본 ingest 해줘", "개념 쪽 만들어줘", "이 답 위키에 남겨줘", "위키 쪽 고쳐줘" 같은
  요청에 쓴다. 추출본·전사본 읽기는 soguem-knowledge:extract·soguem-knowledge:transcribe, 쪽 모양은 soguem-knowledge:page-design, 도표는 soguem-knowledge:page-diagramming,
  말투는 앱 설정의 말투 스킬(`soguem voice`), vault 의 원본·위키 규칙과 넣기·점검 연산은 soguem-knowledge:vault 스킬.
allowed-tools: >-
  Bash(soguem wiki verify:*) Bash(soguem voice:*) Bash(soguem wiki check:*) Bash(soguem wiki index:*)
  Bash(soguem knowledge search:*) Bash(soguem knowledge get:*) Bash(soguem knowledge links:*) Bash(soguem knowledge sync:*)
---

# 위키 쪽 쓰기 (soguem-knowledge:page-write)

위키 쪽은 한 번 쓰면 다음 답의 근거가 된다. 틀린 수치 하나가 검색을 타고 다른 쪽과 답으로 번진다. 그래서 이 스킬은 **찾기 → 처리 방식 → 쓰기 → 기계 검증 → 모르는 눈으로 읽기 → 마무리** 를 한 줄로 묶는다.

규칙(머리 메타·허용 태그·rel 어휘·링크)의 정본은 vault 루트의 `vault.json` 과 그것을 읽는 `soguem wiki check` 다. 사람이 읽는 판은 soguem-knowledge:vault 의 `references/wiki.md` 다. 여기에는 검사기가 못 보는 판단과 절차를 둔다. 이 팩을 다듬은 vault 에 60쪽을 처음 쓰며(2026-10-26) 하위 에이전트에게 넘긴 지시와, 그 뒤 사람이 고친 실수(평균을 낸 과제 수, 두 쪽에 겹친 수치, 틀린 순위, 링크 빠진 제목)에서 뽑았다. 그때 형식 위반은 거의 없었고 고친 것은 모두 내용 판단이었다.

셸 명령은 vault 루트에서 부른다. `soguem wiki` 는 지금 폴더에서 위로 `vault.json` 을 찾는다.

```
KW=${CLAUDE_SKILL_DIR}       # 이 스킬 폴더
SK=${CLAUDE_SKILL_DIR}/..    # knowledge 팩의 스킬 폴더들(page-design·page-diagramming·vault …)
```

| 파일 | 내용 |
|---|---|
| `$KW/templates/{source,entity,concept,synthesis}.html` | 쪽 틀. 복사해서 채운다. 지금 vault 의 갈래·meta·kb.css 를 따른다 |
| `$KW/references/judgment.md` | 새 쪽·더하기·언급만, rel 고르기, 어긋남과 낡은 주장, 인용과 자리, 분량, 글 |
| `$KW/references/review.md` | 새 컨텍스트 검토 프롬프트 틀과 결과 반영 |
| `$KW/references/parallel.md` | 원본 여러 개의 쪽을 하위 에이전트에게 나눠 맡길 때의 지시 틀 |
| 에이전트 `soguem-knowledge:writer`·`soguem-knowledge:reviewer`·`soguem-knowledge:fixer` | 쓰기·검토·반영 하위 에이전트(팩의 `agents/`). vault 의 CLAUDE.md 를 싣지 않고 도구를 줄여 첫 요청을 가볍게 했다 |

결정적 검증(4단계)은 `soguem wiki verify` 하나다(규칙·짜임·원본 대조). 말투는 앱 설정의 말투 스킬이 3단계 「말투」에서 맡는다.

이 스킬은 절차를 묶기만 하고, 단계마다 맡은 스킬을 불러 읽는다. 내용을 이 스킬에 옮겨 적지 않는다.

| 스킬 | 부르는 단계 | 거기서 볼 곳 |
|---|---|---|
| soguem-knowledge:extract · soguem-knowledge:transcribe | 1. 추출본·전사본을 읽을 때 | 「추출 뒤에 할 일」「전사 뒤에 할 일」(버린 블록, 미전사 초, 오인식의 결) |
| soguem-knowledge:page-design | 3. 쪽 모양을 고를 때 | 「컴포넌트」「읽기 좋게 짜는 법」 |
| soguem-knowledge:page-diagramming | 2. 도표를 둘지 정할 때, 3. 그릴 때 | 정할 때는 머리 문단과 「무엇을 그리나」, 그릴 때는 스킬 전체 |
| 앱 설정의 말투 스킬(`soguem voice`) | 3. 쪽을 다 쓴 뒤 | 그 스킬이 위키 쪽에 정한 절차. 비었으면 부르지 않는다 |

## 일마다 거치는 단계

| 일 | 단계 | 커밋 |
|---|---|---|
| ingest: 원본을 넣고 위키에 접어 넣는다 | 1~6 전부 | `ingest: <원본 디렉터리>` |
| query: 다시 물을 만한 답을 남긴다 | 1~6. 쓰는 곳은 synthesis 쪽 하나나 기존 쪽의 절 | `query: <쪽 slug>` |
| lint: 후보를 고친다 | 3·4·6. 수치를 바꿨으면 5도 | `lint: <요약>` |
| 다시 넣은 원본(`-v2`) | source 쪽 kb:raw 앞에 새 디렉터리를 더하고(`20260102-x-v2 20260101-x`) 바뀐 내용만 고친다. 1~6 | `ingest: <새 디렉터리>` |

원본을 넣는 명령(`soguem wiki add`)과 그 출력의 「주의」 줄 읽기는 soguem-knowledge:vault 의 ingest 1단계다. 자기 틀을 가진 쪽 갈래를 맡는 스킬(vault 밖의 스킬)은 이 스킬을 4~6단계에 부르고 틀과 판단만 따로 준다.

## 1. 찾는다

- 원본이나 답이 다루는 개체·개념마다 `mcp__knowledge__search`(soguem 지식 검색, 위키만이면 `sources: ["wiki"]`)를 부른다. 질의에는 주제만 넣고 다른 이름(약어·영문 이름)으로 한 번 더 찾는다. 도구가 없는 세션은 `soguem knowledge search "<주제>" --source wiki` 다.
- 걸린 쪽을 읽는다. 원본 하나에 기존 쪽은 5개 안팎까지 읽는다. 더 읽어야 하면 고칠 쪽이 많다는 뜻이니 2단계 예산을 본다.
- source 쪽을 쓸 때는 추출본을 끝까지 읽는다. 자리 표시는 PDF 추출본이면 `## 페이지 N` 머리, 전사본이면 시각, 웹 글이면 절 제목이다.
- 추출본이면 soguem-knowledge:extract, 전사본이면 soguem-knowledge:transcribe 스킬의 「뒤에 할 일」대로 머리 블록부터 읽는다. 버린 블록·미전사 초·깨진 창은 source 쪽 「한계」에 옮긴다.

## 2. 처리 방식을 정한다

쓰기 전에 아래 같은 표를 대화에 먼저 낸다(하위 에이전트면 최종 답에). 커밋 본문에도 같은 줄을 남긴다.

| 쪽 | 처리 | 이유 | 도표 |
|---|---|---|---|
| sources/x.html | 새 쪽 | 원본마다 source 쪽 하나 | 원본 그림: 4쪽 그림 2 |
| concepts/hybrid-search.html | 더하기 | 같은 주장에 새 수치 | 그린다: 두 합치는 법이 갈리는 자리 |
| entities/y.html | 새 쪽 | 두 번째 source 에 나왔다 | 없음: 사실 나열이라 표로 된다 |
| sources/z-tool.html | 어긋남 | 재현 수치가 README 주장과 다르다 | |
| concepts/w.html | 언급만 | 이 원본에선 지나가는 이름 | |

- 처리는 새 쪽·더하기·어긋남·언급만·쓸 것 없음 다섯 가지다. source 쪽은 원본마다 늘 쓴다(lint 가 source 쪽 없는 원본을 잡는다). 쓸 것 없음은 그 밖의 쪽에 대한 판단이다.
- 도표 칸은 새 쪽과 더하기마다 채우고 나머지는 비운다. 「그린다: 무엇」, 「원본 그림: 자리」, 「없음: 이유」 가운데 하나다. 기준은 soguem-knowledge:page-diagramming 의 머리 문단과 「무엇을 그리나」다. 쓸 글에 화살표로 잇는 단계, 쌓인 층, 두 구조의 차이가 나오면 그릴 후보로 본다. 원본 그림이 같은 것을 보여 주면 새로 그리지 않고 그 그림을 건다. 이 칸이 없을 때는 도표 스킬을 더한 2026-10-27 부터 이튿날까지 새 쪽 103개가 모두 도표 없이 쓰였다. 그릴지 묻는 자리가 없었다.
- 어느 처리를 고를지는 `$KW/references/judgment.md` 의 기준을 따른다.
- 예산: 원본 하나에 source 쪽 말고 고치는 쪽은 보통 3~8개다. 15개를 넘으면 멈추고 사용자에게 목록을 보인다.

## 3. 쓴다

- 새 쪽은 `$KW/templates/<종류>.html` 을 복사해 채운다. 쓰지 않는 절은 지운다. kb:created·kb:updated 는 오늘이다.
- 기존 쪽은 Edit 로 절이나 줄만 고친다. 통째로 다시 쓰지 않고 Bash 의 sed·python 으로도 고치지 않는다. 사용자가 diff 를 보지 못하고 쓰는 순간의 검사 훅도 걸리지 않는다. 고칠 때마다 kb:updated 를 오늘로 바꾼다.
- 수치·날짜·인용은 근거에서 찾은 다음에 쓴다. source 쪽의 근거는 추출본이고 그 밖의 쪽은 근거 source 쪽이다. 찾은 모양 그대로 쓴다(135K 를 13.5만으로 바꾸지 않는다). 계산한 값(합·차·평균)은 재료가 된 값을 같은 문장에 적어 하나씩 찾을 수 있게 한다. 찾지 못한 값은 정확한 모양으로 쓰지 않는다.
- 주장에는 근거를 단다. source 쪽은 원본 자리를 괄호로 적고, 그 밖의 쪽은 문단·항목·표 행 끝에 근거 source 쪽을 링크한다. vault 에서 잰 값은 그 결과 파일 링크와 잰 날을 적는다(지금 vault 는 `eval/results/`). 형식은 `$KW/references/judgment.md` 「인용과 자리」.
- 원본이 말한 것과 내가 읽어 낸 것을 가른다. 해석은 「~로 읽힌다」처럼 해석임이 보이게 쓰고, source 가 말하지 않은 사실은 더하지 않는다.
- 글은 `$KW/references/judgment.md` 「글」, 모양은 아래 「쪽 모양」을 따른다.

### 쪽 모양

컴포넌트(넓은 표, 근거 링크 묶음, 곁글, 차례)와 짜임(목록·표·문단 길이)은 soguem-knowledge:page-design 스킬을 불러 따르고, 도표는 soguem-knowledge:page-diagramming 스킬을 따른다. 시스템에 없는 모양이 필요하면 쪽에 CSS 를 쓰지 않고 soguem-knowledge:page-design 의 「시스템을 넓히는 절차」로 vault 의 스타일시트(`vault.json` 의 `wiki.stylesheet`)를 넓힌다.

soguem-knowledge:page-design 이 이 스킬에 맡긴 것은 제목과 절 순서다. 그리고 근거·검색에 걸리는 두 가지를 여기서 정한다.

- 제목은 이름이다(「Name the page like a product」). `<title>` 과 `<h1>` 은 같게 두고 콜론·대시 뒤에 설명을 붙이지 않는다. 설명은 description 에 쓴다. source 쪽은 원본 이름 뒤에 종류를 괄호로 단다: `(논문)` `(README)` `(글)` `(강의)`. 같은 주제의 개념 쪽과 갈라 보이게 하는 몫이다. 논문 제목처럼 원본 이름에 콜론이 있으면 옮겨도 되지만, 원본 이름에 없는 설명을 붙이지는 않는다(「qmd: 기기 안에서 도는 …」 꼴). 기계 검사는 `vault.json` 의 `wiki.structure.titleColonTypes` 가 아닌 쪽만 보고, 그 갈래(지금은 source)의 제목은 5단계 검토가 본다.
- 절 제목은 그 절이 다루는 것의 이름으로 짓고(「구현 비교」「근거의 한계」), 결론을 대사처럼 쓰지 않는다.
- 같은 종류의 쪽은 같은 자리에 같은 절을 둔다(「Make repeated elements consistent」). source 는 머리 문단 → 핵심 주장 → 주제 절 → 한계 → 인용, 나머지는 머리 문단 → 주제 절 → 잰 값 → 어긋나는 곳 → 한계 → 이어진 쪽 순서다. 틀이 이 순서다. 있어야 하는 절은 `wiki.structure.sections` 가 정하고 verify 의 짜임 층이 본다.
- 원본의 표는 원본 그대로의 수치로 옮기고 caption 에 자리(「2쪽 표 1」)를 쓴다.
- 원본 그림을 걸 때 alt 에는 그림이 보여 주는 것을, figcaption 에는 그림이 말하는 주장을 쓴다. figcaption 은 쪽 조각에 들어 지식 검색이 이 글로 그림을 다룬 쪽을 찾는다(soguem 지식 검색의 청커).

### 말투

쪽의 말(종결어미·띄어쓰기·AI 티)은 앱 설정의 말투 스킬이 맡는다. 이 팩은 말투 규칙을 따로 두지 않는다.

```bash
soguem voice --format json    # {"skill": "<이름>", "path": "<스킬 폴더>"}. 비었으면 skill 이 null
```

- skill 이 null 이면 이 절을 건너뛴다.
- 있으면 쪽을 다 쓴 뒤 4단계 전에 Skill 도구로 그 스킬을 부른다. 상황은 「vault 의 위키 쪽」이고, 쪽 경로와 근거 경로를 넘긴다. 쪽 갈래(source·entity·concept·synthesis)도 함께 적는다.
- 말투 스킬이 쪽을 고칠 때도 Edit 로 고친다. 쓰는 순간의 훅이 verify 를 다시 돈다. 수치·날짜·`<q>` 인용·링크·태그·class 는 바꾸지 않는다.
- 하위 에이전트(soguem-knowledge:writer)는 Skill 도구가 없다. 지시문에 말투 스킬 폴더(`soguem voice` 의 path, `references/parallel.md`)를 넣어 주면 그 폴더의 SKILL.md 를 읽고 위키 쪽에 정한 절차를 따른다. 없으면 건너뛴다.

## 4. 기계로 검증한다

Edit·Write 로 위키 쪽을 바꾸면 훅이 그 쪽의 아래 세 층 결과를 곧바로 돌려준다(「자동으로 도는 것」). 새로 생긴 것만 보이고 앞서 알린 것은 개수로 남는다. 고치는 동안은 그 결과를 보고 고친다. 직접 돌리는 때는 끝낼 때 한 번, 그리고 여러 쪽을 한 번에 볼 때다. 훅이 없을 때(2026-10-28)는 쓰기 턴의 13% 가 verify 를 돌리러 따로 든 턴이었다.

직접 돌릴 때는 `soguem wiki verify` 다.

```bash
soguem wiki verify                                # HEAD 와 달라진 위키 쪽 전부
soguem wiki verify wiki/sources/x.html wiki/concepts/y.html
soguem wiki verify --all --format json            # 위키 쪽 전부를 JSON 으로
```

| 층 | 보는 것 | 등급 |
|---|---|---|
| 규칙 | `soguem wiki check` 의 위반 가운데 이 쪽의 것 | error |
| 짜임 | 틀의 절(`wiki.structure.sections`), title 과 h1, source 쪽의 추출본 링크, 근거 링크 없는 수치 줄, 고쳤는데 그대로인 kb:updated | warn |
| 원본 대조 | 수치·`<q>` 인용(source 쪽은 ISO 날짜까지)이 그 줄이 링크한 근거에 있는가. source 쪽은 늘 자기 kb:raw 와 manifest 줄을 본다 | warn |

- error 는 반드시 없앤다. warn 은 고치거나, 남길 이유를 6단계 보고에 한 줄로 쓴다.
- 원본 대조의 warn 은 판정할 후보다. 단위를 바꾼 값, 원본이 그림으로만 담은 값, 근거 파일이 그 줄·표 근처에 링크되지 않은 값이 걸린다. 0.892 를 89.2% 로 쓴 것, 같은 줄의 두 수의 차·합은 맞는 것으로 친다. 원본 자리를 다시 열어 판정하고 틀렸으면 고친다. 근거가 다른 곳에 있으면 그 링크를 줄 가까이 옮긴다.
- 훅 결과를 보며 고치고, 끝낼 때 verify 를 직접 한 번 돌려 error 가 없고 warn 을 모두 판정했는지 본다.

## 5. 모르는 눈으로 읽힌다

쓴 쪽은 자기가 읽은 원본의 기억으로 쪽을 읽는다. 다음 세션의 Claude 와 사람에게는 그 기억이 없다. 그래서 작성 대화를 모르는 하위 에이전트가 쪽과 근거만 받아 읽는다.

- 새 쪽과 수치를 더하거나 바꾼 쪽은 돌린다. 링크만 더했거나 오타만 고친 쪽은 건너뛴다.
- `Agent`(`subagent_type: soguem-knowledge:reviewer`)를 부르고 `$KW/references/review.md` 틀로 쪽 경로와 근거 경로만 넘긴다. 쪽이 여럿이면 쪽마다 하나씩 한 메시지에서 함께 띄운다.
- 검토는 사실·빠진 것·글·그림을 본다. 다른 쪽과의 겹침과 빠진 링크는 6단계에서 본다.
- 판정이 revise 면 review.md 「결과 반영」대로 고친다. 하위 에이전트가 쓴 쪽은 그 에이전트를 깨우지 않고 `soguem-knowledge:fixer` 가 고친다. 최대 2회다. 그래도 남은 「미확인」은 보고에 쓴다.

## 6. 마무리한다

1. 새 쪽과 수치를 더하거나 바꾼 쪽마다 겹침과 링크를 본다. 검토가 보지 않는 몫이다.
   - `mcp__knowledge__search` 로 쪽의 주제를 찾아, 같은 수치·주장을 다 풀어 쓴 다른 쪽이 있으면 한 쪽에 다 쓰고 다른 쪽은 결론과 링크로 줄인다(`$KW/references/judgment.md` 「겹침」).
   - `mcp__knowledge__links`(셸은 `soguem knowledge links <쪽>`)로 가까운데 링크가 없는 쪽을 본다. 틀 절을 주지 않으면 서버가 `vault.json` 의 `wiki.frame` 을 쓴다 — 틀 절끼리의 닮음을 빼야 한계 절끼리 0.8 넘게 닮는 잡음이 빠진다. worktree 에서 쓴 쪽은 색인에 없으니 `soguem knowledge links --file <절대 경로>`(도구는 `file` 인자)다. 관계가 있으면 rel 을 골라 잇는다. 이 쪽의 제목이 다른 쪽 본문에 나오면 첫 언급에 링크를 건다.
2. `soguem wiki index` → `soguem wiki check`. 0 으로 끝나야 한다.
3. 보고: 처리 방식 표, 쓰거나 고친 쪽, 남긴 warn 과 이유, 검토에서 남은 미확인. 한 줄씩.
4. 커밋 `<연산>: <대상>`. 본문에 처리 방식을 한 줄에 하나씩 남긴다.

## 자동으로 도는 것

- Edit·Write 로 위키 쪽을 바꾸면 knowledge 팩의 PostToolUse 훅(`soguem wiki hook page`)이 그 쪽에 verify(규칙·짜임·원본 대조)를 돌려 새 결과를 곧바로 돌려준다. 새 규칙 위반이 있으면 실패(종료 2)로, 나머지는 덧붙인 글로 온다. 하위 에이전트에게도 같다. vault 밖의 파일이면 아무것도 하지 않고, soguem CLI 가 없으면 말없이 지나가니 그때는 4단계를 손으로 돌린다.
- 커밋할 때 vault 의 git pre-commit 훅이 `soguem wiki check` 를 돈다. Bash 로 고친 쪽까지 잡는다. 세션을 열 때 knowledge 팩의 SessionStart 훅(`soguem wiki hook git`)이 vault 의 git 공용 폴더(`hooks/pre-commit`)에 이 훅을 깐다. worktree 도 같은 훅을 쓴다. 팩이 실리지 않은 곳에서는 vault 루트에서 `soguem wiki hook git` 을 손으로 한 번 부른다.
- pre-commit 훅은 규칙 층만 본다. Bash 로 고친 쪽의 짜임·원본 대조는 4단계에서 손으로 돌리고, 새 컨텍스트 검토는 5단계에서 띄운다.

## 하지 않는 것

- raw/ 의 추출본을 고치지 않는다. 오인식은 위키 쪽에서 바로잡고, 문장이 깨졌으면 「추출본에서 일부 글자가 깨졌다」고 적는다.
- 원본에 없는 바깥 지식을 위키 쪽에 더하지 않는다. 필요하면 그 원본을 먼저 넣는다.
- 낡은 주장을 지우지 않는다. `<del>` 로 긋고 바뀐 날과 새 주장을 잇는다.
- `wiki/index.html` 을 손으로 고치지 않는다.
- 진행 상태·계획을 위키나 레포에 쓰지 않는다.
