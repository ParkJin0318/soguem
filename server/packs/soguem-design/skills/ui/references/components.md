# 부품

soguem `rust/crates/ui-kit` 의 부품 목록과, 다른 레포에 같은 모양을 옮길 때 쓰는 클래스 해부다. 자리(`file:line`)는 `rust/crates/` 에서 센
그 부품의 `pub fn` 줄이다 — `xtask/tests/design_tokens.rs` 가 본다. 설치본의 팩을 다른 판의 체크아웃과 같이 읽으면 줄이 어긋날 수 있으니 그때는 이름으로 찾는다.

## 차례

- [두 층 — kit 와 ui](#두-층--kit-와-ui)
- [고르기 표](#고르기-표)
- [클래스 해부 — 다른 레포에 옮길 때](#클래스-해부--다른-레포에-옮길-때)
- [부품 없이 클래스만 쓰는 자리](#부품-없이-클래스만-쓰는-자리)
- [부품을 더할 때](#부품을-더할-때)

## 두 층 — kit 와 ui

| 층 | 자리 | 무엇 | 들이기 |
|---|---|---|---|
| 모양 | `theme/components.css` | 클래스 하나가 부품 하나(`.ui-*`). 크기·굵기·반경·색을 정한다 | `soguem-ui/page/styles.css` 가 `theme/index.css` 로 들인다 |
| 부품층 | `ui/*.rs` | 예전 Astryx 의 이름·props 를 같은 뜻으로 받는 Dioxus 부품. 클래스를 건다 | `ui_kit::ui` |
| kit | `kit/*.rs`·`form.rs`·`list_detail.rs` | 부품층에 이 앱의 기본값(크기·한국어 라벨)을 건 한 벌. 모든 탭이 같은 것을 쓴다 | `ui_kit` |

- 화면은 kit 를 먼저 찾고, kit 에 없는 것(Text·Heading·Item·SegmentedControl·Banner…)은 부품층에서 가져온다. 둘 다 없으면 「부품을 더할 때」
- kit 가 뿌리 요소에 남기는 예전 클래스 이름(`button`·`chip`·`card`·`input`)은 화면의 CSS 가 자리를 잡는 표식이다. 모양을 그 이름에 걸지 않는다
- 부품이 제 요소에 거는 속성(`data-size`·`data-tone`)은 덮지 않는다. kit 의 값은 `data-kit-*` 다
- 떠 있는 것(메뉴·후보 판·툴팁·창·토스트)은 전부 브라우저의 top layer 다(`ui/layer.rs` — popover + CSS anchor positioning). 제자리에 그린다 — 조상의 `overflow`·`transform` 에 잘리지 않는다.
  예외는 누른 자리 메뉴(`ContextMenu`) 하나다: 그 점의 1px 닻을 열린 창(`<dialog>`) 안이나 body 에 포털로 둔다(transform 조상과 창 밖 inert 때문). `position: fixed` 로 body 에 그린 판은 열린 창 뒤에 깔린다

## 고르기 표

### 글

| 부품 | 자리 | 쓰임 |
|---|---|---|
| `Text` | `ui-kit/src/ui/text.rs:71` | type: `body` 13/18·415, `label` 13/18·500, `supporting` 12/16, `large` 15/22(대화), `code` 12/18 고정폭, `display-*` 20/26·600. color: primary·secondary·tertiary·accent·danger…, `max_lines`, `has_tabular_numbers` |
| `Heading` | `ui-kit/src/ui/text.rs:133` | level 1 = 20(탭 제목), 3 = 구역 제목. `accessibility_level` 로 읽는 단계를 따로 준다 |
| `Code` · `Kbd` · `Divider` | `ui-kit/src/ui/text.rs:166`·`:180`·`:191` | 글 속 코드(`.ui-code-chip`), 키캡, 가름선 |
| `Markdown` | `ui-kit/src/markdown.rs:218` | 문서·대화·미팅 요약이 같이 쓴다. 허용 태그만, 링크는 바깥 브라우저 |
| `MarkedText` · `Shortcut` · `SectionTitle` | `ui-kit/src/kit/page.rs:159`·`:172`·`:177` | 찾은 낱말 강조, 단축키 줄, 묶음 제목 + 끝 동작 |
| `Timestamp` · `Timer` | `ui-kit/src/ui/display/time.rs:67`·`:101` | 시각 글은 `time_text.rs` 의 꼴(`time_text`·`relative_time`…). 바뀌는 수는 `tabular-nums` |

### 버튼

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `Button` | `ui-kit/src/kit/button.rs:38` | variant `default`(씻은 pill)·`primary`(잉크 pill, 한 묶음에 하나)·`brand`(= primary)·`ghost`·`danger`·`link`(글 속 동작). size md 32·sm 28·xs 24. `pending` 은 도는 표시, `aria_pressed` 면 켜고 끄는 버튼 |
| kit `IconButton` | `ui-kit/src/kit/button.rs:94` | 면 없는 원형. `label` 이 툴팁이자 접근성 이름. size sm 28(기본)·xs 24·md 32 |
| kit `CopyButton` | `ui-kit/src/kit/button.rs:139` | 누르면 잠시 체크로 바뀐다. 체크는 튀며 선다(`.ui-check-pop`) |
| ui `Button`·`IconButton`·`ToggleButton`·`ButtonGroup` | `ui-kit/src/ui/button.rs:64`·`:113`·`:162`·`:207` | 부품층 이름. 크기 lg 36·md 32·sm 28·xs 24 |
| ui `Link` | `ui-kit/src/ui/display/icon.rs:135` | 글 속 링크(`.ui-link`, 강조 글자, 가리키면 밑줄) |

### 칩·상태

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `Chip` | `ui-kit/src/kit/page.rs:77` | 상태·분류 라벨. role: `red`(실패, 진한 채움)·`brand`(판단 대기, 진한 경고 채움)·`blue`·`green`·`purple`·`yellow`(옅은 갈래 면)·`accent`(강조 16% 면 + `accent-text`, 진행 중·추천). role 없음은 회색 칩(`control` 면 + `ink-secondary`) |
| kit `Badge` | `ui-kit/src/kit/page.rs:84` | 판단을 기다리는 수. 0 이면 그리지 않는다 |
| ui `Badge`·`Token` | `ui-kit/src/ui/display/chip.rs:74`·`:102` | 톤을 직접 고르는 칩, 지울 수 있는 토큰 |
| kit `StatusDot` | `ui-kit/src/kit/page.rs:196` | 8px 점. 색만으로 말하지 않는다 — `label` 을 단다. `pulse` 는 정말 살아 있는 것만. `green` 으로 바뀌는 순간 한 번 튄다(처음부터 `green` 이면 서 있다) |
| kit `Spinner` · `ProgressBar` | `ui-kit/src/kit/page.rs:148`·`:219` | 도는 표시, 진행 막대 4px. 도는 표시는 300ms 넘게 걸릴 것에만. 막대의 값이 바뀌면 채움이 500ms 로 미끄러진다(폭이 아니라 `translate`) |
| ui `Skeleton` | `ui-kit/src/ui/display/progress.rs:48` | 올 것의 모양으로 자리를 지킨다. 300ms 가 지나야 반짝이기 시작한다(빨리 오는 것이 깜빡이지 않게) |
| kit `Banner` · `InlineError` | `ui-kit/src/kit/notice.rs:7`·`:19` | 알림 줄(상태 아이콘을 곁들인다), 실패한 것 옆의 오류 + 다시 시도 |
| ui `Banner` | `ui-kit/src/ui/display/notice.rs:52` | status info·warning·error·success, 떠 있을 때만 그림자 |

### 입력·폼

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `Field` · `FieldScope` | `ui-kit/src/kit/fields.rs:54`·`:48` | 라벨 + 힌트 + 입력. 라벨을 누르면 입력이 포커스를 받는다 |
| kit `TextField` · `SearchField` · `TextArea` | `ui-kit/src/kit/fields.rs:76`·`:134`·`:139` | `.ui-input` 상자 안의 `.ui-input-control`. 포커스는 상자 테두리 색(링이 아니다) |
| kit `Select` | `ui-kit/src/kit/fields.rs:213` | 여럿 가운데 하나. 네이티브 `<select>` 를 쓰지 않는다(`xtask/tests/architecture.rs` 가 막는다) |
| kit `ComboField` | `ui-kit/src/kit/combo_field.rs:31` | 고를 수 있는 입력(후보 좁히기는 `combo.rs`) |
| kit `Toggle` | `ui-kit/src/kit/fields.rs:245` | `button { role: "switch", aria_checked }` |
| kit `Slider` · `TimePicker` | `ui-kit/src/kit/fields.rs:271`·`:299` | 연속 값, 시각 |
| kit `Tabs` | `ui-kit/src/kit/tabs.rs:47` | 밑줄 탭(`role="tablist"`, ←→·Home·End). 밑줄 하나가 고른 탭으로 미끄러져 간다(200ms). `TabsVariant::Segmented` 는 갈래 단추. `panel` 에 탭 내용 요소의 id 를 주면 탭을 바꿀 때 그 내용이 짧게 바뀌어 든다(`.ui-swap`) |
| ui `SegmentedControl` · `SegmentedControlItem` | `ui-kit/src/ui/form/tabs.rs:49`·`:85` | 둘·셋 가운데 하나. 고른 것은 `raised` 면 — 면 하나가 고른 갈래로 미끄러져 간다(200ms). `panel_id` 를 주면 `aria-controls` 가 달리고 고른 것이 바뀔 때 그 내용이 짧게 바뀌어 든다. ui `TabList` 는 고른 `Tab` 의 `panel_id` 로 같은 일을 한다 |
| ui `CheckboxInput` · `CheckboxList` · `RadioList` | `ui-kit/src/ui/form/toggle.rs:119`·`:202`·`:267` | `.ui-check` 16px 칸 |
| ui `Tokenizer` · `TypeaheadItem` | `ui-kit/src/ui/form/tokenizer.rs:109`·`:55` | 토큰 입력 |
| `FormRow` · `ToggleRow` · `NoticeBar` · `ProblemRow` | `ui-kit/src/form.rs:17`·`:38`·`:67`·`:72` | 설정 폼의 행 — 라벨은 폭이 같은 왼쪽 칸, 설명과 컨트롤은 오른쪽. 켜고 끄는 행은 스위치가 오른쪽 끝 |

### 떠 있는 층

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `Menu` · `ContextMenu` | `ui-kit/src/kit/menu.rs:137`·`:214` | 단추에 붙는 메뉴, 누른 자리 메뉴. ↑↓·Home·End·글자 찾기·Enter·Esc. 닻 쪽 모서리에서 들고(140ms) 닫히면 물러난다(100ms) |
| ui `DropdownMenu` · `MoreMenu` | `ui-kit/src/ui/overlay/menu.rs:445`·`:595` | 부품층 메뉴, [⋯] 메뉴 |
| ui `Popover` · `use_popover` | `ui-kit/src/ui/overlay/popover.rs:221`·`:180` | 닻에 붙는 판. 메뉴와 같이 들고 난다 — 물러나는 동안에는 닫히기 전의 내용을 그대로 보인다(inert) |
| kit `Tooltip` · `TooltipHost` | `ui-kit/src/kit/tooltip.rs:17`·`:121` | 대개 `title` 속성만 단다 — 앱 뿌리의 `TooltipHost` 가 띄운다 |
| ui `HoverCard` | `ui-kit/src/ui/overlay/hover.rs:471` | 가리키면 뜨는 카드. 손가락·키보드에서도 닿는 길을 따로 둔다. 팝오버와 같이 들고 난다 |
| kit `Dialog` · `ConfirmDialog` | `ui-kit/src/kit/dialog.rs:48`·`:102` | `<dialog>` 의 `showModal()`. 바깥은 inert, 닫히면 연 요소로 포커스. `ConfirmDialog` 는 `danger` 면 위험 채움 + [취소]에 포커스(실수의 Enter 가 지우지 않게), 아니면 주 버튼 + 그 버튼에 포커스. 97% 에서 200ms 로 들고 닫히면 가림과 함께 100ms 로 물러난다 |
| ui `Drawer` | `ui-kit/src/ui/overlay/dialog.rs:345` | 옆에서 드는 서랍(`.ui-drawer` — 28px 옆에서 240ms, 닫히면 100ms 로 물러난다) |
| ui `use_toast` | `ui-kit/src/ui/overlay/toast.rs:132` | 잠깐 뜨는 알림 |

### 목록·표

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `ListRow` · `ListGroupHeader` | `ui-kit/src/kit/page.rs:110`·`:105` | 목록 행(올림 `hover`, 고름 `raised`), 묶음 이름·날짜. `fresh` 는 새로 온 행을 한 번 비춘다(`.ui-flash`, `use_fresh` 가 고른다) |
| ui `Item` · `List` · `ListItem` | `ui-kit/src/ui/list.rs:62`·`:209`·`:247` | 앞 아이콘 · 이름(13px 한 줄) · 설명(12px) · 끝 내용. 반경 12(`rounded-xl` — 파일 머리 주석의 8 은 옛 값, 클래스만 쓰는 `.list-row` 는 8), compact 30px 안팎. `RiseScope` 안에서 처음 서는 묶음은 차례로 올라온다 |
| ui `TreeList` · `Outline` | `ui-kit/src/ui/list.rs:519`·`:663` | 나무(APG tree view, 이음선 없이 들여쓰기로만 깊이), 문서 목차. 나무는 처음 설 때 보이는 행이 차례로 올라온다 |
| kit `Collapsible` · ui `CollapsibleGroup` | `ui-kit/src/kit/page.rs:241`·`ui-kit/src/ui/list.rs:858` | 접기. `aria-expanded`·`aria-controls`, 꺾쇠 12px. 높이가 220ms 로 접히고 펼쳐지며(`.ui-fold`) 꺾쇠가 같은 박자로 돈다. 접힌 내용은 inert 라 탭도 읽기 도구도 닿지 않는다 |
| `VirtualList` | `ui-kit/src/virtual_list.rs:255` | 긴 목록. 차례로 올라오기를 끈다(`RiseScope { off: true }`) — 굴릴 때마다 행이 새로 서기 때문이다 |
| ui `Table` | `ui-kit/src/ui/table.rs:129` | 머리 12px·500·ink-tertiary, 행 사이 `line` 1px, 좁으면 가로로 민다 |
| kit `Empty` | `ui-kit/src/kit/page.rs:92` | 빈 자리 — 한 줄과 동작 하나, 가운데 |
| ui `EmptyState` | `ui-kit/src/ui/display/notice.rs:131` | 부품층 빈 자리. 설 때 4px 올라오며 든다(`.ui-empty`) — kit `Empty` 도 이것이다 |

### 짜임·틀

| 부품 | 자리 | 쓰임 |
|---|---|---|
| kit `PageHeader` | `ui-kit/src/kit/page.rs:17` | 탭의 머리 — 제목(Heading 1, 20px) + 부제(12px) + 오른쪽 동작(주 동작은 하나) + 탭 줄. 빈자리는 창 끌기 자리 |
| `ListDetail` · `ListColumn` · `DetailColumn` · `DetailBar` · `BackButton` | `ui-kit/src/list_detail.rs:77`·`:153`·`:190`·`:226`·`:245` | 목록과 상세가 같은 자리에 겹쳐 하나만 보이는 한 열(880px). ⌘[ 로 돌아온다. 상세는 열릴 때 올라오며 서고(240ms), `DetailColumn` 의 `swap` 에 고른 것의 열쇠를 주면 바뀔 때마다 내용이 짧게 바뀌어 든다(180ms). 두 열 모두 `RiseScope` 를 열어 첫 묶음이 차례로 올라온다. 상세에서 돌아온 목록은 짧게 든다 |
| kit `Card` | `ui-kit/src/kit/page.rs:49` | 평평한 카드 — `cream`(옅은 면) 또는 `outline`(선만) |
| ui `Card` · `ClickableCard` · `SelectableCard` | `ui-kit/src/ui/display/card.rs:88`·`:108`·`:165` | 갈래 색 카드, 누르는 카드, 고르는 카드. 누르는·고르는 카드만 올리면 2px 뜨며 그림자가 한 단계 뜨고(`.ui-lift`, `shadow-float`, Midnight 는 없다) 누르는 동안 98.5% 다. 카드 안의 화살표에 `.ui-nudge` 를 달면 올릴 때 2px 민다. 셋 다 `RiseScope` 안에서 처음 설 때 차례로 올라온다 |
| ui `Section` · `MetadataList` · `Breadcrumbs` · `Stepper` | `ui-kit/src/ui/display.rs:97`·`ui-kit/src/ui/display/metadata.rs:41`·`ui-kit/src/ui/display/breadcrumbs.rs:36`·`ui-kit/src/ui/display/stepper.rs:89` | 구역, 이름과 값 목록, 경로, 단계 |
| ui `VStack` · `HStack` · `Grid` | `ui-kit/src/ui/layout.rs:246`·`:280`·`:380` | 간격은 4px 눈금의 단계(`gap: 1` = 4px). 단계 밖의 값은 받지 않는다 |
| ui `Layout` · `LayoutHeader` · `LayoutContent` · `LayoutPanel` · `ResizeHandle` | `ui-kit/src/ui/layout.rs:444`·`:499`·`:551`·`:584`·`ui-kit/src/ui/layout/resize.rs:377` | 여러 칸 화면. 칸 경계는 0.5px `edge` 선 하나 |
| ui `Toolbar` | `ui-kit/src/ui/layout/toolbar.rs:88` | 도구 막대(roving tabindex) |
| ui `AppShell` · `SideNav` · `SideNavItem` · `SideNavSection` | `ui-kit/src/ui/shell.rs:13`·`:192`·`:294`·`:370` | 창 틀. 사이드바 `panel` + 본문 `app`, 행 14/20·32px·반경 12, 기본 폭 280, 접으면 76px |
| `Appear` | `ui-kit/src/appear.rs:10` | 나중에 선 것의 짧은 등장. 나가는 움직임은 없다. 기본은 `SlideUp`(4px). 카드 묶음은 `index` 를 주면 40ms 씩 늦게 차례로 올라온다(늦춤은 120ms 까지 — 다 합쳐 300ms 안). 처음 그린 화면의 목록은 `RiseScope` 가 맡는다 |
| `CollapsibleCard` · `ReadingHeader` | `ui-kit/src/reading.rs:10`·`:20` | 문서 화면의 머리와 본문 밖 목록 |

### 움직임

| 부품 | 자리 | 쓰임 |
|---|---|---|
| ui `RiseScope` · `Rise` · `use_rise` · `rise_style` | `ui-kit/src/ui/motion.rs:113`·`:177`·`:125`·`:108` | 처음 설 때 차례로 올라오기. `RiseScope` 가 자리를 열면 그 안에서 마운트되는 `Item`·`ListRow`·카드·`Rise` 가 차례대로 40ms 씩 늦게 올라온다(늦춤은 앞 12개까지, 자리는 40개까지). 자리는 첫 묶음이 서고 160ms 뒤에 닫혀서 나중에 온 행과 다시 그리기는 움직이지 않고, 올라온 뒤에는 클래스가 빠져 구역을 다시 열어도 되풀이하지 않는다. `on` 이 바뀌면 다시 열린다(고른 것이 바뀐 상세), `off` 는 끈다(가상 목록·떠 있는 층), `from` 은 앞에 손으로 준 차례만큼 건너뛴다. 손으로 차례를 줄 때는 `Rise { index }` |
| ui `Swap` · `use_swap` | `ui-kit/src/ui/motion.rs:225`·`:219` | 고른 것이 바뀔 때 내용이 4px 올라오며 든다(180ms). 다시 마운트하지 않고 같은 요소에서 되풀이한다(쌍둥이 키프레임). 처음에는 서 있다 |
| ui `use_pop` | `ui-kit/src/ui/motion.rs:254` | 값이 참으로 바뀐 순간에만 `ui-check-pop` 을 준다 — 끝남 체크. 처음부터 참이면 주지 않는다 |
| ui `use_fresh` | `ui-kit/src/ui/motion.rs:279` | 처음 읽은 뒤에 들어온 id 만 1.8초 동안 돌려준다 — 그 행에 `ui-flash` 를 단다. `scope`(목록의 열쇠)가 바뀌면 새 것으로 치지 않는다. 아직 읽지 못한 동안은 `scope` 를 빈 값으로 둬서 첫 읽기가 통째로 번쩍이지 않게 한다 |
| ui `ProgressRing` | `ui-kit/src/ui/motion.rs:320` | 둥근 진행(기본 36px, 선 3). 값이 바뀌면 500ms 로 따라가고 다 차면 `success` 색이다. 안에 수를 넣을 수 있다 |

### 대화·코드·검색

| 부품 | 자리 | 쓰임 |
|---|---|---|
| ui `ChatLayout` · `ChatMessageList` · `ChatMessage` · `ChatMessageBubble` | `ui-kit/src/ui/chat.rs:128`·`:273`·`:331`·`:403` | 대화 열은 `--chat-column-max` 에서 멈추고 가운데. 내 말은 오른쪽 말풍선(`bubble-user`, 18), 답은 면 없이 열을 채운다. 대화 글 15/22 |
| ui `ChatComposer` · `ChatSendButton` | `ui-kit/src/ui/chat.rs:565`·`:727` | 입력란 — `composer` 면 + 0.5px 링 + `shadow-composer`, 반경 12. 대화는 입력란 밑으로 지나간다(흐림 없이) |
| ui `CodeBlock` | `ui-kit/src/ui/code_block.rs:70` | 여러 줄 코드. `syntax-background`, 1px `line`, 반경 8, 12/18 고정폭. 복사 단추는 가리키거나 포커스일 때(손가락이면 늘) |
| ui `CommandPalette*` | `ui-kit/src/ui/palette.rs:8` 부터 | 검색 창 조각 — 48px 입력 줄, 줄은 메뉴 행 모양 |
| ui `Calendar` | `ui-kit/src/ui/calendar.rs:153` | 날 32px 원, 고른 날 `bg-ink text-app`, 오늘은 가는 테두리와 600 |

### 훅

| 훅 | 자리 | 쓰임 |
|---|---|---|
| `use_entry_animation` · `use_animated_layout` | `ui-kit/src/ui/hooks.rs:102`·`:255` | 처음 그린 요소는 움직이지 않는다. 레이아웃은 움직이지 않는다 |
| `use_presence` · `use_held` | `ui-kit/src/ui/hooks.rs:112`·`:134` | 닫힌 뒤에도 물러나는 동안(150ms) 요소를 남긴다, 그동안 보일 마지막 내용을 쥔다. 떠 있는 층을 새로 지을 때만 쓴다 |
| `use_selection_indicator` | `ui-kit/src/ui/hooks.rs:234` | 고른 항목의 자리를 재서 표시 하나(`.ui-indicator`)를 옮긴다. 처음과 크기가 바뀔 때는 미끄러지지 않고 선다 |
| `use_container_reveal` | `ui-kit/src/ui/hooks.rs:319` | 가리키면 드러남 — 키보드 포커스(`focus-within`)와 손가락(`pointer: coarse`)에서도 보인다 |
| `use_list_focus` · `use_media_query` | `ui-kit/src/ui/hooks.rs:432`·`:452` | 목록 키보드, 미디어 질의 |
| `cn` · `use_resize` · `use_now` | `ui-base/src/cn/mod.rs:325`·`ui-base/src/use_resize.rs:47`·`ui-base/src/use_now.rs:6` | 클래스 잇기, 크기, 지금 시각 |

## 클래스 해부 — 다른 레포에 옮길 때

값은 `theme/components.css` 의 것이다. 토큰 이름은 `assets/tokens.css` 와 같다. 손가락 화면은 높이를 플랫폼 층의 역할 이름으로 바꾼다
(`--control-24` → `--control-sm`, `28` → `--control-md`, `32` → `--control`, `36` → `--control-lg`) — 마우스에서는 같은 값이고 손가락에서 한 단계 크다.

| 클래스 | 높이·크기 | 반경 | 면·선 | 글 | 상태 |
|---|---|---|---|---|---|
| `.ui-button` | 32(`-md` 28, `-sm` 24, `-lg` 36), 안 여백 4·12 | full | 잉크 6% 면 + 잉크 12% 1px 테 | 13·500 / 줄 20(`-sm` 12 / 16) | 올림·누름 잉크 10%, 누르는 동안 98%(50ms 로 들어가고 떼면 160ms `ease-settle` 로 풀린다), 꺼짐 투명도 0.45, 켬(`aria-pressed`) `raised` |
| `.ui-button-primary` | 같음 | full | `ink` 채움, 테 없음 | `app` 색 | 올림 `ink` 88.5% + `app`, 꺼짐 잉크 14% 면 + 잉크 32% 글 |
| `.ui-button-ghost` | 같음 | full | 없음 | `ink-secondary` | 올림 `hover` 면 + `ink` |
| `.ui-button-danger` | 같음 | full | `danger` 채움 | `danger-ink` | 올림 밝기 1.08 |
| `.ui-icon-button` | 32×32(`md` 28, `sm` 24 + 아이콘 14) | full | 없음 | `ink-secondary` | 올림 `hover`, 누름 `pressed` |
| `.ui-link` | 글 크기 | — | 없음 | `accent-text` | 가리키면 밑줄 |
| `.ui-chip` | 22(`sm` 18), 안 여백 2·8, 아이콘 12 | full | `control` | 12·500 `ink-secondary`(`sm` 11) | `data-tone`: `danger`·`warning` 진한 채움, `success`·`info`·`accent`·`*-muted` 옅은 면 + 그 색 글, 갈래 색은 `tint-*` + `identity-*`, `outline` 은 안쪽 1px `line` |
| `.ui-pill` | 28, 안 여백 2·12 | full | `panel` + `hairline` 40% 1px 테 | 13·500 `ink-secondary` | 올림 `raised` + `ink`, 누르는 동안 98%(버튼과 같다) |
| `.ui-code-chip` | 둘레 글자의 0.93배, 안 여백 0·0.27em | 4 | 잉크 5% | 고정폭 `ink-secondary` | — |
| `.ui-kbd` | 18, 최소 폭 18 | 4 | 잉크 6% | 11 `ink-secondary` | 주 버튼 안에서는 `app` 18% |
| `.menu-surface` · `.popover-surface` | 메뉴 안 여백 6, 행 사이 1, 최소 폭 180 | 12 | `menu` + 잉크 10% 0.5px 테 + `shadow-menu` | `ink` | `[popover]` 면 닻 쪽 모서리(`transform-origin`)에서 97% + 2px → 제자리 140ms `ease-settle`, 닫히면 100ms `ease-exit` 로 물러난다(`@starting-style` + `display`·`overlay` 의 `allow-discrete`) |
| `.ui-menu-row` | 30, 안 여백 4·8, 앞 아이콘 자리 16 | 6 | 없음 | 13·415 | 올림·키보드 `menu-hover`, 누름 `menu-active`, 위험 `danger` 글. 끝의 `.ui-menu-meta` 12 `ink-tertiary` |
| `.ui-menu-label` · `.ui-menu-separator` | 24 / 0.5px(위아래 5, 옆 8) | — | — / 잉크 10% | 12·500 `ink-tertiary` | — |
| `.ui-modal` · `.ui-drawer` · `.ui-scrim` | — | 14 / 서랍 0 | `menu` + 잉크 12% 0.5px 테 + `shadow-modal` / `scrim` | `ink` | `<dialog>` 면 97%(서랍은 28px 옆)에서 200ms(서랍 240ms)로 들고 100ms 로 물러난다. 가림(`::backdrop`)도 같이 옅어진다. 손으로 짓는 가림 `.ui-scrim` 은 `fade-in` |
| `.ui-tooltip` | 최대 폭 320, 안 여백 4·8 | 6 | `ink`(뒤집은 면) | 12/16 `app` | 누를 수 없다 |
| `.ui-input` | 32(`sm` 28), 안 여백 0·10 | 8 | 잉크 3% + 1px `line` | 13/18, 자리표 `ink-tertiary`, 아이콘 14 | 포커스 테 `focus`, 틀림 테 `danger`, 꺼짐 0.5 |
| `.ui-switch` | 34×20(`sm` 28×16), 손잡이 16 흰색 | full | 꺼짐 `control` + 안쪽 1px `hairline`, 켬 `accent` | — | 손잡이는 `ease-move` 로 옮긴다 |
| `.ui-check` | 16 | 4(라디오 full) | 1px `hairline` / 고름 `accent` 채움 + `accent-ink` 표 | — | 꺼짐 0.45 |
| `.ui-status-dot` | 8 | full | `ink-tertiary`, 톤마다 상태색 | — | `data-pulse` 는 깜빡임(멈추는 반복) |
| `.ui-spinner` | 부르는 쪽 크기 | full | 1.75px 테(글자색 22% + 위쪽 글자색) | — | 0.8s 회전. 버튼·칩 안에서는 그 글자색 |
| `.ui-skeleton` · `.ui-progress` | — / 4 | 6 / full | 잉크 7% / 잉크 10% + 채움 `ink-secondary`(톤마다 상태색) | — | 뼈대는 반짝임, 막대의 채움은 `--ui-progress`(0~1)만큼 500ms 로 미끄러진다(`translate`) |
| `.ui-breathe` | 글 크기 | — | 없음 | 놓인 자리의 글 | 하는 중인 글이 숨 쉰다 — 투명도 0.45 ↔ 1, 1.8s(멈추는 반복). 끝난 글에는 두지 않는다 |
| `.ui-lift` · `.ui-nudge` | — | — | 없음 | — | 가리키면 2px 뜨고 그림자가 든다(`--ui-lift-shadow`, 기본 `shadow-float`), 180ms `ease-move`. 누르는 동안 제자리 98.5%. 안의 `.ui-nudge` 는 2px 민다(카드 밖에서는 `.ui-nudge-host` 가 가리킴을 받는다). `hover: hover` 에서만, 꺼지면 없다. `translate`·`scale` 낱 속성이라 `transform` 과 겹치지 않는다 |
| `.ui-rise` | — | — | 없음 | — | 8px 아래에서 올라오며 선다, 240ms `ease-move`. `--ui-i` × 40ms 만큼 늦다. 끝나면 남는 것이 없다(`backwards`) — 클래스는 올라온 뒤에 뺀다 |
| `.ui-swap`(`.ui-swap-again`) · `.ui-empty` | — | — | 없음 | — | 4px 아래에서 올라오며 든다, 180ms. 되풀이하려면 `.ui-swap-again` 을 번갈아 단다(이름이 다른 같은 키프레임) |
| `.ui-check-pop` · `.ui-flash` | — | — | 없음 / 강조 22% 면 + 3px 링이 스러진다 | — | 40% 에서 튀며 선다, 220ms `ease-overshoot` / 1.5s `ease-glow` 한 번. 둘 다 그 순간에만 달았다 뺀다 |
| `.ui-ring` | 부르는 쪽 크기 | full | 길 `line`, 값 `accent`(다 차면 `success`) | 11·500 `ink-secondary` | 값은 500ms `ease-move` 로 따라간다 |
| `.ui-fold` | 격자 행 `0fr ↔ 1fr` | — | 없음 | — | `data-open` 이면 펼침. 220ms `ease-fold` 로 높이와 투명도가 같이 움직인다. 바로 아래 자식 하나가 넘침을 자르고(펼친 뒤에는 풀린다) 안 여백은 그 안쪽 요소에 둔다. 접힌 동안 `inert` 를 같이 건다 |
| `.ui-indicator` | 고른 항목의 상자(`data-kind="tab"` 은 양옆 8 안쪽의 2px 밑줄) | full | `raised`(탭은 `ink`) | — | `--indicator-x`·`-y`·`-w`·`-h` 로 옮긴다, 200ms `ease-settle`. 담는 줄은 `position: relative`, 항목은 그 위에 선다 |

반복하는 애니메이션(`infinite`)은 끝에 `var(--loop-play-state, running)` 을 단다 — 창이 뒤로 가거나 탭이 숨으면 멈춘다(`theme/base.css`, `ui-kit/tests/loop_animations.rs`).

## 부품 없이 클래스만 쓰는 자리

`kit.css` 가 화면이 바로 쓰는 배치와 옛 이름 클래스를 둔다: `hstack`·`vstack`·`stack`·`spacer`·`truncate`·`scroll`·`readable`·`selectable`·`muted`·`caption`·`mono`,
`card`·`chip`·`list-row`·`inline-error`·`icon-button`·`floating`·`bubble`, 짜임 `page-header`·`list-column`·`detail-bar`·`form-row`. 새 화면은 부품을 먼저 쓴다.

## 부품을 더할 때

1. 정말 없는지 본다 — 이 표, `ui/mod.rs`, 점검 화면(`gallery.rs`, 개발 주소 `#/kit/fixture`)
2. 부품층(`ui/`)에 한 번 짓는다. 모양은 `theme/components.css` 의 `.ui-<이름>` 클래스 하나로, 값은 토큰만
3. 이 앱의 기본값이 필요하면 `kit/` 에 감싼다
4. 점검 화면에 전 상태(기본·올림·포커스·누름·꺼짐·로딩·두 skin)를 늘어놓는다
5. 키보드(역할·화살표·Esc·포커스 돌려주기)와 손가락(누르는 자리 44px, 올림 없이 보이기)을 같이 짓는다
