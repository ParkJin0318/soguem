---
name: vault
description: >-
  vault(`vault.json` 이 있는 지식 저장소 레포 — 원본 raw/ 와 HTML 위키 wiki/)에서 일할 때의 들머리. 원본을 넣는 ingest(`soguem wiki add`),
  위키로 답하는 query, 위키를 점검하는 lint(`soguem wiki lint` 후보 고르기)의 절차와 index·check·커밋 규약, 지식 검색 도구를 쓰는 법을
  담고, 원본·위키 규칙과 쓰기 도구의 환경은 references/ 에 둔다. vault 에서 세션을 열었을 때, 또는 "원본 넣어줘", "이 PDF ingest 해줘",
  "위키로 답해줘", "위키 점검해줘", "lint 후보 봐줘", "raw 규칙", "manifest 줄", "위키 규칙", "rel 어휘" 같은 요청에 먼저 읽는다.
  쪽을 쓰는 절차는 soguem-knowledge:page-write, 명령의 사용법만은 soguem-knowledge:cli.
allowed-tools: >-
  Bash(soguem wiki check:*) Bash(soguem wiki index:*) Bash(soguem wiki lint:*) Bash(soguem wiki verify:*)
  Bash(soguem knowledge search:*) Bash(soguem knowledge get:*) Bash(soguem knowledge links:*) Bash(soguem knowledge sync:*)
---

# vault 연산: ingest · query · lint (soguem-knowledge:vault)

vault 는 Claude 가 원본(`raw/`)을 읽어 HTML 위키(`wiki/`)를 쓰고 고치는 지식 저장소 레포다. 루트에 규칙 값 `vault.json` 이 있다(형식은 soguem 의 `rust/crates/shared-content/src/wiki/vault_rules.rs`). 원본 넣기와 위키 검사·점검은 soguem CLI(`soguem wiki`)가, 위키를 찾는 일은 soguem 서버의 지식 검색이 한다. 셸 명령은 vault 루트에서 부른다. `soguem wiki` 는 지금 폴더에서 위로 `vault.json` 을 찾는다.

| 자리 | 내용 | 규칙 |
|---|---|---|
| `raw/<YYYYMMDD>-<slug>/` · `raw/manifest.jsonl` | 원본과 원본마다 출처·해시·변환 도구 한 줄. 커밋한 뒤에는 고치지 않는다 | `references/raw.md` |
| `wiki/<갈래 폴더>/<slug>.html` · `wiki/index.html` | 위키 쪽과 쪽 목록(`soguem wiki index` 가 만든다) | `references/wiki.md` |
| `vault.json` | 검사·점검이 읽는 규칙 값. 원본은 `raw`, 쪽은 `wiki`, 틀 절은 `wiki.frame`, lint 문턱은 `wiki.lint`, 있어야 하는 절은 `wiki.structure` | 규칙을 바꿀 때는 vault 의 사람이 읽는 문서와 함께 고친다 |

폴더 이름(`raw/`·`wiki/`·`manifest.jsonl`)은 지금 vault 의 값이고 `vault.json` 의 `raw.dir`·`raw.manifest`·`wiki.dir` 가 정한다. 쓰기 도구의 환경과 바깥 명령은 `references/tools.md` 다.

끝에는 늘 `soguem wiki index` 와 `soguem wiki check` 를 돌리고, 검사가 0 으로 끝난 뒤에만 커밋한다. 커밋 메시지는 `<연산>: <대상>` 으로 시작하고(ingest·query·lint …) 이 이력이 작업 기록이다(`git log --grep '^ingest:'`). 진행 상태·계획은 vault 에 쓰지 않는다.

## 명령

