---
name: ui
description: >-
  soguem 디자인 시스템(Midnight·Daylight 두 skin, 잉크 세 단계, 잉크 pill 주 버튼, 4px 눈금, Geist·Pretendard)으로 화면을 만들거나
  고치거나 점검할 때 먼저 읽는다. 데스크톱(soguem 레포의 Tauri 창 `soguem-ui`)과 모바일(soguem 레포 `soguem-pwa` 의 PWA,
  폰·태블릿 웹)을 같이 다룬다 — 같은 토큰·부품 이름 위에 플랫폼마다 다른 장치(포인터·글자 크기·안전 영역·키보드·창 끌기)를 얹는 법,
  부품 고르기, 화면 짜임, 화면의 글, 규칙 ID 로 하는 점검과 점검 스크립트, 다른 레포에 들이는 토큰 CSS 를 담는다.
  "화면 만들어줘", "UI 고쳐줘", "버튼·카드·메뉴·시트 추가", "설정 화면", "다크 모드 색이 이상해", "모바일에서 깨져", "PWA 화면",
  "디자인 리뷰", "디자인 시스템대로 맞춰줘", "토큰 추가", "소금 스타일로" 같은 요청에 쓴다.
  vault 의 위키 쪽은 soguem-knowledge:page-design, 세션 답의 생성 UI 조각은 soguem-genui:master-playbook 이다.
---

# soguem 디자인 (soguem-design:ui)

soguem 의 화면은 디자인 시스템 하나를 같이 쓴다. 정본은 soguem 레포의 `rust/crates/ui-kit` 이고, 폰·태블릿 PWA(`rust/crates/soguem-pwa`)는
그 값을 그대로 옮겼다. 이 스킬은 그 시스템의 말(토큰·부품·규칙)과, 데스크톱과 모바일에서
달라지는 장치를 담는다.

모양은 이미 정해져 있다. 새 미감을 고르지 않는다 — 서체·색·반경을 「더 낫게」 바꾸자는 제안은 사용자가 시스템을 바꾸자고 할 때만 한다.
앱 화면이라 익숙함·훑어 읽힘·밀도·차분함이 표현보다 앞선다.

| 일 | 볼 곳 |
|---|---|
| 화면을 만든다·고친다 | 아래 「작업 순서」 → `references/components.md`·`references/patterns.md` |
| 토큰 값을 찾는다 | 아래 「토큰 한눈에」 → `references/tokens.md`(생성 파일, 두 skin 값 전부) |
| 폰·태블릿 화면이다 | `references/platforms.md` |
| 다른 레포·새 화면에 시스템을 들인다 | `assets/tokens.css` + `references/platforms.md` 「들이기」 |
| 점검(리뷰)한다 | `references/review.md`, `scripts/audit.mjs` |
| 시스템에 토큰·부품을 더한다 | 아래 「시스템을 넓힐 때」 |

## 어느 자리인가 — 먼저 고른다

| 자리 | 무엇 | 쓰는 것 | 먼저 읽을 규칙 |
|---|---|---|---|
| soguem `soguem-ui`·`view-*` | macOS Tauri 창 | `ui-kit` 부품(Dioxus 0.7), `ui-kit/theme/` 토큰(Tailwind 4 유틸리티) | 레포 `CLAUDE.md`, `xtask/tests/support/layers.rs` |
| soguem `soguem-pwa` | 폰·태블릿 PWA | `soguem-pwa/styles/tokens.css`(데스크톱 값을 옮겼다) + 일반 CSS | 레포 `CLAUDE.md`, `tokens.css` 머리 |
| 그 밖의 레포·새 화면 | 무엇이든 | `assets/tokens.css` 를 들이고 부품 해부(`components.md`)대로 짓는다 | — |

이 스킬에서 크레이트 이름으로 시작하는 경로는 soguem 레포(앱 설정의 soguem 레포)의 `rust/crates/` 안의 자리다. `theme/`·`kit/`·`ui/` 는 `ui-kit` 의 것이다. 다른 레포에서 부품의 속을 봐야 하면 거기서 읽는다.

