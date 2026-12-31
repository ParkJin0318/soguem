# 플랫폼 — 같은 말, 다른 장치

토큰과 부품의 이름(말)은 데스크톱과 모바일이 같다. 포인터·글자 크기·창 틀·안전 영역·키보드(장치)는 다르다.
한 플랫폼의 장치를 다른 쪽에 입히지 않는다 — 폰에 올림 상태를 기대하거나, 데스크톱 창에 시트·탭 막대를 세우지 않는다.

근거는 실제로 도는 두 화면이다: soguem 데스크톱 앱(Tauri), soguem PWA(데스크톱 토큰을 폰에 옮기고 손가락만큼 키운 것, 2026-11-27).
웹 일반의 규칙은 Vercel Web Interface Guidelines 와 Apple HIG 의 값과 같다(누르는 자리 44pt, 입력 16px).

## 차례

- [입력으로 가른다](#입력으로-가른다)
- [데스크톱 — Tauri 창](#데스크톱--tauri-창)
- [모바일 — 폰·태블릿 PWA](#모바일--폰태블릿-pwa)
- [들이기 — 새 레포·새 화면](#들이기--새-레포새-화면)
- [점검 목록](#점검-목록)

## 입력으로 가른다

갈래는 화면 폭이 아니라 주 포인터로 가른다. 키보드를 단 아이패드는 마우스 화면이고, 좁은 데스크톱 창은 여전히 마우스 화면이다.

| 질의 | 뜻 | 쓰는 것 |
|---|---|---|
| `(hover: hover) and (pointer: fine)` | 마우스·트랙패드가 주 포인터 | 데스크톱 컨트롤 높이, 손으로 쓴 `:hover` 규칙 |
| `(hover: none) and (pointer: coarse)` | 손가락이 주 포인터 | 누르는 컨트롤의 글 선택·길게 누름 메뉴 끄기, 입력 16px |
| `<html data-platform="mobile">` | 폰 앱(PWA) | 폰 글자 단계(`assets/tokens.css` 의 플랫폼 층) |
| `prefers-reduced-motion: reduce` | 줄인 모션 | 시간 토큰이 0, 옮겨 가거나 커지는 것은 바로 끝 모습 |

- Tailwind 의 `hover:` 는 이미 `@media (hover: hover)` 안이다. CSS 파일에 손으로 쓴 `:hover` 도 그 안에 둔다 — 아니면 탭한 뒤 올림 면이 남는다
- 올림 면이 있는 컨트롤은 누름 면(`:active` → `pressed`)도 있다. 폰은 누름만 본다
- 넓은 화면에서 칸을 나란히 세우는 것은 폭 질의로 해도 된다(soguem PWA 의 사이드바 + 본문). 컨트롤 크기와 올림은 폭으로 가르지 않는다

## 데스크톱 — Tauri 창

| 갈래 | 규칙 | 자리 |
|---|---|---|
| 틀 | 왼쪽 사이드바(`panel`) + 오른쪽 본문(`app`), 0.5px `edge` 선에서 만난다. 그림자·창 칸의 반경 없음 | `ui/shell.rs` |
| 사이드바 | 기본 280px, 끌거나 손잡이 포커스 + ←→ 로 폭을 바꾸고 기기에 남긴다. 접으면 76px(신호등 폭) 아이콘 줄 | `ui/shell.rs` 머리 |
| 창 끌기 | 머리·사이드바의 빈자리는 끌기 자리(`-webkit-app-region: drag`). 떠 있는 것(`dialog`·`[popover]`·`.floating`)은 `no-drag` — 안 그러면 위에 뜬 글자를 눌러도 창만 끌린다 | `theme/base.css` |
| 글 선택 | 본문이 아닌 곳은 끌어도 선택되지 않는다(`user-select: none`, `cursor: default`). 입력·대화 글·코드만 선택된다(`.selectable`) | `theme/base.css` |
| 스크롤 막대 | 홈 폭 8px, 쉬는 동안 2px 줄, 가리키면 6px pill | `theme/base.css` |
| 포커스 | 키보드로 옮길 때만 2px `focus` 고리(간격 2px). 메뉴 행은 올림 면으로, 글 칸은 제 테두리 색으로 보인다. 지운 자리에는 대신할 것을 둔다 | `theme/base.css` |
| 키보드 | 메뉴 ↑↓·Home·End·글자 찾기·Enter·Esc, 도구 막대 roving tabindex, 나무·달력은 APG 패턴, 상세 → 목록 ⌘[. Esc 는 맨 위 층 하나만 닫는다 | `ui/overlay/menu.rs`·`ui/layout/toolbar.rs`·`list_detail.rs` |
| 탭 | 한 번 연 탭은 부수지 않고 숨긴다(`.section[hidden]` 은 `visibility: hidden`, inert). 넘침은 `overflow: clip` | `theme/base.css` |
| 반복 | 창이 뒤로 가거나(`data-window-idle`) 탭이 숨으면 끝없이 도는 애니메이션이 멈춘다(`--loop-play-state`) — 2026-11-12 실측 렌더러 35% → 2% | `theme/base.css` |
| 폭 | 목록·설정 같은 페이지는 가운데 한 열(`ListColumn` 880px, 안쪽 여백 `--page-gutter`), 대화는 `--chat-column-max`(52rem) | `list_detail.rs`·`ui/chat.rs` |
| skin | 설정의 화면 모드 → `<html data-skin>`. `system` 이면 맥을 따라 바로 바뀐다. 첫 그림 전에 직전 값으로 뜬다(`apply_stored_theme`), 껍데기 창 배경·신호등도 같은 모드 | `ui-base/src/theme.rs` |
| 글자 | px 단계(본문 13, 대화 15). 굵기 415·500·600 | `theme/tokens.css` |

## 모바일 — 폰·태블릿 PWA

### 문서와 뷰포트

- `<meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover">` — soguem PWA 는 `interactive-widget=resizes-content` 도 단다.
  `user-scalable=no`·`maximum-scale=1` 로 확대를 막지 않는다
- `<meta name="theme-color">` 를 skin 마다 바탕(`app`) 색으로 둘 둔다(`media="(prefers-color-scheme: light|dark)"`). 매니페스트의 `theme_color`·`background_color` 도 같은 색
- 앱은 고정된 틀이다 — 페이지는 스크롤·튐·확대가 없고 안의 칸만 스크롤한다(`overflow-y: auto; overscroll-behavior: contain`). 화면보다 넓은 것이 없다
- `html { -webkit-text-size-adjust: 100%; -webkit-tap-highlight-color: transparent; overscroll-behavior: none }`, 스크롤 막대는 그리지 않는다(스크롤은 된다)
- 높이는 `100dvh` 가 아니라 보이는 높이(`--app-height`, `visualViewport` 로 잰다)다. iOS 는 키보드가 올라와도 레이아웃 뷰포트를 줄이지 않는다
  (soguem PWA `soguem-pwa/src/hooks.rs` 의 `use_visual_viewport_height` — 입력에 초점이 없으면 창 높이와 견줘 큰 쪽, 키보드가 있으면 `data-keyboard`)

### 글자

- `html { font: -apple-system-body }` 와 `data-platform="mobile"` 이면 글자 단계가 iOS 글자 크기(Dynamic Type)를 끝까지 따른다. 기본(Large)에서 본문 14, 대화 16 — 데스크톱보다 한 단계 크다
- 틀(사이드바·머리·도크·알림)은 가장 큰 일반 크기에서 멈춘다 — soguem PWA 는 `.chrome` 에서 `--rem: calc(min(1rem, 23px) * var(--text-scale))` 로 단계를 다시 적는다. 본문(대화)은 끝까지 커진다
- 입력칸은 16px 아래로 내리지 않는다 — iOS Safari 가 초점에서 화면을 키운다(`font-size: max(16px, var(--text-body))`). 일부러 크게 둔 칸(이름 바꾸기 제목)만 예외
- 한국어는 낱말 안에서 줄을 바꾸지 않는다(`word-break: keep-all; overflow-wrap: break-word`)

### 누르기

- 누르는 자리는 44×44px 이상이다. 그려진 컨트롤이 작으면(24~32px 버튼, 스위치, pill) 누르는 자리만 넓힌다 — 투명 `::after` 나 안 여백. 넓힌 자리는 컨트롤의 `overflow: hidden`·`truncate` 를 넘지 못하니 라벨은 컨트롤 안에서 자른다
- 컨트롤 높이는 역할 토큰(`--control-sm` 32 · `--control-md` 36 · `--control` 40 · `--control-lg` 44, soguem PWA)이고 목록·사이드바 한 줄은 `--row`(44). 누르는 것 사이는 8px 이상
- 올려야 보이는 것을 두지 않는다 — 컨트롤은 보이거나 메뉴 안에 있다. 남은 `group-hover:` 드러남은 손가락 규칙(`pointer: coarse` 에서 늘 보임)과 `focus-visible`·`focus-within` 규칙을 짝으로 단다(soguem 레포 `useContainerReveal`)
- 누르는 컨트롤은 글이 선택되거나 길게 누름 메뉴가 뜨지 않는다(`user-select: none; -webkit-touch-callout: none`, `@media (hover: none) and (pointer: coarse)` 안). 대화 글·입력·코드는 선택된다
- 누름 반응은 바로 온다 — 누름 면 120ms, 버튼 98% 로 줄어듦(줄인 모션이면 그대로)
- 제스처로만 되는 동작은 없다 — 스와이프로 지우기는 메뉴·단추로도 된다

### 틀과 안전 영역

- 노치·홈 막대·키보드를 비켜 선다: 가장자리 여백 `--pad-l`·`--pad-r`(`max(16px, env(safe-area-inset-*))`), 위 `--safe-top`, 아래 `--safe-bottom`. 키보드가 올라오면 아래 안전 영역을 비우고 입력란이 키보드에 붙는다
- 상태 막대 자리에 화면 너비의 불투명 띠(바탕색)를 둔다 — iOS 26 부터 홈 화면 앱은 상태 막대 밑을 시스템 blur 로 덮는다. WebKit 은 맨 위에 걸린 화면 너비 90% 넘는 단색 고정 요소가 있으면 그 색으로 바꾼다(soguem PWA `layout.css` 의 `.top-edge`)
- 머리 막대는 바탕(`app`) 단색이다 — 아래로 지나가는 것이 비치지 않는다. 흐림·반투명 막이 없다
- 짜임: 넓으면 사이드바(`panel`) + 본문(`app`) 나란히, 좁으면 한 칸씩(사이드바 ↔ 본문은 짧게 미끄러져 든다, soguem PWA)
- 바닥에 고정한 것(탭 막대·도크·입력란)만큼 스크롤 칸의 끝에 여백을 둔다(soguem PWA 는 `--dock-h`). 마지막 행이 가려지지 않는다
- 시스템 뒤로 제스처는 맨 위 층(시트·메뉴·위에 연 페이지)을 닫는다

### 떠 있는 것

- 둥근 단추에서 여는 메뉴·짧은 고르기는 아래 시트다. soguem PWA 는 반경 `--radius-sheet` 34(기기 모서리)에 `--duration-panel` 240ms 로 미끄러져 든다. 하위 메뉴는 같은 시트의 둘째 쪽
- 시트·메뉴는 상태 막대와 홈 막대까지 화면 전체를 가린다 — `#root` 밖(body)에 그리고 제 위아래를 안전 영역만큼 띄운다. 키보드 위에서 끝난다
- 시트의 몸은 `overscroll-behavior: contain`, 아래 여백은 `max(16px, calc(var(--safe-bottom) - 8px))`
- 넓은 화면에서는 시트 대신 가운데 창(반경 14)이다 — soguem PWA 는 폭(`min-width: 900px`, `sheet.css`)으로 가른다. 폭으로 가르는 것은 짜임이라 된다(컨트롤 크기·올림은 입력으로)
- 답·카드에서 여는 폼·미리보기는 가운데 상자가 아니라 화면 전체 페이지다

### 그 밖

- 아이콘은 lucide, 선 굵기 1.75(폰). 둥근 단추 안 18~20px, 탭 막대 22px
- 대화 입력과 대화 글에는 `dir="auto"` — 섞인 방향의 글이 바르게 읽힌다
- 외장 키보드와 VoiceOver 의 쓸어 넘기는 차례로도 다 된다. 포커스는 내내 보인다
- 확인 폭은 390×844, 그리고 320·430 폭, 가로 모드. 키보드가 올라온 모습을 본다

## 들이기 — 새 레포·새 화면

1. `assets/tokens.css` 를 그 레포에 복사해 들인다. 생성 파일이라 값을 고치지 않는다 — 다시 받을 때 덮어쓴다
2. 서체를 싣는다: Geist Variable·Geist Mono Variable(`@fontsource-variable/geist`·`geist-mono`)과 Pretendard Variable(woff2, `font-display: block`). 셋 다 OFL 이다
3. `<html>` 에 skin 을 건다 — `data-skin="daylight|midnight"`(설정을 따르면 스크립트가 건다), 적지 않으면 기기의 다크 모드를 따른다. 폰 앱이면 `data-platform="mobile"` 과 `font: -apple-system-body`
4. 바탕: `body { background: var(--color-app); color: var(--color-ink); font-family: var(--font-sans); font-size: var(--text-body); line-height: var(--text-body--line-height); font-weight: var(--font-weight-normal); -webkit-font-smoothing: antialiased }`,
   `:focus-visible { outline: 2px solid var(--color-focus); outline-offset: 2px }`, `::selection { background: color-mix(in oklab, var(--color-accent) 45%, transparent) }`, `time, [data-tabular] { font-variant-numeric: tabular-nums }`,
   `code, kbd, pre { font-family: var(--font-mono) }`, lucide 아이콘의 선 굵기
5. 부품은 `components.md` 의 「클래스 해부」대로 `.ui-*` 이름을 같이 쓴다. 손가락 화면은 높이를 역할 토큰으로 쓴다
6. Tailwind 4 로 유틸리티(`bg-panel`·`text-ink-secondary`)를 쓰려면 soguem 레포의 `theme/tokens.css` 처럼 `@theme static` 에 같은 이름과 Daylight 값을 적고(`--color-*: initial` 로 기본 팔레트를 지운다)
   skin 은 층 밖의 `[data-skin]` 블록에 둔다
7. 새 토큰을 그 레포에서만 더하면 시스템이 갈라진다 — 두 skin 값과 대비를 soguem 레포에 먼저 더하고 다시 받는다

## 점검 목록

데스크톱:

```
- [ ] 두 skin(점검 화면 #/kit/fixture/light·dark 와 바꾼 화면)
- [ ] 좁은 창(사이드바를 편 채 본문이 가장 좁을 때)에서 잘리거나 겹치지 않는다
- [ ] 키보드만으로 다 된다, 포커스가 보인다, Esc 가 맨 위 층만 닫는다
- [ ] 빈자리 끌기가 되고 떠 있는 것의 글자는 눌린다
- [ ] 끝없이 도는 것에 --loop-play-state 를 달았다
```

모바일:

```
- [ ] 390×844·320·430 폭, 가로, 키보드가 올라온 모습
- [ ] 누르는 자리 44px, 누르는 것 사이 8px, 올려야 보이는 것 없음
- [ ] 입력칸 16px 이상, 확대를 막지 않았다
- [ ] 노치·홈 막대·키보드에 가리지 않는다, 상태 막대 자리가 바탕색이다
- [ ] 시트·메뉴가 화면 전체를 가리고 뒤로 제스처로 닫힌다
- [ ] 글자 크기를 가장 크게 해도 틀이 무너지지 않는다
- [ ] 스크린숏으로 못 보는 것(제스처·길게 누름·키보드 전환)은 기기에서 봤거나, 못 봤다고 적었다
```