Claude 는 위키를 찾을 때 soguem 지식 검색의 MCP 도구를 쓴다. `mcp__knowledge__search` 가 위키·미팅을 뜻으로 찾고 재순위까지 하며(위키만이면 `sources: ["wiki"]`), `mcp__knowledge__get` 이 결과의 id 로 전문을, `mcp__knowledge__links` 가 쪽 하나의 나가는·들어오는 링크(rel 포함)와 링크 없는 가까운 쪽을 준다. Bash 의 grep 으로 `wiki/` 를 훑지 않는다. grep 은 어떤 낱말이 실제로 적혔는지 볼 때만 쓴다. 파일을 바꾸는 `add`·`index` 와 `check`·`lint` 는 아래 `soguem wiki` CLI 로 한다(도구와 환경은 `references/tools.md`). 아래 표는 사람이 터미널에서 쓰는 명령이기도 하다.

soguem 앱이 띄운 세션에는 이 도구가 들어 있다. 앱 밖 터미널 세션은 사용자 범위에 등록한 `soguem knowledge mcp` 로 같은 도구를 받는다. 앱이 깔린 맥은 soguem 서버가 한 번 등록해 두고, 빠져 있으면 `claude mcp add --scope user knowledge -- soguem knowledge mcp` 로 등록한다. 도구와 CLI 는 soguem 서버에 묻는다. 서버는 launchd 사용자 에이전트로 떠서 앱을 꺼도 남고, 내려가 있으면 CLI 가 깨운다. 서버가 깔려 있지 않으면 CLI 가 4 로 끝난다. soguem 는 설정의 vault(원본 체크아웃)와 그 `vault.json` 의 `vaults` 가 적은 하위 vault 의 위키를 색인에 넣고(`references/wiki.md` 「하위 vault」), 쪽이 바뀌면 30초 조용해진 뒤 다시 맞춘다. 방금 쓴 쪽을 바로 찾으려면 `soguem knowledge sync --source wiki` 나 `search --fresh` 를 쓴다. worktree 에서 쓴 쪽은 원본 체크아웃에 없어 색인에 들지 않으므로 `soguem knowledge links --file <절대 경로>`(도구는 `file` 인자)로 그 파일을 그 자리에서 잘라 견준다. 그때 들어오는 링크는 나오지 않는다.

| 명령 | 하는 일 |
|---|---|
| `soguem wiki add <파일·디렉터리·주소> [--slug s] [--origin o] [--ocr] [--rename map.json]` | 원본을 바꿔 `raw/<YYYYMMDD>-<slug>/` 에 넣고 manifest 에 한 줄을 더한다. 갈래는 `references/raw.md` 의 표 |
| `soguem knowledge search "<주제>" [--source wiki] [--fresh] [--no-rerank]` | 위키·미팅을 뜻으로 찾고 재순위까지 한다. `--fresh` 는 찾기 전에 색인을 지금 맞춘다 |
| `soguem knowledge get <id>` | 검색 결과의 id(`wiki:wiki/concepts/x.html`)로 전문을 읽는다 |
| `soguem knowledge links <id·vault 기준 경로·slug> [-n 5]` · `soguem knowledge links --file <절대 경로>` | 쪽 하나의 나가는·들어오는 링크(rel 포함)와 링크 없는 가까운 쪽. `--file` 은 색인 밖의 파일(worktree 에서 쓴 쪽)이다 |
| `soguem knowledge sync [--source wiki] [--wait]` | 방금 쓴 쪽을 지금 색인에 넣는다. `--wait` 는 벡터까지 채운다 |
| `soguem wiki lint [--top 20] [--format json]` | 사람이 판단할 점검 후보. 겹치는 쪽·가까운 쪽은 soguem 서버에 묻고, 서버가 없으면 그 둘만 비우고 「주의」 줄로 알린다. 위반이 아니므로 늘 0 으로 끝난다 |
| `soguem wiki index` | `wiki/index.html` 을 다시 만든다 |
| `soguem wiki check` | 규칙 검사. 위반이 있으면 1 로 끝난다 |
| `soguem wiki verify [<쪽>…]` | 쪽을 쓴 뒤의 규칙·짜임·원본 대조. 쓰는 법은 soguem-knowledge:page-write 4단계 |
| `soguem wiki extract <파일> --out-dir <곳>` · `soguem wiki transcribe <파일> --out-dir <곳>` | 원본을 넣지 않고 추출·전사 결과만 만든다. `wiki add` 가 쓰는 같은 도구다. 옵션과 돌린 뒤 할 일은 soguem-knowledge:extract·soguem-knowledge:transcribe 스킬, 환경은 `references/tools.md` |