레포 안의 규칙 파일과 테스트가 이 스킬보다 먼저다. 그 레포가 제 디자인 규칙 파일로 다른 값을 정해 두었으면
그 레포 안에서는 그 파일을 따르고, 어긋남이 일을 막으면 사용자에게 알린다. 모르는 레포에서는 스스로 값을 고르지 않고 이 스킬의 값을 쓴다.

## 원칙 — 이름 붙은 규칙

점검할 때 이 이름으로 가리킨다(`references/review.md` 의 ID 와 짝이다).

1. 차분함이 기본 — 쉬는 화면은 조용하다. 손이 필요한 것(실패·사람의 판단을 기다림)만 도드라진다. 망설여지면 뺀다
2. 한 제품 — 있는 토큰·부품·말을 쓴다. 한 번만 쓰는 모양은 버그다. 없으면 공용 자리에 한 번 더하고 어디서나 그것을 쓴다
3. 이름이 역할 — 색·크기는 값이 아니라 토큰 이름으로 칠한다. skin 이 같은 이름을 다시 적어 모양을 바꾼다. 날 hex·`rgb()`·Tailwind 기본 팔레트(`text-gray-500`·`bg-white`)는 skin 이 바꾸지 못한다
4. 잉크 위계 — 위계는 잉크 세 단계(`ink`·`ink-secondary`·`ink-tertiary`)와 글자 단계로 만든다. 회색 hex 나 투명도로 넷째 단계를 만들지 않는다
5. 강조는 드물다 — 강조색(`accent`)은 링크·포커스·켠 것·고른 것에만. 주 동작은 강조색이 아니라 잉크 pill 이고 한 묶음에 하나다
6. 평평한 페이지 — 페이지의 카드는 옅은 면(`card`) 하나거나 1px 선 하나다. 그림자는 떠 있는 것(메뉴·팝오버·창·입력란)에만, 누르는 카드만 올린 동안 한 단계 뜬다. 흐림(`backdrop-blur`)은 없다. 카드 안에 카드를 두지 않는다
7. 선보다 간격 — 묶음은 간격과 묶음 이름으로 가른다. 선은 간격으로 못 가를 때만, 제목 밑에는 긋지 않는다
8. 움직임은 변화를 설명할 때만 — 보이게 될 때(구역을 바꿀 때, 목록·상세가 처음 설 때), 고른 것이 바뀔 때, 새로 들어온 것에만 걸고, 다시 그릴 때(폴링·구독)는 되풀이하지 않는다. 구역 본문과 상세는 8px 올라오며 서고(240ms), 목록 행·카드는 처음 설 때만 40ms 씩 차례로 올라오고(늦춤은 앞 12개까지, 가상 목록과 흐르는 대화에는 걸지 않는다), 상세·탭 내용은 4px 올라오며 바뀌고(180ms), 누르는 카드는 2px 뜨며 화살표가 2px 밀리고(그림자는 올린 동안만), 끝난 표시는 한 번 튀고(220ms), 새로 온 것은 강조색이 한 번 스친다(1.5s). 움직이는 것은 `transform`·`opacity`·색뿐이다. 토큰 시간(올림 120·떠 있는 층 듦 140, 남 100·뜸·바뀜 180·창 200·접기 220·패널·올라옴 240·시트 260·옆 패널 300ms)이고 300ms 를 넘는 것은 첫 실행(`rise` 320ms), 진행 값(500ms), 흘러드는 답의 페이드(600ms), 새 것 비춤(1.5s)뿐, 0 에서 커지지 않는다(97% 에서, 끝남 체크만 40% 에서 튄다), 레이아웃은 미끄러지지 않는다 — 높이가 움직이는 것은 접기(`Collapsible`) 하나다, 줄인 모션을 따른다
9. 모든 상태를 그린다 — 기본·올림·포커스·누름·꺼짐, 빈·로딩·오류, 긴 글·이상한 글, 좁은 폭, 두 skin
10. 같은 말, 다른 장치 — 토큰과 부품의 이름은 플랫폼이 같고, 포인터·글자 크기·안전 영역·창 틀 같은 장치는 다르다. 한 플랫폼의 장치를 다른 쪽에 입히지 않는다(`references/platforms.md`)

