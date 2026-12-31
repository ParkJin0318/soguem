# 점검

화면을 바꾼 뒤, 그리고 「디자인 리뷰」를 부탁받았을 때 이 표로 본다. 규칙마다 ID 가 있어 결과가 그 ID 를 가리킨다.
무게: 높음 = 시스템을 깨거나 쓸 수 없게 한다(skin 이 못 바꾸는 색, 누를 수 없는 자리), 중간 = 한 제품에서 벗어난다, 낮음 = 다듬을 것.

## 차례

- [내는 꼴](#내는-꼴)
- [규칙](#규칙)
- [틀린 것과 맞는 것](#틀린-것과-맞는-것)
- [검사가 이미 막는 것](#검사가-이미-막는-것)

## 내는 꼴

```
<file>:<line> — <규칙 ID> — <무엇이 어긋났고 무엇으로 바꾸는지>
```

- 한 줄에 하나, 무게 높은 것부터. 같은 것이 여러 줄이면 첫 줄과 수(「외 12곳」)
- 스크립트(`scripts/audit.mjs`)가 낸 것은 그대로 옮기지 말고 고칠 것으로 바꿔 적는다. 사람이 볼 것(아래 「잡는 것」 이 사람)은 직접 읽는다
- 없으면 「어긋난 것이 없습니다」 와 본 범위(파일·skin·폭)를 적는다. 보지 못한 것(기기의 제스처 등)은 못 봤다고 적는다

## 규칙

잡는 것: 스크립트 = `audit.mjs` 가 찾는다, 사람 = 읽어서 본다. 예외는 그 줄에 `design-ok: <ID> <까닭>` 주석을 단다.

| ID | 규칙 | 무게 | 잡는 것 |
|---|---|---|---|
| `color-raw` | 색은 토큰 이름으로만. 날 hex·`rgb()`·`hsl()` 를 속성에 바로 쓰지 않는다(새 이름을 짓는 사용자 정의 속성 선언은 된다) | 높음 | 스크립트 |
| `color-palette` | Tailwind 기본 팔레트(`text-gray-500`·`bg-blue-600`·`bg-white`·`text-black`)를 쓰지 않는다 | 높음 | 스크립트 |
| `color-dark-variant` | `dark:` 변형으로 색을 덮지 않는다 — skin 이 정한다(`dark:` 는 기기 모드를 보고 고른 skin 을 모른다) | 높음 | 스크립트 |
| `color-ink-levels` | 넷째 잉크 단계를 투명도(`text-ink/60`·`opacity` 로 흐린 글)로 만들지 않는다 | 중간 | 사람 |
| `color-accent` | 강조색은 링크·포커스·켠 것·고른 것에만. 주 버튼·제목·꾸밈에 쓰지 않는다 | 중간 | 사람 |
| `color-status` | 진한 상태 채움은 실패와 판단 대기뿐, `danger` 는 실패·되돌릴 수 없는 동작에만. 상태는 색만으로 말하지 않는다(이름·아이콘을 곁들인다) | 중간 | 사람 |
| `color-identity` | 갈래 색은 한 사람·한 갈래에만, 같은 것은 어디서나 같은 색 | 낮음 | 사람 |
| `type-scale` | 글자 크기는 단계(key·meta·body·item·chat·section·title·code)만, 이름(`text-body`·`var(--text-body)`)으로. Tailwind 기본 크기(`text-sm`·`text-lg`)와 단계 밖의 값(`text-[28px]`·`font-size: 28px`) 없음 | 중간 | 스크립트(단계 밖의 값과 기본 크기만 — 단계 안의 임의 값은 넘긴다) |
| `type-weight` | 굵기는 415·500·600. `font-bold`·700 없음 | 중간 | 스크립트 |
| `type-family` | 부품·화면은 서체를 정하지 않는다(`var(--font-sans|mono)` 와 `inherit` 만) | 중간 | 스크립트 |
| `type-component` | 부품(버튼·칩·입력)에 글자·색 클래스를 더하지 않는다 — 부품이 정한다 | 중간 | 사람 |
| `type-line` | 제목·행은 한 줄로 자르고 전문을 닿게 둔다. 본문은 접는다. 한국어는 `keep-all` | 낮음 | 사람 |
| `shape-radius` | 반경은 역할의 단계로. 단계 밖의 값(`rounded-[10px]`, `border-radius: 10px`) 없음. 안의 모양은 담은 것보다 작다 | 중간 | 스크립트(단계 밖의 값만) |
| `shape-spacing` | 간격은 4px 눈금. 눈금 밖의 값(`p-[7px]`·`gap-[10px]`) 없음 | 낮음 | 스크립트(눈금 밖의 값만) |
| `shape-blur` | 흐림이 없다(`backdrop-blur`·`backdrop-filter`·`filter: blur`). 위에 덮는 것은 불투명하거나 `scrim` | 높음 | 스크립트 |
| `shape-flat` | 페이지의 카드는 면 하나거나 선 하나, 그림자 없음. 그림자는 떠 있는 것에만(누르는 카드 `ClickableCard`·`SelectableCard` 가 올린 동안 한 단계 뜨는 것은 부품이 한다 — 손으로 더하지 않는다). 카드 안에 카드 없음 | 중간 | 사람 |
| `shape-group` | 선보다 간격으로 묶는다. 제목 밑에 선을 긋지 않는다 | 낮음 | 사람 |
| `comp-reuse` | 있는 부품을 쓴다(`components.md`). 부품이 있는데 손으로 지은 `div` 버튼·메뉴·창 없음 | 중간 | 사람 |
| `comp-native-select` | 네이티브 `<select>` 대신 `Select`(단추 + 후보 판) | 중간 | 스크립트 |
| `comp-primary` | 한 묶음에 주 버튼 하나. 주 버튼은 잉크 pill | 중간 | 사람 |
| `comp-label` | 버튼·입력의 이름은 글자. 아이콘만 있는 버튼도 `label`·`aria-label`, 자리표(placeholder)는 라벨이 아니다 | 높음 | 사람 |
| `comp-layer` | 떠 있는 것은 top layer(popover·`<dialog>`) — `position: fixed` 로 body 에 그리지 않는다(soguem 데스크톱 앱) | 중간 | 사람 |
| `motion-loop` | 끝없이 도는 애니메이션은 `var(--loop-play-state, running)` 을 단다 | 중간 | 스크립트 |
| `motion-duration` | 움직임은 토큰 시간(남 100·올림 120·떠 있는 층 듦 140·누름 풀림 160·새 행 180·창 200·접기 220·패널 240·시트 260·옆 패널 300ms). 뜸·바뀜 180·끝남 체크 220·올라옴 240ms 도 토큰이다. 300ms 를 넘는 것은 첫 실행(`rise` 320ms), 진행 값(500ms), 흘러드는 답의 페이드(600ms), 새 것 비춤(1.5s)뿐 — 차례로 올라오는 묶음은 40ms 씩, 늦춤은 앞 12개까지. 움직이는 것은 `transform`·`opacity`·색뿐이다. 레이아웃을 움직이지 않는다(높이는 접기 부품의 격자 행 `0fr ↔ 1fr` 만, 손으로 `height` 를 움직이지 않는다), 0 에서 커지지 않는다(97% 에서, 끝남 체크만 40% 에서) | 낮음 | 스크립트(토큰 아닌 300ms 넘는 시간)·사람 |
| `motion-first-paint` | 등장은 보이게 될 때·고른 것이 바뀔 때·새로 들어올 때만 — 다시 그릴 때(폴링·구독으로 다시 읽힐 때)는 되풀이하지 않는다. 차례로 올라오기는 `RiseScope` 의 첫 묶음뿐이고 가상 목록과 흐르는 대화에는 걸지 않는다. 고른 표시(탭 밑줄·갈래 면)와 접기는 처음에는 제자리에 서 있다 | 낮음 | 사람 |
| `motion-reduce` | 줄인 모션을 따른다(시간 토큰 `--duration-*` 을 쓰면 따라온다 — 줄인 모션에서 전부 0 이다. 손으로 쓴 움직임은 `prefers-reduced-motion` 에 끈다) | 중간 | 사람 |
| `state-all` | 빈·로딩·오류·꺼짐·긴 글·좁은 폭·두 skin 을 다 그렸다(`patterns.md` 「상태」) | 높음 | 사람 |
| `touch-target` | 누르는 자리 44px 이상, 누르는 것 사이 8px | 높음 | 사람 |
| `touch-hover` | 손으로 쓴 `:hover` 는 `@media (hover: hover)` 안에. 올려야 보이는 것 없음(손가락·포커스 규칙을 짝으로) | 높음 | 스크립트(`--mobile`)·사람 |
| `touch-input-size` | 폰 입력칸 글자 16px 이상(iOS 확대) | 높음 | 사람 |
| `touch-zoom` | `user-scalable=no`·`maximum-scale=1` 로 확대를 막지 않는다 | 높음 | 스크립트 |
| `touch-safe-area` | 노치·홈 막대·키보드를 비켜 선다(`--pad-l`·`--safe-*`·`--app-height`), 상태 막대 자리는 바탕색 띠 | 높음 | 사람 |
| `touch-select` | 누르는 컨트롤은 글 선택·길게 누름 메뉴가 없다. 글·입력·코드는 선택된다 | 낮음 | 사람 |
| `desk-drag` | 머리·사이드바의 빈자리는 창 끌기, 떠 있는 것은 `no-drag` | 중간 | 사람 |
| `desk-keys` | 키보드만으로 다 된다 — 메뉴 화살표·Esc 는 맨 위 층만·포커스 돌려주기 | 높음 | 사람 |
| `a11y-focus` | 포커스 고리를 지우면 대신할 것을 둔다(메뉴 행은 올림 면, 글 칸은 테두리 색) | 높음 | 스크립트(지운 자리를 후보로 낮음에 낸다)·사람 |
| `a11y-roles` | 스위치 `role="switch"`+`aria-checked`, 갈래 단추 `aria-pressed`, 펼침 `aria-expanded`+`aria-controls`, 저절로 뜨는 알림 `role="status"` | 중간 | 사람 |
| `copy-voice` | 화면 문장은 합쇼체, 느낌표·홍보 말 없음. 버튼은 하는 일(「취소」「버리기…」), 빈 자리는 한 줄 + 동작 하나, 오류는 일어난 일 + 다음 할 일 | 중간 | 사람 |

## 틀린 것과 맞는 것

`color-raw`·`color-palette` — skin 이 바꾸지 못한다:

```rust
span { class: "text-gray-500", "3분 전" }            // 틀림
span { class: "text-ink-tertiary", "3분 전" }        // 맞음
```

```css
.tile { background: #f5f5f5; color: rgba(0, 0, 0, 0.6); }                    /* 틀림 */
.tile { background: var(--color-panel); color: var(--color-ink-secondary); } /* 맞음 */
```

`comp-primary` — 주 동작은 잉크 pill 하나, 강조색 버튼이 아니다:

```rust
Button { variant: ButtonVariant::Primary, "저장" } Button { variant: ButtonVariant::Primary, "내보내기" }   // 틀림 — 주 동작 둘
Button { variant: ButtonVariant::Primary, "저장" } Button { "내보내기" }                                    // 맞음
```

`touch-hover` — 탭한 뒤 올림 면이 남는다:

```css
.row:hover { background: var(--color-hover); }                                         /* 틀림(폰) */
@media (hover: hover) { .row:hover { background: var(--color-hover); } }
.row:active { background: var(--color-pressed); }                                      /* 맞음 */
```

`touch-target` — 그려진 것은 28px 이어도 누르는 자리는 44px:

```css
.chip-button { position: relative; min-height: var(--control-md); }
.chip-button::after { content: ""; position: absolute; inset: 50% auto auto 50%; width: max(100%, var(--touch-target)); height: max(100%, var(--touch-target)); translate: -50% -50%; }
```

`motion-loop` — 안 보는 화면도 프레임을 만든다:

```css
.live { animation: pulse 1.6s infinite; }                                      /* 틀림 */
.live { animation: var(--animate-status-pulse); }                              /* 맞음 — 토큰이 스위치를 단다 */
```

`state-all` — 빈 자리:

```rust
div { class: "text-center", img { src: empty_art } p { "아직 아무것도 없어요! 첫 항목을 추가해 보세요 🎉" } }  // 틀림
Empty { title: "아직 커밋이 없습니다.", hint: "첫 커밋을 만들면 여기에 쌓입니다." }                             // 맞음
```

## 검사가 이미 막는 것

레포 검사가 막는 것은 리뷰에 다시 적지 않는다 — 검사를 돌렸는지만 본다.

| 레포 | 검사 | 막는 것 |
|---|---|---|
| soguem | `cargo test -p xtask --test architecture` | 층 규칙, 네이티브 `select` |
| soguem | `cargo test -p ui-kit --test skins` | 모든 skin 이 모든 토큰을 적는다, 글자 4.5:1·포커스 3:1, 고름이 어느 면 위에서나 보인다 |
| soguem | `cargo test -p ui-kit --test loop_animations` | 끝없이 도는 애니메이션의 스위치 |
| soguem | `cargo test -p xtask --test design_tokens` | 이 스킬의 토큰 표·이식용 CSS 가 소스와 같다 |
