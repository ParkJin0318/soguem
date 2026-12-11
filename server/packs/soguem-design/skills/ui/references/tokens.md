# 토큰

> 생성 파일이다 — 손으로 고치지 않는다. 정본은 soguem 레포의 `client/core/designsystem/theme/tokens.css`·`skins.css` 이고,
> 값을 바꾸면 `bun server/scripts/design-tokens.ts` 로 이 파일과 `assets/tokens.css` 를 다시 짓는다(`tests/design-pack.test.ts` 가 묶는다).

이름이 곧 역할이다. 화면은 값이 아니라 이 이름으로만 칠한다 — skin 이 같은 이름을 다시 적어 모양을 바꾼다.
색 토큰 `--color-X` 는 Tailwind 4 유틸리티 `bg-X`·`text-X`·`border-X` 로도 쓴다. 「—」 는 유틸리티가 없어 CSS 에서 `var(--…)` 로 읽는 토큰이다.
Tailwind 가 없는 화면은 `assets/tokens.css` 한 장을 들이면 같은 이름이 선다.

## 차례

- [색 — skin 마다 다르다](#색--skin-마다-다르다)
- [모양 — skin 과 무관하다](#모양--skin-과-무관하다)
- [플랫폼 층 — 손가락과 폰](#플랫폼-층--손가락과-폰)

## 색 — skin 마다 다르다

Daylight 는 라이트, Midnight 는 다크다. `<html data-skin="daylight|midnight">` 가 고르고, 어느 요소든 제 아래에 skin 을 열 수 있다.

### 면

본문은 `app`, 창 틀·사이드바는 `panel`(`frame` 은 창 틀 자리의 같은 값). 본문 위의 옅은 면은 `card`, 그 안의 우물(찾기 칸)은 `inset`, 카드 위 컨트롤은 `control`. 떠 있는 면(메뉴·팝오버·창)은 `menu`, 입력란은 `composer` 와 그 링이다

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--color-app` | `#fcfcfc` | `#121212` |
| `--color-panel` | `#f5f5f5` | `#0e0e0e` |
| `--color-frame` | `#f5f5f5` | `#0e0e0e` |
| `--color-card` | `#efefef` | `#1f1f1f` |
| `--color-inset` | `#e9e9e9` | `#1b1b1b` |
| `--color-control` | `#e3e3e3` | `#282828` |
| `--color-menu` | `#ffffff` | `#1f1f1f` |
| `--color-menu-hover` | `#1c1c1c0f` | `#f5f5f50f` |
| `--color-menu-active` | `#1c1c1c14` | `#f5f5f514` |
| `--color-composer` | `#ffffff` | `#1f1f1f` |
| `--color-composer-ring` | `#1c1c1c1f` | `#2a2a2a` |

### 선

`hairline` 은 테두리, `edge` 는 두 칸이 만나는 0.5px, `line` 은 묶음을 가르는 옅은 선이다

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--color-hairline` | `#1c1c1c3d` | `#383838` |
| `--color-edge` | `#1c1c1c1f` | `#f5f5f50f` |
| `--color-line` | `#1c1c1c1f` | `#f5f5f51a` |

### 글자

잉크 세 단계뿐이다. 넷째 단계를 투명도로 만들지 않는다 — 위계는 단계와 크기로 만든다

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--color-ink` | `#1c1c1c` | `#f5f5f5` |
| `--color-ink-secondary` | `#1c1c1cad` | `#f5f5f5a8` |
| `--color-ink-tertiary` | `#1c1c1ca6` | `#f5f5f591` |

### 올림·누름·고름

모두 잉크 덧칠이라 어느 면 위에 놓여도 같은 세기로 갈린다. 고른 행·켠 버튼·고른 갈래는 `raised`, 그 위를 가리키면 `raised-hover`

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--color-hover` | `#1c1c1c0f` | `#f5f5f50f` |
| `--color-pressed` | `#1c1c1c14` | `#f5f5f514` |
| `--color-raised` | `#1c1c1c1b` | `#f5f5f514` |
| `--color-raised-hover` | `#1c1c1c1f` | `#f5f5f521` |

### 강조

링크·포커스·켠 것·고른 것에만 쓴다. 강조 채움 위 글자는 `accent-ink`, 바탕 위 강조 글자는 `accent-text`. 주 버튼은 강조색이 아니라 잉크 pill 이다

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--color-accent` | `#126fd4` | `#1270db` |
| `--color-accent-border` | `#1680f3` | `#459ffe` |
| `--color-accent-text` | `#0b69cc` | `#7fc0ff` |
| `--color-accent-ink` | `#ffffff` | `#ffffff` |
| `--color-focus` | `#0b6dd3` | `#459ffe` |

### 내 말풍선

대화에서 사람이 쓴 말. Daylight 는 뒤집은 잉크다

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--color-bubble-user` | `#1c1c1c` | `#5a5a5a` |
| `--color-bubble-user-ink` | `#fcfcfc` | `#f5f5f5` |

### 상태

채움(`success`…)과 그 위 글자(`-ink`), 흐름 속에 남는 옅은 면(`-muted`). 바탕 위 글자는 채움 색 그대로다. 진한 채움은 실패(`danger`)와 사람의 판단을 기다림(`warning`)뿐이다

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--color-success` | `#006b3c` | `#38d591` |
| `--color-success-ink` | `#ffffff` | `#072114` |
| `--color-success-muted` | `#006b3c1f` | `#38d5911f` |
| `--color-danger` | `#b8202b` | `#ff5667` |
| `--color-danger-ink` | `#ffffff` | `#1f0306` |
| `--color-danger-muted` | `#b8202b1f` | `#ff56671f` |
| `--color-warning` | `#8a5000` | `#ff9800` |
| `--color-warning-ink` | `#ffffff` | `#241400` |
| `--color-warning-muted` | `#8a50001f` | `#ff98001f` |
| `--color-info` | `#0a5db8` | `#59a8ff` |
| `--color-info-ink` | `#ffffff` | `#031326` |
| `--color-info-muted` | `#0a5db81f` | `#59a8ff1f` |

### 가림·스크롤 막대

`scrim` 은 모달 창 뒤에만 깐다

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--color-scrollbar` | `#c4c4c4` | `#3d3d3d` |
| `--color-scrim` | `#00000080` | `#000000b3` |

### 코드

코드 강조 조각(`tok-*` 클래스)과 diff 줄. 코드·표·인용은 같은 결이다: 1px 선과 옅은 면

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--color-syntax-background` | `#f5f5f5` | `#171717` |
| `--color-syntax-keyword` | `#8a2196` | `#efa8ff` |
| `--color-syntax-string` | `#0b6a1a` | `#a4d6a3` |
| `--color-syntax-comment` | `#5f6368` | `#a3a3a3` |
| `--color-syntax-number` | `#8a4100` | `#ffb37e` |
| `--color-syntax-function` | `#0b56a8` | `#a1caff` |
| `--color-syntax-type` | `#8a2196` | `#efa8ff` |
| `--color-syntax-variable` | `#1c1c1c` | `#e2e2e2` |
| `--color-syntax-operator` | `#5f6368` | `#b9b9b9` |
| `--color-syntax-constant` | `#8a4100` | `#ffb37e` |
| `--color-syntax-tag` | `#a3111f` | `#ffaea7` |
| `--color-syntax-attribute` | `#6b5100` | `#eec448` |
| `--color-syntax-property` | `#006353` | `#90d7c8` |
| `--color-syntax-punctuation` | `#5f6368` | `#b9b9b9` |
| `--color-syntax-added` | `#006b3c1a` | `#38d5911f` |
| `--color-syntax-removed` | `#b8202b1a` | `#ff56671f` |

### 갈래 색

한 사람·한 갈래(화자·갈래 칩·그래프 계열·에이전트 표식)에만 쓴다. 옅은 면은 `--tint-*`(아래). 유틸리티가 없다

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--identity-green` | `#00864c` | `#2fbf7d` |
| `--identity-blue` | `#2271e3` | `#5b9bf0` |
| `--identity-red` | `#d63a42` | `#ec6a70` |
| `--identity-orange` | `#b35e15` | `#ee9a52` |
| `--identity-purple` | `#8057c8` | `#a88be0` |
| `--identity-cyan` | `#0b7f99` | `#36bcdb` |
| `--identity-pink` | `#d2357a` | `#e874a6` |
| `--identity-yellow` | `#91701b` | `#e2bb4d` |
| `--identity-teal` | `#018375` | `#2ec2ad` |
| `--identity-silver` | `#6e7580` | `#a8adb4` |

### 떠 있는 것의 그림자

그림자는 떠 있는 것에만. 메뉴·팝오버 `menu`, 창 `modal`, 글 위에 뜬 머리 단추 `float`(Midnight 는 없다)

| 토큰 | Daylight | Midnight |
|---|---|---|
| `--shadow-menu` | `0 10px 20px -3px rgb(28 28 28 / 0.1), 0 4px 6px -4px rgb(28 28 28 / 0.1)` | `0 14px 32px -10px rgb(0 0 0 / 0.7), 0 2px 8px rgb(0 0 0 / 0.35)` |
| `--shadow-modal` | `0 20px 32px -5px rgb(28 28 28 / 0.1), 0 8px 12px -6px rgb(28 28 28 / 0.1)` | `0 24px 48px -12px rgb(0 0 0 / 0.75), 0 4px 12px rgb(0 0 0 / 0.4)` |
| `--shadow-float` | `0 4px 12px -1px rgb(28 28 28 / 0.08), 0 2px 4px -2px rgb(28 28 28 / 0.06)` | `0 0 #0000` |

## 모양 — skin 과 무관하다

글자·반경·간격·움직임은 두 skin 이 같다.

### 서체

라틴·숫자는 Geist, 한글은 글자마다 Pretendard 로 넘어간다(Geist 에 한글이 없다). 부품은 서체를 정하지 않는다

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--font-sans` | `font-sans` | `"Geist Variable", "Pretendard Variable", -apple-system, BlinkMacSystemFont, "Apple SD Gothic Neo", system-ui, sans-serif` |
| `--font-mono` | `font-mono` | `"Geist Mono Variable", "SF Mono", SFMono-Regular, ui-monospace, Menlo, "Pretendard Variable", monospace` |

### 굵기

글 415, 이름·라벨·시각 500, 제목 600. 700 은 없다(Geist 는 가변이라 415 가 Regular 와 Medium 사이에 선다)

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--font-weight-normal` | `font-normal` | `415` |
| `--font-weight-medium` | `font-medium` | `500` |
| `--font-weight-semibold` | `font-semibold` | `600` |

### 글자 단계

표 밖의 크기를 만들지 않는다. 12px 아래는 키캡·작은 표식뿐이다. 값은 크기 / 줄 높이

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--text-key` | `text-key` | `11px / 14px` |
| `--text-meta` | `text-meta` | `12px / 16px` |
| `--text-body` | `text-body` | `13px / 18px` |
| `--text-item` | `text-item` | `14px / 20px` |
| `--text-chat` | `text-chat` | `15px / 22px` |
| `--text-section` | `text-section` | `17px / 24px` |
| `--text-title` | `text-title` | `20px / 26px` |
| `--text-code` | `text-code` | `12px / 18px` |

### 반경

자리의 역할로 고른다: 버튼·pill·칩·아바타 full, 메뉴 행 md(6), 입력·컨트롤 lg(8), 카드·메뉴·사이드바 행·입력란 xl(12), 창 modal(14), 말풍선 4xl(18). 안에 든 모양은 담은 것보다 작다

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--radius-xs` | `rounded-xs` | `2px` |
| `--radius-sm` | `rounded-sm` | `4px` |
| `--radius-md` | `rounded-md` | `6px` |
| `--radius-lg` | `rounded-lg` | `8px` |
| `--radius-xl` | `rounded-xl` | `12px` |
| `--radius-2xl` | `rounded-2xl` | `16px` |
| `--radius-3xl` | `rounded-3xl` | `16px` |
| `--radius-4xl` | `rounded-4xl` | `18px` |
| `--radius-menu` | — | `12px` |
| `--radius-modal` | — | `14px` |
| `--radius-composer` | — | `12px` |
| `--radius-full` | — | `9999px` |

### 그림자(공통)

skin 과 무관한 그림자. 입력란은 `composer`

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--shadow-lg` | `shadow-lg` | `0 6px 16px -8px rgb(0 0 0 / 0.18), 0 1px 3px rgb(0 0 0 / 0.06)` |
| `--shadow-xl` | `shadow-xl` | `0 10px 28px -12px rgb(0 0 0 / 0.24), 0 2px 6px -2px rgb(0 0 0 / 0.08)` |
| `--shadow-2xl` | `shadow-2xl` | `0 16px 40px -16px rgb(0 0 0 / 0.3), 0 4px 10px -4px rgb(0 0 0 / 0.1)` |
| `--shadow-composer` | `shadow-composer` | `0 2px 8px -1px rgb(0 0 0 / 0.05), 0 1px 2px rgb(0 0 0 / 0.03), 0 0 0 1px rgb(28 28 28 / 0.04)` |

### 움직임

옮겨 가는 것은 감속 곡선(`ease-move`), 들어와 자리 잡는 것은 `ease-settle`, 접기·옆 패널은 `ease-fold`, 물러나는 것은 `ease-exit`, 누름은 `ease-press`. 남 100ms, 올림 120ms, 떠 있는 층 듦 140ms, 누름 풀림 160ms, 창·고른 표시 200ms, 접기 220ms, 패널 240ms, 옆 패널 300ms. 등장은 차례 40ms, 카드 뜸·내용 바뀜 180ms, 끝남 체크 220ms, 올라옴 240ms. 300ms 를 넘는 것은 첫 실행, 진행 값(500ms), 흘러드는 답의 페이드(600ms), 새 것 비춤(1.5s)뿐이다. 끝없이 도는 것은 `--loop-play-state` 로 멈춘다(안 보는 화면)

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--ease-move` | `ease-move` | `cubic-bezier(0.22, 1, 0.36, 1)` |
| `--ease-press` | `ease-press` | `cubic-bezier(0.165, 0.84, 0.44, 1)` |
| `--ease-settle` | `ease-settle` | `cubic-bezier(0.2, 0, 0, 1)` |
| `--ease-fold` | `ease-fold` | `cubic-bezier(0.32, 0.72, 0, 1)` |
| `--ease-exit` | `ease-exit` | `cubic-bezier(0.4, 0, 1, 1)` |
| `--ease-overshoot` | `ease-overshoot` | `cubic-bezier(0.34, 1.56, 0.64, 1)` |
| `--ease-glow` | `ease-glow` | `cubic-bezier(0.33, 0, 0.2, 1)` |
| `--animate-pop-in` | `animate-pop-in` | `pop-in 0.2s cubic-bezier(0.22, 1, 0.36, 1)` |
| `--animate-pop-out` | `animate-pop-out` | `pop-out 0.2s cubic-bezier(0.22, 1, 0.36, 1) forwards` |
| `--animate-panel-in` | `animate-panel-in` | `panel-in 0.24s cubic-bezier(0.22, 1, 0.36, 1)` |
| `--animate-panel-beside-in` | `animate-panel-beside-in` | `panel-beside-in 0.3s cubic-bezier(0.32, 0.72, 0, 1)` |
| `--animate-sheet-in` | `animate-sheet-in` | `sheet-in 0.26s cubic-bezier(0.22, 1, 0.36, 1)` |
| `--animate-msg-in` | `animate-msg-in` | `msg-in 0.18s cubic-bezier(0.22, 1, 0.36, 1)` |
| `--animate-fade-in` | `animate-fade-in` | `fade-in 0.2s ease-out both` |
| `--animate-rise` | `animate-rise` | `rise 0.32s cubic-bezier(0.22, 1, 0.36, 1) both` |
| `--animate-status-pulse` | `animate-status-pulse` | `status-pulse 1.6s steps(2, jump-none) infinite var(--loop-play-state, running)` |
| `--animate-spin` | `animate-spin` | `spin 0.8s linear infinite var(--loop-play-state, running)` |
| `--animate-shimmer` | `animate-shimmer` | `shimmer 1.6s ease-in-out infinite var(--loop-play-state, running)` |
| `--animate-breathe` | `animate-breathe` | `breathe 1.8s cubic-bezier(0.4, 0, 0.6, 1) infinite var(--loop-play-state, running)` |
| `--duration-exit` | — | `100ms` |
| `--duration-hover` | — | `120ms` |
| `--duration-enter` | — | `140ms` |
| `--duration-press` | — | `160ms` |
| `--duration-pop` | — | `200ms` |
| `--duration-fold` | — | `220ms` |
| `--duration-panel` | — | `240ms` |
| `--duration-slide` | — | `300ms` |
| `--duration-long` | — | `600ms` |
| `--duration-stagger` | — | `40ms` |
| `--duration-lift` | — | `180ms` |
| `--duration-swap` | — | `180ms` |
| `--duration-check` | — | `220ms` |
| `--duration-rise` | — | `240ms` |
| `--duration-ring` | — | `500ms` |
| `--duration-flash` | — | `1500ms` |

### 간격

4px 눈금. Tailwind 의 간격(`p-2` = 8px)과 같은 값이다

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--spacing-0-5` | — | `2px` |
| `--spacing-1` | — | `4px` |
| `--spacing-1-5` | — | `6px` |
| `--spacing-2` | — | `8px` |
| `--spacing-3` | — | `12px` |
| `--spacing-4` | — | `16px` |
| `--spacing-5` | — | `20px` |
| `--spacing-6` | — | `24px` |
| `--spacing-8` | — | `32px` |
| `--spacing-10` | — | `40px` |
| `--spacing-12` | — | `48px` |

### 컨트롤 높이

24·28·32·36 넷이다. 버튼 기본 32, 빽빽한 행 28, 행 안의 작은 단추 24. 손가락 화면은 아래 플랫폼 층의 역할 이름(`--control-sm`…)을 쓴다

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--control-24` | — | `24px` |
| `--control-28` | — | `28px` |
| `--control-32` | — | `32px` |
| `--control-36` | — | `36px` |

### 글자 사이·대화 폭

글은 대부분 한글이라 글자 사이는 0 이다. 대화는 `chat-column-max` 에서 멈추고 가운데 서며 말풍선은 `chat-bubble-max` 에서 멈춘다

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--tracking-ui` | — | `0` |
| `--chat-column-max` | — | `52rem` |
| `--chat-bubble-max` | — | `35rem` |

### 아이콘

lucide 를 쓴다. 행·메뉴·도구 막대는 16px, 12~13px 글 옆은 14px, 펼침 꺾쇠는 12px. 선 굵기 1.9

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--icon` | — | `16px` |
| `--icon-stroke` | — | `1.9` |
| `--icon-xs` | — | `14px` |
| `--icon-xs-stroke` | — | `1.9` |

### 옅은 면

갈래 색을 투명하게 섞은 면 — skin 을 연 요소마다 다시 계산한다. 갈래 칩·갈래 카드의 바탕

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--tint-blue` | — | `color-mix(in srgb, var(--identity-blue) 14%, transparent)` |
| `--tint-cyan` | — | `color-mix(in srgb, var(--identity-cyan) 14%, transparent)` |
| `--tint-silver` | — | `color-mix(in srgb, var(--identity-silver) 14%, transparent)` |
| `--tint-green` | — | `color-mix(in srgb, var(--identity-green) 14%, transparent)` |
| `--tint-orange` | — | `color-mix(in srgb, var(--identity-orange) 14%, transparent)` |
| `--tint-pink` | — | `color-mix(in srgb, var(--identity-pink) 14%, transparent)` |
| `--tint-purple` | — | `color-mix(in srgb, var(--identity-purple) 14%, transparent)` |
| `--tint-red` | — | `color-mix(in srgb, var(--identity-red) 14%, transparent)` |
| `--tint-teal` | — | `color-mix(in srgb, var(--identity-teal) 14%, transparent)` |
| `--tint-yellow` | — | `color-mix(in srgb, var(--identity-yellow) 16%, transparent)` |

### 앱 표식

캐릭터(앱 아이콘·빈 화면의 표식)의 그림 색. 몸은 강조색, 눈은 그 위 글자색, 「!」 말풍선은 상태색이 아니라 그림의 호박색이다

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--mascot-body` | — | `var(--color-accent)` |
| `--mascot-eye` | — | `var(--color-accent-ink)` |
| `--mascot-shadow` | — | `color-mix(in oklab, var(--color-ink) 14%, transparent)` |
| `--mascot-prop` | — | `color-mix(in oklab, #fcfcfc, #1c1c1c 22%)` |
| `--mascot-prop-edge` | — | `color-mix(in oklab, #fcfcfc, #1c1c1c 48%)` |
| `--mascot-drop` | — | `color-mix(in oklab, var(--identity-blue), #fcfcfc 35%)` |
| `--mascot-spark` | — | `#f2a93b` |
| `--mascot-spark-edge` | — | `color-mix(in oklab, #f2a93b, #1c1c1c 25%)` |
| `--mascot-spark-ink` | — | `#241400` |

### 이 앱의 자리

soguem 레포의 한 화면만 쓰는 값(내장 브라우저 바탕·도는 라벨의 밝은 띠)

| 토큰 | 유틸리티 | 값 |
|---|---|---|
| `--web-canvas` | — | `#ffffff` |
| `--shimmer-peak` | — | `color-mix(in srgb, var(--color-ink-secondary) 30%, var(--color-ink))` |

## 플랫폼 층 — 손가락과 폰

soguem 데스크톱 앱에는 없는 층이다. soguem PWA 가 데스크톱 토큰을 폰에 옮기며 정한 값이고 `assets/tokens.css` 끝에 그대로 있다. 쓰는 법은 `platforms.md`.

| 토큰 | 손가락(기본) | 마우스·트랙패드 | 쓰임 |
|---|---|---|---|
| `--control-sm` | 32px | 24px(`--control-24`) | 행 안의 작은 단추 |
| `--control-md` | 36px | 28px | 빽빽한 행의 버튼·입력 |
| `--control` | 40px | 32px | 버튼·입력 기본 |
| `--control-lg` | 44px | 36px | 큰 버튼 |
| `--row` | 44px | 32px | 목록·사이드바·메뉴의 한 줄 |
| `--touch-target` | 44px | 0 | 그려진 것보다 큰 누르는 자리의 바닥 |
| `--gutter` · `--pad-l` · `--pad-r` | 16px · 안전 영역과 큰 쪽 | 같음 | 본문 가장자리 여백 |
| `--safe-top` · `--safe-bottom` | `env(safe-area-inset-*)` | 0 | 노치·홈 막대 |
| `--radius-sheet` | 34px | — | 아래 시트(기기 모서리) |

`<html data-platform="mobile">` 이면 글자 단계가 rem 으로 잰 폰 단계가 된다(iOS 글자 크기 설정을 따른다).

| 단계 | 데스크톱 | 폰(기본 Large) |
|---|---|---|
| `--text-key` | 11px | 11px |
| `--text-meta` | 12px | 13px |
| `--text-body` | 13px | 14px |
| `--text-item` | 14px | 15px |
| `--text-chat` | 15px | 16px |
| `--text-section` | 17px | 17px |
| `--text-title` | 20px | 20px |
| `--text-code` | 12px | 13px |
