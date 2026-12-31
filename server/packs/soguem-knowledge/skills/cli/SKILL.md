---
name: cli
description: >-
  soguem 앱의 지식 검색을 `soguem knowledge` CLI 로 쓴다 — 위키(vault 문서)·미팅(요약과 전사)·지난 세션(사람이 한 말과 답)을
  한 색인에서 뜻으로 찾고 전문을 읽는다. 스크립트나 셸에서 검색 결과가 필요할 때, 또는 "지식 검색 상태", "색인 다 됐어?",
  "임베딩 채우는 중이야?", "이 쪽과 가까운 쪽", "겹치는 쪽 찾아줘" 같은 요청이 오면 사용한다. 세션 안에서 맥락을 찾을 때는 이 CLI 보다
  도구 mcp__knowledge__search 가 먼저다. soguem 서버는 앱을 꺼도 남고 내려가 있으면 CLI 가 깨운다. vault 의 규칙 검사·목록 쪽 만들기·쪽 검증
  ·점검·원본 넣기·추출·전사·훅(`soguem wiki check|index|verify|lint|add|extract|transcribe|setup|hook`)의 사용법도 여기 있다 —
  "kb check", "위키 검사", "kb lint", "kb add", "원본 넣어줘", "PDF 추출", "전사해줘" 같은 요청.
  위키 쪽을 쓰는 절차는 같은 팩의 soguem-knowledge:vault·soguem-knowledge:page-write 다.
allowed-tools: >-
  Bash(soguem knowledge search:*) Bash(soguem knowledge get:*) Bash(soguem knowledge status:*)
  Bash(soguem knowledge links:*) Bash(soguem knowledge pairs:*) Bash(soguem knowledge sync:*) Bash(soguem commands:*)
  Bash(soguem wiki check:*) Bash(soguem wiki verify:*) Bash(soguem wiki lint:*)
---

# 지식 검색 (soguem CLI)

`soguem knowledge` 는 soguem 서버에 붙어 그 지식 검색 색인을 쓴다. 색인과 모델(llama-server)은 서버에 있고 CLI 는 색인 파일을 열지 않는다. 서버는 앱을 꺼도 남고, 내려가 있으면 CLI 가 깨운다.
검색은 bigram BM25 와 EmbeddingGemma 2 를 섞고 앞쪽을 KURE 재순위 모델로 다시 매긴다. 낱말이 달라도 뜻으로 찾는다.

## 먼저 알아야 할 것

- 앱 세션 안에서는 같은 검색이 도구로 실려 있다(`mcp__knowledge__search`·`get`·`links`). 맥락을 찾을 때는 그 도구를 먼저 쓴다 — 결과의 글이 같다.
- 앱 밖 터미널의 세션은 사용자 범위에 등록한 `soguem knowledge mcp` 로 같은 이름의 도구를 받는다. 앱이 깔린 맥은 soguem 서버가 한 번 등록해 둔다. 빠져 있으면 `claude mcp add --scope user knowledge -- soguem knowledge mcp` 로 등록한다.
- 서버가 설치되어 있지 않으면 종료 코드 4 로 끝난다. 앱을 한 번 열거나 레포의 scripts/install-server.sh 를 돌려 달라고 말하고 멈춘다.
- 질의에는 찾는 주제만 넣는다. 「문서」「찾아줘」 같은 요청 말이 섞이면 엉뚱한 문서가 올라온다.
- 임베딩 모델이 없거나 벡터를 채우는 중이면 낱말로만 찾고 결과 머리에 까닭을 적는다. 모델은 앱 설정의 준비 상태에서 설치한다.

## 커맨드

| 찾기 | 읽기 | 상태 |
|---|---|---|
| `knowledge search <질의> [--source wiki,meeting,session,library] [--within meeting:<id>\|session:<id>\|library:<컬렉션>] [-n 10] [--no-rerank] [--fresh]` | `knowledge get <id> [--offset <n>]` | `knowledge status` |

위키를 쓰는 절차가 쓰는 것:

| 커맨드 | 하는 일 |
|---|---|
| `knowledge links <쪽> [-n 5]` · `knowledge links --file <파일>` | 나가는·들어오는 링크(rel 포함)와 링크 없이 가까운 쪽. 쪽은 id·vault 상대 경로·slug, 색인 밖(worktree)의 파일은 --file |
| `knowledge pairs [--min 0.8] [--skip-heading 한계,이어진 쪽] [--per-document]` | 다른 문서의 조각끼리 가까운 쌍 — 겹치는 쪽·가까운 쪽 후보. `--per-document` 면 문서 쌍마다 하나 |
| `knowledge sync [--source wiki] [--wait]` | 방금 쓴 쪽을 지금 색인에 넣는다. 서버는 vault 가 30초 조용해진 뒤에야 저절로 맞춘다. `search --fresh` 는 찾기 전에 맞춘다 |