`wiki add` 는 PDF·PPTX(doc-extract)와 음성(transcribe)에서 수십 초에서 몇 분이 걸린다. 두 도구는 처음 부를 때 uv 가 전용 환경을 만들어 더 걸린다(`references/tools.md`). 10분을 넘길 만한 긴 녹음은 nohup 으로 떼어 돌린다.

색인·임베딩·재순위·모델 서버의 작동과 수치는 soguem 레포의 것이다(그 레포 `rust/crates/server-data/src/retrieval`·`rust/crates/server-knowledge/src`). `raw/` 의 그림을 찾는 검색은 없다.

## ingest — 원본 하나를 넣는다

1. `soguem wiki add` 로 원본을 넣는다. 파일 이름이 한글이면 `--slug` 를 준다. 출력의 「주의」 줄(전사가 못 채운 초, 줄인 그림)을 읽는다.
2. 추출본을 읽고 source 쪽 하나를 쓴다. 무엇인지, 핵심 주장, 쪽 번호·시각이 붙은 인용, `kb:raw`. 2~4단계의 쓰는 법(처리 방식·쪽 틀·검증·새 컨텍스트 검토)은 soguem-knowledge:page-write 스킬이다.
3. `mcp__knowledge__search` 로 원본이 다루는 개체·개념의 쪽을 찾아 고치거나 새로 만든다. 원본 하나가 여러 쪽을 고치는 것이 정상이다. 새 source 쪽에 `soguem knowledge links <쪽>`(worktree 면 `--file <절대 경로>`)을 돌려 가까운데 링크가 없는 쪽을 본다. 틀 절을 주지 않으면 서버가 `vault.json` 의 `wiki.frame` 을 쓰므로 한계 절끼리의 닮음이 빠진다.
4. 기존 쪽과 어긋나는 주장은 `references/wiki.md` 의 contradicts·supersedes 규칙을 따른다.
5. `soguem wiki index` → `soguem wiki check` → 커밋 `ingest: <원본 디렉터리>`.

## query — 위키로 답한다

1. `mcp__knowledge__search` 로 관련 쪽을 찾아 읽는다. 질의에는 찾는 주제만 넣는다. 「문서」「찾아줘」 같은 요청 말이 섞이면 엉뚱한 쪽이 올라온다. 원본까지 내려가는 것은 위키에 없는 내용일 때만이다.
2. 답에는 근거 쪽의 경로를 단다.
3. 다시 물을 만한 답은 synthesis 쪽으로 남기고(쓰는 법은 soguem-knowledge:page-write 스킬) 커밋 `query: <쪽 slug>`. 남기지 않는 답은 커밋하지 않는다.

## lint — 위키를 점검한다

`soguem wiki check` 가 잡는 규칙 위반 말고 사람이 판단할 것들이다. `soguem wiki lint` 가 아래 후보를 낸다. 후보는 고칠 거리가 아닐 수 있으니 읽고 고른다.

| 후보 | 보통 고치는 법 |
|---|---|
| 들어오는 링크가 없는 쪽 | 이 쪽을 다루는 쪽에서 링크를 건다 |
| source 쪽이 없는 원본 | ingest 2단계를 마친다 |
| 제목을 적었는데 링크가 없다 | 개체·개념 쪽(`wiki.lint.mentionTypes`)의 제목이 다른 쪽 본문에 나오는데 그 쪽으로 가는 링크가 없다. 틀 절(아래 문단)에 적힌 것은 세지 않는다. 첫 언급에 링크를 건다 |
| contradicts 가 한쪽에만 있다 | 반대쪽에도 건다(`references/wiki.md`) |
| 제목이 같은 쪽, 겹치는 쪽 | 제목이 같거나 같은 종류의 두 쪽에 거의 같은 절이 있다(조각 코사인이 `wiki.lint.duplicate` 이상). 한 쪽으로 합치고 지운 쪽을 가리키던 링크를 옮긴다 |
| 이어지지 않은 가까운 쪽 | 조각 코사인이 `wiki.lint.near` 이상인데 링크로 두 걸음 안에 이어지지 않았다. 관계가 있으면 rel 을 골라 잇는다 |

