# 부품

soguem `client/core/designsystem` 의 부품 목록과, 다른 레포에 같은 모양을 옮길 때 쓰는 클래스 해부다. 자리(`file:line`)는 그 부품의
export 줄이다 — `tests/design-pack.test.ts` 가 본다. 설치본의 팩을 다른 판의 체크아웃과 같이 읽으면 줄이 어긋날 수 있으니 그때는 이름으로 찾는다.

## 차례

- [두 층 — kit 와 ui](#두-층--kit-와-ui)
- [고르기 표](#고르기-표)
- [클래스 해부 — 다른 레포에 옮길 때](#클래스-해부--다른-레포에-옮길-때)
- [부품 없이 클래스만 쓰는 자리](#부품-없이-클래스만-쓰는-자리)
- [부품을 더할 때](#부품을-더할-때)

## 두 층 — kit 와 ui

| 층 | 자리 | 무엇 | 들이기 |
|---|---|---|---|
| 모양 | `theme/components.css` | 클래스 하나가 부품 하나(`.ui-*`). 크기·굵기·반경·색을 정한다 | `client/app/main.tsx` 가 `theme/index.css` 로 들인다 |
| 부품층 | `ui/*.tsx` | 예전 Astryx 의 이름·props 를 같은 뜻으로 받는 React 부품. 클래스를 건다 | `core/designsystem/ui/index.ts` |
| kit | `kit.tsx`·`form.tsx`·`list-detail.tsx` | 부품층에 이 앱의 기본값(크기·한국어 라벨)을 건 한 벌. 모든 탭이 같은 것을 쓴다 | `core/designsystem/index.ts`, `list-detail.tsx` |

- 화면은 kit 를 먼저 찾고, kit 에 없는 것(Text·Heading·Item·SegmentedControl·Banner…)은 부품층에서 가져온다. 둘 다 없으면 「부품을 더할 때」
- kit 가 뿌리 요소에 남기는 예전 클래스 이름(`button`·`chip`·`card`·`input`)은 화면의 CSS 가 자리를 잡는 표식이다. 모양을 그 이름에 걸지 않는다
- 부품이 제 요소에 거는 속성(`data-size`·`data-tone`)은 덮지 않는다. kit 의 값은 `data-kit-*` 다
- 떠 있는 것(메뉴·후보 판·툴팁·창·토스트)은 전부 브라우저의 top layer 다(`ui/layer.tsx` — popover + CSS anchor positioning). 제자리에 그린다 — 조상의 `overflow`·`transform` 에 잘리지 않는다.
  예외는 누른 자리 메뉴(`ContextMenu`) 하나다: 그 점의 1px 닻을 열린 창(`<dialog>`) 안이나 body 에 포털로 둔다(transform 조상과 창 밖 inert 때문). `position: fixed` 로 body 에 그린 판은 열린 창 뒤에 깔린다

## 고르기 표

### 글

| 부품 | 자리 | 쓰임 |
|---|---|---|
| `Text` | `ui/text.tsx:56` | type: `body` 13/18·415, `label` 13/18·500, `supporting` 12/16, `large` 15/22(대화), `code` 12/18 고정폭, `display-*` 20/26·600. color: primary·secondary·tertiary·accent·danger…, `maxLines`, `hasTabularNumbers` |
| `Heading` | `ui/text.tsx:97` | level 1 = 20(탭 제목), 3 = 구역 제목. `accessibilityLevel` 로 읽는 단계를 따로 준다 |
| `Code` · `Kbd` · `Divider` | `ui/text.tsx:116`·`:121`·`:130` | 글 속 코드(`.ui-code-chip`), 키캡, 가름선 |
| `Markdown` | `markdown.tsx:66` | 문서·대화·미팅 요약이 같이 쓴다. 허용 태그만, 링크는 바깥 브라우저 |
| `MarkedText` · `Shortcut` · `SectionTitle` | `kit.tsx:260`·`:264`·`:268` | 찾은 낱말 강조, 단축키 줄, 묶음 제목 + 끝 동작 |
| `Timestamp` · `Timer` | `ui/display.tsx:919`·`:943` | 시각 글은 `time-text.ts` 의 꼴(`timeText`·`relativeTime`…). 바뀌는 수는 `tabular-nums` |

### 버튼

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `Button` | `kit.tsx:110` | variant `default`(씻은 pill)·`primary`(잉크 pill, 한 묶음에 하나)·`brand`(= primary)·`ghost`·`danger`·`link`(글 속 동작). size md 32·sm 28·xs 24. `pending` 은 도는 표시, `aria-pressed` 면 켜고 끄는 버튼 |
| kit `IconButton` | `kit.tsx:126` | 면 없는 원형. `label` 이 툴팁이자 접근성 이름. size sm 28(기본)·xs 24·md 32 |
| kit `CopyButton` | `kit.tsx:136` | 누르면 잠시 체크로 바뀐다 |
| ui `Button`·`IconButton`·`ToggleButton`·`ButtonGroup` | `ui/button.tsx:29`·`:63`·`:83`·`:101` | 부품층 이름. 크기 lg 36·md 32·sm 28·xs 24 |
| ui `Link` | `ui/display.tsx:849` | 글 속 링크(`.ui-link`, 강조 글자, 가리키면 밑줄) |

### 칩·상태

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `Chip` | `kit.tsx:79` | 상태·분류 라벨. role: `red`(실패, 진한 채움)·`brand`(판단 대기, 진한 경고 채움)·`blue`·`green`·`purple`·`yellow`(옅은 갈래 면)·`accent`(강조 16% 면 + `accent-text`, 진행 중·추천). role 없음은 회색 칩(`control` 면 + `ink-secondary`) |
| kit `Badge` | `kit.tsx:83` | 판단을 기다리는 수. 0 이면 그리지 않는다 |
| ui `Badge`·`Token` | `ui/display.tsx:65`·`:91` | 톤을 직접 고르는 칩, 지울 수 있는 토큰 |
| kit `StatusDot` | `kit.tsx:279` | 8px 점. 색만으로 말하지 않는다 — `label` 을 단다. `pulse` 는 정말 살아 있는 것만 |
| kit `Spinner` · `ProgressBar` | `kit.tsx:256`·`:290` | 도는 표시, 진행 막대 4px. 도는 표시는 300ms 넘게 걸릴 것에만 |
| ui `Skeleton` | `ui/display.tsx:353` | 올 것의 모양으로 자리를 지킨다. 300ms 가 지나야 반짝이기 시작한다(빨리 오는 것이 깜빡이지 않게) |
| kit `Banner` · `InlineError` | `kit.tsx:301`·`:309` | 알림 줄(상태 아이콘을 곁들인다), 실패한 것 옆의 오류 + 다시 시도 |
| ui `Banner` | `ui/display.tsx:171` | status info·warning·error·success, 떠 있을 때만 그림자 |

### 입력·폼

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `Field` · `FieldScope` | `kit.tsx:378`·`:373` | 라벨 + 힌트 + 입력. 라벨을 누르면 입력이 포커스를 받는다 |
| kit `TextField` · `SearchField` · `TextArea` | `kit.tsx:393`·`:408`·`:412` | `.ui-input` 상자 안의 `.ui-input-control`. 포커스는 상자 테두리 색(링이 아니다) |
| kit `Select` | `kit.tsx:429` | 여럿 가운데 하나. 네이티브 `<select>` 를 쓰지 않는다(`tests/architecture.test.ts` 가 막는다) |
| kit `ComboField` | `kit.tsx:562` | 고를 수 있는 입력(후보 좁히기는 `combo.ts`) |
| kit `Toggle` | `kit.tsx:440` | `<button role="switch" aria-checked>` |
| kit `Slider` · `TimePicker` | `kit.tsx:450`·`:552` | 연속 값, 시각 |
| kit `Tabs` | `kit.tsx:339` | 밑줄 탭(`role="tablist"`, ←→·Home·End) |
| ui `SegmentedControl` · `SegmentedControlItem` | `ui/form.tsx:572`·`:587` | 둘·셋 가운데 하나. 고른 것은 `raised` 면 |
| ui `CheckboxInput` · `CheckboxList` · `RadioList` | `ui/form.tsx:382`·`:433`·`:467` | `.ui-check` 16px 칸 |
| ui `Tokenizer` · `TypeaheadItem` | `ui/form.tsx:847`·`:835` | 토큰 입력 |
| `FormRow` · `ToggleRow` · `NoticeBar` · `ProblemRow` | `form.tsx:15`·`:33`·`:52`·`:56` | 설정 폼의 행 — 라벨은 폭이 같은 왼쪽 칸, 설명과 컨트롤은 오른쪽. 켜고 끄는 행은 스위치가 오른쪽 끝 |

### 떠 있는 층

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `Menu` · `ContextMenu` | `kit.tsx:489`·`:515` | 단추에 붙는 메뉴, 누른 자리 메뉴. ↑↓·Home·End·글자 찾기·Enter·Esc |
| ui `DropdownMenu` · `MoreMenu` | `ui/overlay.tsx:816`·`:915` | 부품층 메뉴, [⋯] 메뉴 |
| ui `Popover` · `usePopover` | `ui/overlay.tsx:240`·`:153` | 닻에 붙는 판 |
| kit `Tooltip` · `TooltipHost` | `kit.tsx:157`·`:177` | 대개 `title` 속성만 단다 — 앱 뿌리의 `TooltipHost` 가 띄운다 |
| ui `HoverCard` | `ui/overlay.tsx:560` | 가리키면 뜨는 카드. 손가락·키보드에서도 닿는 길을 따로 둔다 |
| kit `Dialog` · `ConfirmDialog` | `kit.tsx:666`·`:689` | `<dialog>` 의 `showModal()`. 바깥은 inert, 닫히면 연 요소로 포커스. `ConfirmDialog` 는 `danger` 면 위험 채움 + [취소]에 포커스(실수의 Enter 가 지우지 않게), 아니면 주 버튼 + 그 버튼에 포커스 |
| ui `Drawer` | `ui/overlay.tsx:1103` | 옆에서 드는 서랍(`animate-panel-in`) |
| ui `useToast` | `ui/overlay.tsx:1252` | 잠깐 뜨는 알림 |

### 목록·표

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `ListRow` · `ListGroupHeader` | `kit.tsx:95`·`:91` | 목록 행(올림 `hover`, 고름 `raised`), 묶음 이름·날짜 |
| ui `Item` · `List` · `ListItem` | `ui/list.tsx:53`·`:139`·`:179` | 앞 아이콘 · 이름(13px 한 줄) · 설명(12px) · 끝 내용. 반경 12(`rounded-xl` — 파일 머리 주석의 8 은 옛 값, 클래스만 쓰는 `.list-row` 는 8), compact 30px 안팎 |
| ui `TreeList` · `Outline` | `ui/list.tsx:218`·`:394` | 나무(APG tree view, 이음선 없이 들여쓰기로만 깊이), 문서 목차 |
| kit `Collapsible` · ui `CollapsibleGroup` | `kit.tsx:323` · `ui/list.tsx:526` | 접기. `aria-expanded`·`aria-controls`, 꺾쇠 12px |
| `VirtualList` | `virtual-list.tsx:19` | 긴 목록 |
| ui `Table` | `ui/table.tsx:32` | 머리 12px·500·ink-tertiary, 행 사이 `line` 1px, 좁으면 가로로 민다 |
| kit `Empty` | `kit.tsx:87` | 빈 자리 — 한 줄과 동작 하나, 가운데 |
| ui `EmptyState` | `ui/display.tsx:321` | 부품층 빈 자리 |

### 짜임·틀

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `PageHeader` | `kit.tsx:46` | 탭의 머리 — 제목(Heading 1, 20px) + 부제(12px) + 오른쪽 동작(주 동작은 하나) + 탭 줄. 빈자리는 창 끌기 자리 |
| `ListDetail` · `ListColumn` · `DetailColumn` · `DetailBar` · `BackButton` | `list-detail.tsx:20`·`:64`·`:82`·`:96`·`:108` | 목록과 상세가 같은 자리에 겹쳐 하나만 보이는 한 열(880px). ⌘[ 로 돌아온다 |
| kit `Card` | `kit.tsx:63` | 평평한 카드 — `cream`(옅은 면) 또는 `outline`(선만) |
| ui `Card` · `ClickableCard` · `SelectableCard` | `ui/display.tsx:236`·`:247`·`:278` | 갈래 색 카드, 누르는 카드, 고르는 카드 |
| ui `Section` · `MetadataList` · `Breadcrumbs` · `Stepper` | `ui/display.tsx:760`·`:534`·`:577`·`:641` | 구역, 이름과 값 목록, 경로, 단계 |
| ui `VStack` · `HStack` · `Grid` | `ui/layout.tsx:68`·`:82`·`:122` | 간격은 4px 눈금의 단계(`gap={1}` = 4px). 단계 밖의 값은 받지 않는다 |
| ui `Layout` · `LayoutHeader` · `LayoutContent` · `LayoutPanel` · `ResizeHandle` | `ui/layout.tsx:470`·`:507`·`:543`·`:569`·`:342` | 여러 칸 화면. 칸 경계는 0.5px `edge` 선 하나 |
| ui `Toolbar` | `ui/layout.tsx:720` | 도구 막대(roving tabindex) |
| ui `AppShell` · `SideNav` · `SideNavItem` · `SideNavSection` | `ui/shell.tsx:19`·`:91`·`:253`·`:305` | 창 틀. 사이드바 `panel` + 본문 `app`, 행 14/20·32px·반경 12, 기본 폭 280, 접으면 76px |
| `Appear` | `appear.tsx:5` | 나중에 선 것의 짧은 등장. 나가는 움직임은 없다 |
| `CollapsibleCard` · `ReadingHeader` | `reading.tsx:7`·`:20` | 문서 화면의 머리와 본문 밖 목록 |

### 대화·코드·검색

| 부품 | 자리 | 쓰임 |
|---|---|---|
| ui `ChatLayout` · `ChatMessageList` · `ChatMessage` · `ChatMessageBubble` | `ui/chat.tsx:52`·`:204`·`:253`·`:297` | 대화 열은 `--chat-column-max` 에서 멈추고 가운데. 내 말은 오른쪽 말풍선(`bubble-user`, 18), 답은 면 없이 열을 채운다. 대화 글 15/22 |
| ui `ChatComposer` · `ChatSendButton` | `ui/chat.tsx:411`·`:551` | 입력란 — `composer` 면 + 0.5px 링 + `shadow-composer`, 반경 12. 대화는 입력란 밑으로 지나간다(흐림 없이) |
| ui `CodeBlock` | `ui/code-block.tsx:28` | 여러 줄 코드. `syntax-background`, 1px `line`, 반경 8, 12/18 고정폭. 복사 단추는 가리키거나 포커스일 때(손가락이면 늘) |
| ui `CommandPalette*` | `ui/palette.tsx:6` 부터 | 검색 창 조각 — 48px 입력 줄, 줄은 메뉴 행 모양 |
| ui `Calendar` | `ui/calendar.tsx:48` | 날 32px 원, 고른 날 `bg-ink text-app`, 오늘은 가는 테두리와 600 |

### 훅

| 훅 | 자리 | 쓰임 |
|---|---|---|
| `useEntryAnimation` · `useAnimatedLayout` | `ui/hooks.ts:15`·`:24` | 처음 그린 요소는 움직이지 않는다. 레이아웃은 움직이지 않는다 |
| `useContainerReveal` | `ui/hooks.ts:59` | 가리키면 드러남 — 키보드 포커스(`focus-within`)와 손가락(`pointer: coarse`)에서도 보인다 |
| `useListFocus` · `useMediaQuery` | `ui/hooks.ts:97`·`:152` | 목록 키보드, 미디어 질의 |
| `cn` · `useResize` · `useNow` | `cn.ts` · `use-resize.ts` · `use-now.ts` | 클래스 잇기, 크기, 지금 시각 |

## 클래스 해부 — 다른 레포에 옮길 때

값은 `theme/components.css` 의 것이다. 토큰 이름은 `assets/tokens.css` 와 같다. 손가락 화면은 높이를 플랫폼 층의 역할 이름으로 바꾼다
(`--control-24` → `--control-sm`, `28` → `--control-md`, `32` → `--control`, `36` → `--control-lg`) — 마우스에서는 같은 값이고 손가락에서 한 단계 크다.

| 클래스 | 높이·크기 | 반경 | 면·선 | 글 | 상태 |
|---|---|---|---|---|---|
| `.ui-button` | 32(`-md` 28, `-sm` 24, `-lg` 36), 안 여백 4·12 | full | 잉크 6% 면 + 잉크 12% 1px 테 | 13·500 / 줄 20(`-sm` 12 / 16) | 올림·누름 잉크 10%, 누르는 동안 98%(50ms), 꺼짐 투명도 0.45, 켬(`aria-pressed`) `raised` |
| `.ui-button-primary` | 같음 | full | `ink` 채움, 테 없음 | `app` 색 | 올림 `ink` 88.5% + `app`, 꺼짐 잉크 14% 면 + 잉크 32% 글 |
| `.ui-button-ghost` | 같음 | full | 없음 | `ink-secondary` | 올림 `hover` 면 + `ink` |
| `.ui-button-danger` | 같음 | full | `danger` 채움 | `danger-ink` | 올림 밝기 1.08 |
| `.ui-icon-button` | 32×32(`md` 28, `sm` 24 + 아이콘 14) | full | 없음 | `ink-secondary` | 올림 `hover`, 누름 `pressed` |
| `.ui-link` | 글 크기 | — | 없음 | `accent-text` | 가리키면 밑줄 |
| `.ui-chip` | 22(`sm` 18), 안 여백 2·8, 아이콘 12 | full | `control` | 12·500 `ink-secondary`(`sm` 11) | `data-tone`: `danger`·`warning` 진한 채움, `success`·`info`·`accent`·`*-muted` 옅은 면 + 그 색 글, 갈래 색은 `tint-*` + `identity-*`, `outline` 은 안쪽 1px `line` |
| `.ui-pill` | 28, 안 여백 2·12 | full | `panel` + `hairline` 40% 1px 테 | 13·500 `ink-secondary` | 올림 `raised` + `ink` |
| `.ui-code-chip` | 둘레 글자의 0.93배, 안 여백 0·0.27em | 4 | 잉크 5% | 고정폭 `ink-secondary` | — |
| `.ui-kbd` | 18, 최소 폭 18 | 4 | 잉크 6% | 11 `ink-secondary` | 주 버튼 안에서는 `app` 18% |
| `.menu-surface` · `.popover-surface` | 메뉴 안 여백 6, 행 사이 1, 최소 폭 180 | 12 | `menu` + 잉크 10% 0.5px 테 + `shadow-menu` | `ink` | 들 때만 `animate-pop-in`, 닫히면 바로 사라진다 |
| `.ui-menu-row` | 30, 안 여백 4·8, 앞 아이콘 자리 16 | 6 | 없음 | 13·415 | 올림·키보드 `menu-hover`, 누름 `menu-active`, 위험 `danger` 글. 끝의 `.ui-menu-meta` 12 `ink-tertiary` |
| `.ui-menu-label` · `.ui-menu-separator` | 24 / 0.5px(위아래 5, 옆 8) | — | — / 잉크 10% | 12·500 `ink-tertiary` | — |
| `.ui-modal` · `.ui-scrim` | — | 14 | `menu` + 잉크 12% 0.5px 테 + `shadow-modal` / `scrim` | `ink` | 가림은 `fade-in` |
| `.ui-tooltip` | 최대 폭 320, 안 여백 4·8 | 6 | `ink`(뒤집은 면) | 12/16 `app` | 누를 수 없다 |
| `.ui-input` | 32(`sm` 28), 안 여백 0·10 | 8 | 잉크 3% + 1px `line` | 13/18, 자리표 `ink-tertiary`, 아이콘 14 | 포커스 테 `focus`, 틀림 테 `danger`, 꺼짐 0.5 |
| `.ui-switch` | 34×20(`sm` 28×16), 손잡이 16 흰색 | full | 꺼짐 `control` + 안쪽 1px `hairline`, 켬 `accent` | — | 손잡이는 `ease-move` 로 옮긴다 |
| `.ui-check` | 16 | 4(라디오 full) | 1px `hairline` / 고름 `accent` 채움 + `accent-ink` 표 | — | 꺼짐 0.45 |
| `.ui-status-dot` | 8 | full | `ink-tertiary`, 톤마다 상태색 | — | `data-pulse` 는 깜빡임(멈추는 반복) |
| `.ui-spinner` | 부르는 쪽 크기 | full | 1.75px 테(글자색 22% + 위쪽 글자색) | — | 0.8s 회전. 버튼·칩 안에서는 그 글자색 |
| `.ui-skeleton` · `.ui-progress` | — / 4 | 6 / full | 잉크 7% / 잉크 10% + 채움 `ink-secondary`(톤마다 상태색) | — | 뼈대는 반짝임, 막대는 240ms 로 자란다 |

반복하는 애니메이션(`infinite`)은 끝에 `var(--loop-play-state, running)` 을 단다 — 창이 뒤로 가거나 탭이 숨으면 멈춘다(`theme/base.css`, `loop-animations.test.ts`).

## 부품 없이 클래스만 쓰는 자리

`kit.css` 가 화면이 바로 쓰는 배치와 옛 이름 클래스를 둔다: `hstack`·`vstack`·`stack`·`spacer`·`truncate`·`scroll`·`readable`·`selectable`·`muted`·`caption`·`mono`,
`card`·`chip`·`list-row`·`inline-error`·`icon-button`·`floating`·`bubble`, 짜임 `page-header`·`list-column`·`detail-bar`·`form-row`. 새 화면은 부품을 먼저 쓴다.

## 부품을 더할 때

1. 정말 없는지 본다 — 이 표, `ui/index.ts`, 점검 화면(`gallery.tsx`, 개발 주소 `#/kit/fixture`)
2. 부품층(`ui/`)에 한 번 짓는다. 모양은 `theme/components.css` 의 `.ui-<이름>` 클래스 하나로, 값은 토큰만
3. 이 앱의 기본값이 필요하면 `kit.tsx` 에 감싼다
4. 점검 화면에 전 상태(기본·올림·포커스·누름·꺼짐·로딩·두 skin)를 늘어놓는다
5. 키보드(역할·화살표·Esc·포커스 돌려주기)와 손가락(누르는 자리 44px, 올림 없이 보이기)을 같이 짓는다