- `search` 결과는 문서마다 가장 맞는 절 하나와 그 둘레 글이다. `--within` 이면 그 안의 조각이 순위대로 온다. 줄의 `id` 를 `get` 에 그대로 넘기면 절 머리(`## `)가 붙은 전문이 온다. 2만 자가 넘으면 끝에 이어 읽을 `--offset` 이 적힌다.
- 위키 결과에는 파일 경로가 붙는다. 위키 문서를 고칠 때는 그 파일을 연다.
- `--format json` 이면 결과가 `AppKnowledgeSearch`(hits·mode·reranked·note) 모양이다.
- `library` 소스는 다른 앱(soguem-tutor 의 지식 베이스)이 등록한 Markdown 폴더다. 소스를 주지 않으면 찾지 않고, 컬렉션 하나만 찾을 때는 `--within library:<컬렉션>` 이다. 컬렉션 등록·해제는 그 앱이 `knowledge.library.add`·`knowledge.library.remove` 로 한다.

## vault 의 쓰기 도구 (`soguem wiki`)

다른 커맨드처럼 soguem 서버가 돌리고, 다루는 vault 는 CLI 를 부른 폴더의 것이다. 규칙은 vault 루트의 `vault.json` 이고, 루트는 `--vault` 가 없으면 지금 폴더에서 위로 찾는다. extract·transcribe·add 의 진행 줄은 그 자리에서 stderr 로 보인다(`-q` 면 숨는다). 위키 쪽을 쓰는 절차는 같은 팩의 스킬(`soguem-knowledge:vault`·`soguem-knowledge:page-write`)이다 — 여기는 커맨드만 적는다.

| 커맨드 | 하는 일 |
|---|---|
| `wiki check [--no-git]` | 원본·위키 규칙 검사. 위반이 있으면 1 로 끝난다. 위반이 없어야 커밋한다 |
| `wiki index` | 목록 쪽(`wiki/index.html`)을 다시 만든다. 쪽을 더하거나 제목·설명·고친 날을 바꾼 뒤 |
| `wiki verify [<쪽>…] [--all]` | 쪽을 쓴 뒤의 검증 — 규칙(error)·짜임·원본 대조(warn). 쪽을 주지 않으면 HEAD 와 달라진 쪽 |
| `wiki lint [--top 20]` | 사람이 판단할 점검 후보(고아 쪽·원본·제목 언급·한쪽 contradicts·같은 제목·겹치는 쪽·가까운 쪽). 겹침·가까움은 서버에 묻고 서버가 없으면 그 둘만 비운다 |
| `wiki add <파일\|디렉터리\|주소> [--slug …] [--origin …] [--ocr] [--rename <JSON>]` | 원본을 바꿔 `raw/<날짜>-<slug>/` 에 넣고 장부에 한 줄. 파일 이름이 한글이면 `--slug` 를 준다. 다음은 source 쪽을 쓰고 `wiki index` → `wiki check` |
| `wiki extract <파일…> --out-dir <곳>` · `wiki transcribe <파일…> --out-dir <곳>` | 넣지 않고 결과만 — 추출(PaddleOCR-VL)·전사(TinyASR, `--prompt` 에 쉼표로 나눈 고유명사). 첫 실행은 환경을 만드느라 몇 분 걸린다 |
| `wiki setup` | 파이썬 환경과 OCR·전사 모델을 미리 갖추고 LibreOffice·pandoc·poppler·ffmpeg 가 있는지 본다 |
| `wiki hook page --stdin` · `wiki hook git` | 이 팩의 훅 — 쪽을 쓴 직후 검증(PostToolUse)과 vault 의 git 에 커밋 전 `wiki check` 를 까는 것(SessionStart). 손으로는 `wiki hook git` 으로 커밋 훅의 상태를 보거나 깐다 |

## 하지 않는 것

- 코드는 이 검색의 대상이 아니다. 코드는 grep 으로 찾는다.
- 색인의 내용을 고치는 커맨드는 없다. 문서가 바뀌면 서버가 알아서 다시 맞춘다(위키는 vault 가 잠잠해진 뒤, 미팅은 행이 바뀐 뒤). 기다릴 수 없을 때만 `knowledge sync` 다.