문턱의 근거는 vault 의 eval/results 에 있다. 지금 vault 에서 바꿔 쓴 중복은 조각 코사인 0.90 남짓이라 겹치는 쪽 문턱에 못 미치고 가까운 쪽 맨 위에 나온다.

링크·제목 언급·source 쪽 없는 원본은 lint 가 위키 파일을 바로 읽어 센다. 겹치는 쪽·가까운 쪽의 조각 코사인은 soguem 가 낸다. lint 가 서버의 지식 검색에 위키를 지금 맞추게 한 뒤(벡터까지) 가까운 쪽 문턱 이상인 다른 쪽끼리의 조각 쌍을 받고, 아래 틀 자리끼리의 쌍을 버린 다음 남은 쌍 가운데 가장 가까운 것을 두 쪽의 값으로 친다(soguem 의 `rust/crates/server-data/src/integrations/wiki/lint.rs`). soguem 는 원본 체크아웃만 색인에 넣으므로 worktree 에만 있는 쪽은 이 셈에 들지 않는다. 그런 쪽은 `links --file` 로 본다.

겹치는 쪽과 가까운 쪽을 셀 때 쪽 틀이 정한 자리의 조각끼리는 견주지 않는다. 틀 절(`wiki.frame.headings`, 예: 한계·이어진 쪽)과 머리 문단이 틀 자리인 갈래(`wiki.frame.headTypes`, 지금은 source)의 머리 문단이다. 틀이 같은 꼴의 말을 쓰게 해서 주제가 달라도 가깝게 나온다. 2026-10-28 위키 161쪽에서 가까운 쪽 후보 358쌍 가운데 302쌍이 한계 절끼리, 48쌍이 source 머리 문단끼리였고 겹치는 쪽 6쌍은 모두 이어진 쪽끼리나 머리 문단끼리였다. 견주지 않은 뒤로 가까운 쪽은 15쌍, 겹치는 쪽은 0쌍이다. 틀 자리와 본문 절은 그대로 견준다. 그래서 한계 절과 같은 글을 본문에 쓴 쪽은 여전히 잡힌다. 링크로 이은 752쌍 가운데 0.80 을 넘는 몫은 92.8% 에서 89.5% 로 줄었고, 빠진 25쌍 가운데 14쌍은 이어진 쪽끼리(링크 목록이 서로 닮았다)였다. 틀을 가진 쪽 갈래를 새로 만들거나 틀에서 절 이름을 바꾸면 `wiki.frame` 을 함께 고친다. 표 절처럼 caption 과 머리줄이 쪽마다 같은 절이 그 후보다. 인용·핵심 주장은 같은 원본을 두 번 넣은 겹침을 잡는 절이라 틀 절로 두지 않는다. soguem 의 `links`(도구·CLI)도 틀 자리를 주지 않으면 서버가 같은 `wiki.frame` 으로 틀 자리끼리의 조각을 견주지 않는다.

제목 언급도 틀 절의 글은 보지 않는다(source 머리 문단은 본다). 틀이 정한 꼴의 말이라 제목이 나와도 그 쪽을 다룬 것이 아니다. 2026-11-02 위키에서 후보 213건 가운데 170건이 한 갈래 쪽의 한계 절마다 되풀이된 한 문장이었다(soguem 의 `rust/crates/server-data/src/integrations/wiki/lint.rs` 의 `mentions`).

자동으로 못 찾는 것도 본다.

- 여러 source 에 나오는데 자기 쪽이 없는 개체·개념
- updated 가 오래됐고 더 새 source 가 반박하는 주장

고친 것은 커밋 `lint: <요약>`.