## 토큰 한눈에

값은 `references/tokens.md`(soguem 레포 소스에서 지은 표)에 있다. 여기는 자리 → 이름이다. Tailwind 4 화면은 `--color-X` 를 `bg-X`·`text-X`·`border-X` 로 쓴다.

| 칠할 것 | 토큰 |
|---|---|
| 본문 바탕 / 창 틀·사이드바 | `app` / `panel` — 둘은 0.5px `edge` 선에서 만나고 그림자가 없다 |
| 본문 위 옅은 면 / 그 안의 우물·찾기 칸 / 카드 위 컨트롤 | `card` / `inset` / `control` |
| 떠 있는 면(메뉴·팝오버·창·시트) / 입력란 | `menu` / `composer`(+`composer-ring`) |
| 글 | `ink`(본문·이름) · `ink-secondary`(곁글) · `ink-tertiary`(시각·힌트·자리표) |
| 선 | `hairline`(테두리) · `edge`(칸 경계 0.5px) · `line`(묶음 가름, 표의 행) |
| 올림 / 누름 / 고름 | `hover` / `pressed` / `raised`(고른 행·켠 버튼) — 모두 잉크 덧칠이라 어느 면 위에서나 보인다 |
| 강조 | `accent`(채움) · `accent-text`(바탕 위 글) · `accent-ink`(채움 위 글) · `focus`(키보드 고리) |
| 상태 | `success`·`danger`·`warning`·`info` + 채움 위 글 `-ink` + 옅은 면 `-muted`. 진한 채움은 실패와 판단 대기뿐 |
| 한 사람·한 갈래 | `--identity-*`(글·선) + `--tint-*`(옅은 면) |
| 모달 창 뒤 | `scrim` |

| 갈래 | 단계 |
|---|---|
| 글자(크기 / 줄) | key 11/14 · meta 12/16 · body 13/18 · item 14/20 · chat 15/22 · section 17/24 · title 20/26 · code 12/18(고정폭). 폰은 한 단계 크다 |
| 굵기 | 글 415 · 이름·라벨·시각 500 · 제목 600. 700 없음 |
| 반경 | 버튼·pill·칩·아바타 full · 메뉴 행 6 · 입력·컨트롤 8 · 카드·메뉴·사이드바 행·입력란 12 · 창 14 · 말풍선 18 · (폰) 아래 시트 34 |
| 간격 | 4px 눈금(2·4·6·8·12·16·20·24·32·40·48) |
| 컨트롤 높이 | 24·28·32·36(버튼 기본 32). 손가락은 32·36·40·44(soguem PWA), 누르는 자리 44 |
| 아이콘 | lucide, 행·메뉴 16px · 12~13px 글 옆 14px · 꺾쇠 12px, 선 1.9(폰 1.75) |
| 움직임 | 올림 120ms · 누름 풀림 160ms · 떠 있는 층 듦 140, 남 100ms · 창 200ms · 접기 220ms · 패널 240ms · 옆 패널 300ms. 등장은 차례 `duration-stagger` 40ms · 카드 뜸 `duration-lift` 180ms · 내용 바뀜 `duration-swap` 180ms · 끝남 체크 `duration-check` 220ms · 올라옴 `duration-rise` 240ms · 진행 값 `duration-ring` 500ms · 새 것 비춤 `duration-flash` 1.5s. 곡선은 자리 잡기 `ease-settle`(0.2, 0, 0, 1) · 접기·옆 패널 `ease-fold`(0.32, 0.72, 0, 1) · 물러남 `ease-exit`(0.4, 0, 1, 1) · 옮김 `ease-move`(0.22, 1, 0.36, 1) · 튐 `ease-overshoot`(0.34, 1.56, 0.64, 1) · 비춤 `ease-glow`(0.33, 0, 0.2, 1) |

