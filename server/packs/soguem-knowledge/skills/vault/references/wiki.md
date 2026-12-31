# 위키(wiki/) 쪽 규칙

위키는 Claude 가 쓰고 사람이 브라우저로 읽는 시맨틱 HTML 이다. 인라인 CSS·JS 없이 vault 의 스타일시트 한 장(`wiki.stylesheet`, 지금 vault 는 `wiki/kb.css`)만 건다. 그 스타일시트는 토큰과 컴포넌트를 갖춘 디자인 시스템이고, 쪽에서 컴포넌트를 고르는 법과 시스템을 넓히는 법은 soguem-knowledge:page-design 스킬이다. 검사(`soguem wiki check`)가 읽는 값은 vault 루트의 `vault.json` 의 `wiki` 다. 이 문서는 검사가 강제하는 규칙의 뜻이고, 쪽을 어떻게 쓰는지(쪽 틀·판단 기준·검증)는 soguem-knowledge:page-write 스킬이다.

## 쪽 종류와 자리

갈래와 그 폴더는 `wiki.types`(kb:type → `wiki/` 아래 폴더)다. 지금 vault 는 넷이다.

| kb:type | 자리 | 쓰는 것 |
|---|---|---|
| source | `wiki/sources/` | 원본 하나의 요약. 무엇인지, 핵심 주장, 쪽 번호·시각이 붙은 인용 |
| entity | `wiki/entities/` | 사람·조직·제품·도구·프로젝트 |
| concept | `wiki/concepts/` | 개념·방법·용어 |
| synthesis | `wiki/syntheses/` | 여러 쪽을 엮은 비교·분석, 다시 쓸 만한 질문의 답 |

- 파일 이름은 영문 소문자·숫자·하이픈 slug 에 `.html` 이다(`wiki.slug`, 예: `hybrid-search.html`). 한글 제목은 `<title>` 과 `<h1>` 에 쓴다. 파일 이름에 한글을 쓰지 않는 이유는 macOS 의 NFD 정규화가 git 경로를 어긋나게 하기 때문이다.
- `wiki/index.html` 은 `soguem wiki index` 가 만든다. 손으로 고치지 않는다.

## 머리

`soguem wiki check` 가 아래를 요구한다. meta 이름은 `wiki.meta`, 필수 meta 는 `wiki.requiredMeta` 다. 지금 vault 의 이름(kb:type·kb:created·kb:updated·kb:raw)으로 적는다.

- `<html lang>`(`wiki.lang`), `<meta charset="utf-8">`, 비지 않은 `<title>`
- `<meta name="description">` 한 줄 요약. index 와 검색 결과에 그대로 나온다
- `<meta name="kb:type">`. 폴더와 같아야 한다
- `<meta name="kb:created">`, `<meta name="kb:updated">`. YYYY-MM-DD, 고칠 때마다 updated 를 바꾼다
- source 쪽(`wiki.sourceType`)은 `<meta name="kb:raw" content="<원본 디렉터리>">`. 여럿이면 공백으로 나눈다
- 스타일시트 링크 `<link rel="stylesheet" href="../kb.css">`

## 본문

- 본문은 `<article>` 안에 쓴다. 블록 요소는 한 줄에 하나씩 둬서 git diff 가 줄 단위로 읽히게 한다.
- 허용 태그와 속성은 `wiki.html.tags` 다. `div`·`span`·`style`·`script`·`iframe` 과 `style=`·`on*=` 는 안 된다.
- `class=` 는 스타일시트의 선택자에 나오는 것만 받는다(검사가 스타일시트를 읽는다). svg 안에서는 `wiki.html.svg.classes` 만, `<code>` 는 `wiki.html.codeClass`(`language-*`)도 받는다. 없는 모양은 쪽이 아니라 스타일시트에 컴포넌트로 더한다.
- 표는 `<table>` 로 쓴다. 표 구조를 HTML 로 줄 때 LLM 이 가장 안정적으로 읽는다.
- 그림은 `raw/` 의 파일을 `<figure><img alt="…"></figure>` 로 건다. 위키에 이미지를 따로 두지 않는다.
- 도표는 `<figure>` 안의 인라인 `<svg>` 로 그리고 그림이 말하는 것을 `<figcaption>` 에 쓴다. 그리는 법은 soguem-knowledge:page-diagramming 스킬이다. svg 안의 글은 검색 조각에 들지 않으니(soguem 지식 검색의 청커가 svg 를 건너뛴다) 찾을 말은 figcaption 과 본문에 둔다. svg 안의 태그·속성은 `wiki.html.svg.tags` 이고, `fill`·`stroke` 의 값은 `wiki.html.svg.paint` 에 맞아야 한다. 색은 `class="primary"`·`class="muted"` 로 주고 스타일시트가 두 테마에 맞게 칠한다.

## 링크와 관계

- 안쪽 링크는 상대 경로다(`../concepts/hybrid-search.html`, `../../raw/20260101-sample-paper/sample-paper.md`). 가리키는 파일이 있어야 한다.
- 관계는 `<a rel="…">` 로 적는다. 어휘는 `wiki.rels` 뿐이다. rel 이 없는 링크는 언급이다. 어휘마다의 뜻과 고르는 법은 soguem-knowledge:page-write 의 `references/judgment.md` 「rel 고르기」다.
- 주장에는 근거 source 쪽 링크를 단다. 원본의 자리를 가리킬 때는 쪽 번호나 시각을 글로 적는다.
- 두 쪽의 주장이 어긋나면 `rel="contradicts"` 로 서로 잇고 어디가 어긋나는지 본문에 쓴다. 낡은 주장은 지우지 않고 `<del>` 로 긋고 새 쪽에 `rel="supersedes"` 를 단다.

## 하위 vault

`vault.json` 의 `vaults`(이름 → vault 루트 기준 폴더)는 이 vault 안에 둔 다른 vault 다. 보통 git submodule 이고, 그 폴더에 자기 `vault.json`·`raw/`·`wiki/` 가 있다.

- 하위 vault 는 혼자서 검사를 통과해야 한다. 하위 vault 의 쪽은 바깥 vault 의 쪽·원본으로 링크하지 않는다.
- 바깥 vault 의 쪽은 하위 vault 의 쪽을 상대 경로로 링크한다(`../../shared/wiki/sources/x.html`). 하위 vault 의 원본을 근거로 한 문장은 하위 vault 의 쪽에 쓰고, 바깥 쪽에는 그 쪽으로 가는 링크만 둔다.
- 검사는 하위 vault 가 받아져 있으면 그 링크의 파일을 보고, 비어 있으면(git worktree 는 submodule 을 비운 채 만든다) 건너뛴다.
- 지식 검색은 하위 vault 의 위키도 색인에 넣는다. id 는 바깥 vault 기준 경로다(`wiki:shared/wiki/sources/x.html`).
- 하위 vault 의 원본과 쪽은 그 폴더 안에서 다룬다. 그 안에서 부른 `soguem wiki` 는 하위 vault 의 `vault.json` 을 찾는다. 하위 vault 에 커밋한 뒤 바깥 vault 에서 submodule 포인터를 올리는 커밋을 따로 한다.