## 부품 고르기 — 있는 것부터

soguem 레포에서는 부품을 쓴다. 다른 레포에서는 같은 클래스 이름(`.ui-*`)과 해부(높이·반경·면)를 옮긴다. 목록과 `file:line` 은 `references/components.md`.

| 필요 | soguem(`ui-kit`) | 클래스·해부 |
|---|---|---|
| 버튼 | kit `Button` — `default`(씻은 pill)·`primary`(잉크 pill)·`ghost`·`danger`·`link`, 크기 md 32·sm 28·xs 24 | `.ui-button` `-primary` `-ghost` `-danger` `-md` `-sm` `-lg` |
| 아이콘만 있는 버튼 | kit `IconButton`(`label` 이 툴팁이자 접근성 이름) | `.ui-icon-button` |
| 상태·분류 라벨 / 누르는 칩 | kit `Chip`(role) · ui `Badge` / `.ui-pill` | `.ui-chip[data-tone]` / `.ui-pill` |
| 글·제목 | ui `Text`(type: body·label·supporting·large·code) · `Heading` | 글자 단계 토큰 |
| 한 줄·여러 줄 입력, 찾기 칸 | kit `TextField`·`TextArea`·`SearchField` | `.ui-input` > `.ui-input-control` |
| 여럿 가운데 하나 | kit `Select`(네이티브 `<select>` 금지) | 단추 + `role="listbox"` 판 |
| 켜고 끄기 / 체크·라디오 | kit `Toggle` / ui `CheckboxInput`·`RadioList` | `.ui-switch[aria-checked]` / `.ui-check` |
| 갈래 단추 / 밑줄 탭 | ui `SegmentedControl` / kit `Tabs` | `aria-pressed` 줄(고른 것 `raised`) / `role="tablist"`. 고른 표시(`.ui-indicator`)가 미끄러져 옮겨 간다 |
| 메뉴(단추·우클릭·⋯) | kit `Menu`·`ContextMenu`, ui `MoreMenu` | `.menu-surface` + `.ui-menu-row` |
| 창 / 확인 | kit `Dialog` / `ConfirmDialog`(되돌릴 수 없으면 `danger` — 위험 채움에 [취소]가 포커스) | `.ui-modal` + `.ui-scrim` |
| 툴팁 | `title` 속성(앱 뿌리의 `TooltipHost` 가 띄운다) | `.ui-tooltip`(뒤집은 면) |
| 카드 / 빈 자리 | kit `Card`(cream·outline) / kit `Empty`(한 줄 + 동작 하나) | `bg-card rounded-xl` |
| 목록 행 / 묶음 머리 | kit `ListRow` · ui `Item` / kit `ListGroupHeader` | 반경 12, compact 30px 안팎, 올림 `hover` 고름 `raised` |
| 탭의 머리 / 목록-상세 | kit `PageHeader` / `ListDetail`·`ListColumn`(880px)·`DetailColumn` | — |
| 설정 행 | `FormRow`·`ToggleRow`(`form.rs`) | 라벨 왼쪽 칸, 컨트롤 오른쪽 |
| 상태 점·도는 표시·진행·뼈대 | kit `StatusDot`·`Spinner`·`ProgressBar`·`ProgressRing`, ui `Skeleton` | `.ui-status-dot`·`.ui-spinner`·`.ui-progress`·`.ui-ring`·`.ui-skeleton` |
| 하는 중인 글 / 나중에 든 카드 묶음 | `.ui-breathe` / `Appear`(`index` 로 차례를 준다) | 숨 쉬는 글(투명도 0.45 ↔ 1, 1.8s) / 카드마다 40ms 씩 늦게, 다 합쳐 300ms 안 |
| 처음 설 때 차례로 올라오기 / 내용 바뀜 | ui `RiseScope`·`Rise`(목록·상세 열과 `Item`·카드는 이미 건다) / `Swap`·`DetailColumn` 의 `swap`·탭의 `panel` | `.ui-rise` + `--ui-i`(40ms 씩, 앞 12개) / `.ui-swap`(4px, 180ms) |
| 누르는 카드의 뜸 / 새로 온 것 / 끝난 표시 | ui `ClickableCard` / `use_fresh` + `ListRow` 의 `fresh` / `use_pop`·`StatusDot` | `.ui-lift` + `.ui-nudge`(2px) / `.ui-flash`(1.5s 한 번) / `.ui-check-pop`(220ms) |
| 대화(말풍선·입력란) | ui `ChatLayout`·`ChatMessage`·`ChatComposer` | 말풍선 18, 입력란 12 + 링 + `shadow-composer` |
| 코드·마크다운 | ui `CodeBlock`·`Code` · `Markdown` | `.ui-code-chip`, `tok-*` |

- 부품이 크기·굵기·반경·색을 정한다. 부품에 글자·색 클래스를 더하지 않는다 — 자리(여백·늘어남)만 화면이 잡는다
- 버튼·입력의 이름(`label`)은 늘 글자다. 아이콘만 있는 버튼도 이름이 있다
- 한 묶음에 주 버튼(`primary`)은 하나다. 되돌릴 수 없는 동작만 `danger` 다

## 플랫폼 — 같은 말, 다른 장치

| 갈래 | 데스크톱(Tauri, 마우스·트랙패드) | 모바일(폰·태블릿 PWA, 손가락) |
|---|---|---|
| 올림 | `:hover` 가 있다 | 없다 — 올려야 보이는 것을 두지 않는다. 손으로 쓴 `:hover` 는 `@media (hover: hover)` 안에 |
| 컨트롤 | 24·28·32·36 | 32·36·40·44(soguem PWA), 그려진 것이 작아도 누르는 자리 44px |
| 글자 | px 단계, 본문 13 · 대화 15 | rem 단계(iOS 글자 크기를 따름), 본문 14 · 대화 16(soguem PWA). 입력칸은 16px 아래로 내리지 않는다 |
| 틀 | 사이드바(`panel`) + 본문(`app`), 빈자리는 창 끌기, 접으면 76px(신호등 폭) | 좁으면 사이드바 ↔ 본문 한 칸씩, 안전 영역·키보드 높이 안에 짓는다 |
| 떠 있는 것 | 닻에 붙는 메뉴·팝오버, 가운데 창 | 아래 시트(soguem PWA 반경 34)와 시트 메뉴, 넓은 화면만 가운데 창 |
| 스크롤 | 8px 막대(쉬면 2px 줄) | 막대 숨김, 칸마다 `overscroll-behavior: contain`, 페이지는 튀거나 확대되지 않는다 |
| 키보드 | ⌘ 단축키, 도구 막대·목록은 화살표 | 외장 키보드도 같게, 뒤로 제스처는 맨 위 층(시트·메뉴·페이지)을 닫는다 |

갈래를 화면 폭이 아니라 입력으로 가른다 — `(hover: hover) and (pointer: fine)` 이면 마우스 높이, 아니면 손가락 높이. 자세한 장치·코드는 `references/platforms.md`.

## 화면의 글

글도 디자인이다. 차분하고 일 잘하는 동료가 말하듯 쓴다.

- 화면의 문장은 합쇼체(「~합니다」「~해 주십시오」)이고 느낌표·홍보 말이 없다
- 버튼은 하는 일을 짧게 말한다: 「취소」「닫기」「다음」「더 보기」. 더 묻고 나서 하는 동작은 끝에 「…」 하나(「버리기…」)
- 빈 자리는 한 줄과 동작 하나다: 「아직 커밋이 없습니다.」 + 힌트 한 줄. 그 자리를 위한 그림을 그리지 않는다
- 오류는 무엇이 일어났는지와 다음에 할 일을 말한다. 코드만 보이지 않고 탓하지 않는다
- 코드가 부르는 이름 대신 사람이 아는 말을 쓴다. 「곧 나옵니다」 같은 약속은 하지 않는다
- 제목·행은 한 줄이고 넘치면 자르되 전문을 닿게 둔다(`title`·연 화면). 본문은 접는다. 한국어는 낱말 안에서 줄을 바꾸지 않는다(`word-break: keep-all`)

## 작업 순서

```
- [ ] 1. 자리를 고르고(위 표) 그 레포의 규칙 파일을 읽었다
- [ ] 2. 필요한 것마다 있는 부품을 찾았다(components.md, soguem 레포는 점검 화면 `#/kit/fixture`)
- [ ] 3. 토큰 이름으로만 칠했다 — 날 색·표 밖의 크기·반경 없음
- [ ] 4. 모든 상태를 그렸다(원칙 9) — 빈·로딩·오류, 긴 글, 좁은 폭, 두 skin
- [ ] 5. 플랫폼 장치를 맞췄다(platforms.md 의 점검 목록)
- [ ] 6. 점검 스크립트와 레포 검사가 통과한다
- [ ] 7. 두 skin 과 두 폭에서 눈으로 봤다
```

6번: `node <이 스킬 폴더>/scripts/audit.mjs <바꾼 파일·폴더…>` 가 규칙 ID 와 `file:line` 을 낸다(bun 도 된다). 걸린 줄은 고치거나, 까닭이 있으면
그 줄에 `design-ok: <규칙 ID> <까닭>` 주석을 단다. soguem 레포는 이어서 `rust/` 에서 `cargo test -p ui-kit` 과 `cargo clippy --workspace --all-targets`.

7번: soguem 레포는 개발 서버(`.claude/launch.json` 의 client, 5173)를 띄워 화면과 점검 화면 `#/kit/fixture/light`·`#/kit/fixture/dark` 를 찍는다.
폰 화면은 390×844 와 320 폭, 키보드가 올라온 모습까지 본다. 스크린숏은 배치를 확인할 뿐 제스처(스와이프·길게 누름)는 확인하지 못한다 — 확인하지 못한 것은 그렇다고 보고한다.

## 점검(리뷰)

`references/review.md` 의 규칙 표로 본다. 한 줄에 하나씩 `file:line — 규칙 ID — 무엇이 어긋났고 무엇으로 바꾸는지` 로 낸다. 스크립트가 잡는 것(날 색·네이티브 select·표 밖의 크기·blur·멈추지 않는 반복)은
스크립트에 맡기고, 사람이 봐야 하는 것(주 버튼 둘, 카드 안 카드, 색만으로 말하는 상태, 빠진 상태, 플랫폼 장치)을 읽는다. 레포 검사가 이미 막는 것은 다시 적지 않는다.

## 시스템을 넓힐 때

- 새 토큰은 두 skin 에 다 넣는다(soguem 레포의 `theme/skins.css`). 글자는 놓이는 모든 면 위에서 4.5:1, 포커스 고리는 3:1 — `ui-kit/tests/skins.rs` 가 잰다.
  넣은 뒤 `rust/` 에서 `cargo xtask design-tokens` 로 이 스킬의 `references/tokens.md`·`assets/tokens.css` 를 다시 짓는다(`xtask/tests/design_tokens.rs` 가 묶는다)
- 새 부품은 부품층(`ui/`)에 한 번 짓고 모양은 `theme/components.css` 의 `.ui-*` 클래스 하나로, 이 앱의 기본값은 `kit/` 에 건다. 점검 화면(`ui-kit/src/gallery.rs`)에 전 상태를 늘어놓는다
- 화면 하나만 쓰는 그래프·타일은 그 화면의 CSS 에 토큰으로 그린다(예: `view-usage/styles/usage.css` 의 계열 색 — 색각 검증 값과 까닭을 주석에 남겼다)
- soguem PWA·다른 레포로 옮길 때는 값을 다시 고르지 않고 `assets/tokens.css`(또는 그 레포의 토큰 파일)의 이름과 값을 그대로 쓴다
