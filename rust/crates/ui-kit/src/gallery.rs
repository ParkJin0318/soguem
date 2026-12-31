use ui_base::prelude::*;

use crate::appear::Appear;
use crate::combo::ComboOption;
use crate::form::{FormRow, NoticeBar, ProblemRow, ToggleRow};
use crate::icons::{ArrowRight, Bell, CircleCheck, FileText, Plus, RefreshCw, Settings, Trash2};
use crate::kit::{
    Badge, Banner, Bubble, Button, ButtonVariant, Card, CardStyle, Chip, Collapsible, ComboField, ConfirmDialog, ContextMenu, ContextMenuAt, CopyButton,
    Dialog, Empty, Field, IconButton, InlineError, ListGroupHeader, ListRow, MarkedPart, MarkedText, Menu, MenuAlign, MenuItem, MenuTrigger, PageHeader,
    ProgressBar, Role, SearchField, SectionTitle, Select, SelectOption, Shortcut, Size, Slider, Spinner, StatusDot, TabOption, Tabs, TabsVariant, TextArea,
    TextField, TimePicker, Toggle, Tooltip,
};
use crate::list_detail::{DetailColumn, ListColumn, ListDetail};
use crate::markdown::Markdown;
use crate::reading::{CollapsibleCard, ReadingHeader};
use crate::ui::{
    self, ClickableCard, CollapsibleGroup, CollapsibleGroupType, ControlLayout, ControlSize, Drawer, HoverCard, ItemDensity, Popover, ProgressRing, Rise,
    RiseScope, SegmentedControl, SegmentedControlItem, SelectableCard, Swap, Text, TextColor, TextType, TreeList, TreeListItemData, use_fresh, use_pop,
};

const SAMPLE: &str = "# 제목 하나

## 제목 둘

본문은 **굵은 글**과 `인라인 코드`, [링크](https://example.com), ~~지운 글~~을 섞습니다.

### 제목 셋

- 목록 하나
- 목록 둘
  - 안쪽 목록

1. 차례 하나
2. 차례 둘

- [x] 끝난 일
- [ ] 남은 일

> 인용 한 줄

```rust
const ANSWER: u32 = 42;
```

| 열 | 값 |
|---|---|
| 가 | 1 |
| 나 | 2 |

---

<kbd>⌘</kbd> + <kbd>K</kbd> 로 엽니다.
";

fn combo_options() -> Vec<ComboOption> {
    let group = Some("묶음 이름".to_owned());
    vec![
        ComboOption { detail: Some("원격의 기본 브랜치".to_owned()), recommended: true, ..ComboOption::new("develop") },
        ComboOption::new("main"),
        ComboOption { detail: Some("설명은 흐리게 붙는다".to_owned()), group: group.clone(), ..ComboOption::new("묶음의 첫 값") },
        ComboOption { group, ..ComboOption::new("둘째 값") },
    ]
}

fn choices() -> Vec<SelectOption<&'static str>> {
    vec![SelectOption::new("a", "첫째"), SelectOption::new("b", "둘째"), SelectOption::new("c", "셋째")]
}

fn tree() -> Vec<TreeListItemData> {
    let document =
        |id: &str, label: &str| TreeListItemData { start_content: Some(rsx! { FileText { size: 16 } }), ..TreeListItemData::new(id, rsx! { "{label}" }) };
    vec![
        TreeListItemData {
            is_expanded: true,
            children: vec![TreeListItemData { is_selected: true, ..document("picked", "고른 문서") }, document("other", "다른 문서")],
            ..TreeListItemData::new("open", rsx! { "펼친 폴더" })
        },
        TreeListItemData {
            children: vec![TreeListItemData::new("inner", rsx! { "안의 문서" })], ..TreeListItemData::new("closed", rsx! { "접힌 폴더" })
        },
    ]
}

#[component]
fn Group(title: String, children: Element) -> Element {
    rsx! {
        div { class: "vstack", style: "gap:12px",
            SectionTitle { "{title}" }
            {children}
        }
    }
}

#[component]
fn Line(children: Element) -> Element {
    rsx! { div { class: "hstack", style: "flex-wrap:wrap;gap:8px", {children} } }
}

#[component]
fn MotionParts() -> Element {
    let mut deal = use_signal(|| 0);
    let mut view = use_signal(|| "a".to_owned());
    let mut done = use_signal(|| false);
    let mut amount = use_signal(|| 0.3);
    let mut rows = use_signal(|| vec!["첫 줄".to_owned(), "둘째 줄".to_owned()]);
    let fresh = use_fresh(&rows.read(), "gallery");
    let pop = use_pop(done());
    let add_row = move |_| {
        let label = format!("새 줄 {}", rows.peek().len() + 1);
        rows.write().insert(0, label);
    };
    let done_color = if done() { "var(--color-success)" } else { "var(--color-ink-tertiary)" };
    let lines: Vec<(String, bool)> = rows.read().iter().map(|label| (label.clone(), fresh.contains(label))).collect();

    rsx! {
        Line {
            Button { size: Size::Sm, "data-gallery": "rise", on_click: move |_| deal += 1, "차례로 다시 올리기" }
            Button { size: Size::Sm, "data-gallery": "fresh", on_click: add_row, "새 줄 넣기" }
            Button { size: Size::Sm, "data-gallery": "done", on_click: move |_| done.toggle(), if done() { "되돌리기" } else { "끝내기" } }
            Button {
                size: Size::Sm,
                "data-gallery": "amount",
                on_click: move |_| {
                    let value = amount();
                    amount.set(if value >= 1.0 { 0.1 } else { f64::min(1.0, value + 0.3) });
                },
                "진행 올리기"
            }
        }
        for deal in [deal()] {
            div { key: "{deal}", "data-gallery": "rise-cards", style: "display:grid;grid-template-columns:repeat(3, minmax(0, 1fr));gap:8px",
                for (index, label) in ["올림과 화살표 밀림", "차례로 올라옵니다", "40ms 간격"].into_iter().enumerate() {
                    Rise { key: "{label}", index: index as i64,
                        button { r#type: "button", class: "card ui-lift", style: "display:flex;align-items:center;gap:8px;width:100%;text-align:start",
                            span { class: "truncate", style: "flex:1", "{label}" }
                            ArrowRight { size: 14, "aria-hidden": "true", class: "ui-nudge" }
                        }
                    }
                }
            }
        }
        RiseScope { on: "{deal}",
            div { "data-gallery": "rise-rows", class: "outlined-box", style: "padding:4px 0",
                for (label, fresh) in lines {
                    ListRow { key: "{deal}:{label}", fresh,
                        span { class: "truncate", "{label}" }
                    }
                }
            }
        }
        Line {
            SegmentedControl { label: "바뀌는 내용", size: ControlSize::Sm, value: view(), on_change: move |value: String| view.set(value),
                SegmentedControlItem { value: "a", label: "가" }
                SegmentedControlItem { value: "b", label: "나" }
                SegmentedControlItem { value: "c", label: "다" }
            }
            Swap { on: view(), "data-gallery": "swap", class: "muted", "고른 갈래 「" "{view}" "」 의 내용이 짧게 바뀌어 들어옵니다." }
        }
        Line {
            ProgressRing { value: amount(), size: 40.0, label: "진행 고리", "{jskit::num::round(amount() * 100.0)}" }
            ProgressRing { value: amount(), size: 18.0, stroke: 2.5, label: "작은 진행 고리" }
            div { style: "width:200px",
                ProgressBar { value: amount(), role: Role::Accent }
            }
            StatusDot { role: if done() { Role::Green } else { Role::Accent }, label: if done() { "끝남" } else { "하는 중" } }
            span { class: "hstack", "data-gallery": "check-pop", style: "gap:4px;color:{done_color}",
                CircleCheck { size: 16, "aria-hidden": "true", class: pop.unwrap_or_default() }
                if done() { "끝났습니다" } else { "아직입니다" }
            }
        }
    }
}

#[component]
pub fn KitGallery() -> Element {
    let mut tab = use_signal(|| "one");
    let mut view = use_signal(|| "split");
    let mut text = use_signal(String::new);
    let mut search = use_signal(|| "찾는 말".to_owned());
    let mut choice = use_signal(|| "a");
    let mut combo = use_signal(String::new);
    let mut time = use_signal(|| "23:30".to_owned());
    let mut on = use_signal(|| true);
    let mut off = use_signal(|| false);
    let mut level = use_signal(|| 0.4);
    let mut step = use_signal(|| 14.0);
    let mut row = use_signal(|| 1);
    let mut pressed = use_signal(|| true);
    let mut confirm = use_signal(|| false);
    let mut dialog = use_signal(|| false);
    let mut bare = use_signal(|| false);
    let mut menu_checked = use_signal(|| true);
    let mut context = use_signal(|| None::<ContextMenuAt>);
    let mut folded = use_signal(|| true);
    let mut detail = use_signal(|| true);
    let mut segment = use_signal(|| "day".to_owned());
    let mut deal = use_signal(|| 0);
    let mut picked = use_signal(|| false);
    let mut drawer = use_signal(|| false);
    let context_button = use_element();
    let dialog_context_button = use_element();

    let set_text = move |value: String| text.set(value);
    let set_search = move |value: String| search.set(value);
    let set_choice = move |value: &'static str| choice.set(value);
    let set_combo = move |value: String| combo.set(value);
    let set_time = move |value: String| time.set(value);
    let set_segment = move |value: String| segment.set(value);
    let menu = vec![
        MenuItem::new("체크 항목", move || menu_checked.toggle()).checked(menu_checked()),
        MenuItem::new("이름 바꾸기", || {}),
        MenuItem::new(rsx! { FileText { size: 14 } "아이콘과 글" }, || {}),
        MenuItem::new("꺼진 항목", || {}).disabled(true),
        MenuItem::new("묶음의 첫 항목", || {}).section("묶음 이름"),
        MenuItem::new("선 아래 항목", || {}).divider(true),
        MenuItem::new("삭제", || {}).danger(true),
    ];
    let short_menu = menu[1..4].to_vec();

    rsx! {
        ListDetail { open: detail(), on_back: move |_| detail.set(false), back_label: "부품",
            ListColumn { label: "부품 목록",
                PageHeader { title: rsx! { "부품" }, subtitle: rsx! { "목록 쪽 — 행을 누르면 상세 쪽으로 넘어갑니다" }, divider: false,
                    IconButton { label: "새로 고침", RefreshCw { size: 16 } }
                    IconButton { label: "추가", Plus { size: 16 } }
                }
                div { class: "page-gutter", style: "padding-bottom:8px",
                    SearchField { value: search(), on_change: set_search, placeholder: "찾기", pending: true }
                }
                div { class: "scroll page-gutter",
                    ListGroupHeader { "오늘" }
                    for index in 0..3 {
                        ListRow {
                            key: "{index}",
                            selected: row() == index,
                            on_select: move |_| {
                                row.set(index);
                                detail.set(true);
                            },
                            div { class: "hstack",
                                StatusDot { role: [Some(Role::Brand), Some(Role::Accent), None][index as usize], pulse: index == 1 }
                                span { class: "truncate", style: "flex:1", "목록 행 " "{index + 1}" }
                                span { class: "caption", "3분 전" }
                            }
                            div { class: "caption truncate",
                                MarkedText {
                                    parts: vec![
                                        MarkedPart { text: "행의 둘째 줄은 ".to_owned(), mark: false },
                                        MarkedPart { text: "미리보기".to_owned(), mark: true },
                                        MarkedPart { text: "입니다".to_owned(), mark: false },
                                    ],
                                }
                            }
                        }
                    }
                    ListGroupHeader { "어제" }
                    ListRow {
                        span { class: "truncate", "고르지 않은 행" }
                    }
                    ListGroupHeader { "트리 — TreeList" }
                    TreeList { density: ItemDensity::Compact, "aria-label": "트리", items: tree() }
                }
            }
            DetailColumn {
                ReadingHeader {
                    title: rsx! { "리딩 뷰 머리" },
                    meta: rsx! {
                        span { "9월 14일 15:02 · 메타 줄" }
                    },
                    actions: rsx! {
                        Button { size: Size::Sm, "동작" }
                    },
                }
                div { class: "scroll",
                    div { class: "readable stack", style: "padding:8px 32px 96px",
                        Group { title: "버튼",
                            Line {
                                Button { "기본" }
                                Button { variant: ButtonVariant::Primary, "주 동작" }
                                Button { variant: ButtonVariant::Brand, "판단" }
                                Button { variant: ButtonVariant::Danger, "삭제" }
                                Button { variant: ButtonVariant::Ghost, "보조" }
                                Button { variant: ButtonVariant::Link, "글 속 동작" }
                            }
                            Line {
                                Button { size: Size::Sm, "작게" }
                                Button { size: Size::Sm, variant: ButtonVariant::Primary, "작게" }
                                Button { size: Size::Xs, "더 작게" }
                                Button { size: Size::Sm, variant: ButtonVariant::Ghost, "작은 보조" }
                                Button { size: Size::Sm, variant: ButtonVariant::Danger,
                                    Trash2 { size: 14 }
                                    "지우기"
                                }
                            }
                            Line {
                                Button { disabled: true, "꺼짐" }
                                Button { variant: ButtonVariant::Primary, disabled: true, "꺼짐" }
                                Button { pending: true, "처리 중" }
                                Button { variant: ButtonVariant::Primary, pending: true, "처리 중" }
                                Button {
                                    Bell { size: 14 }
                                    "아이콘과"
                                }
                                Button { variant: ButtonVariant::Primary,
                                    "보내기"
                                    Shortcut { keys: vec!["⌘".to_owned(), "⏎".to_owned()] }
                                }
                                Button { title: "툴팁이 붙은 버튼입니다", "제목이 있는" }
                                Button { aria_pressed: pressed(), on_click: move |_| pressed.toggle(), "켜 둔 버튼" }
                            }
                            Line {
                                IconButton { label: "설정 (xs)", size: Size::Xs, Settings { size: 14 } }
                                IconButton { label: "설정", Settings { size: 16 } }
                                IconButton { label: "설정 (md)", size: Size::Md, Settings { size: 16 } }
                                IconButton { label: "눌린 상태", aria_pressed: pressed(), on_click: move |_| pressed.toggle(), Settings { size: 16 } }
                                IconButton { label: "꺼짐", disabled: true, Settings { size: 16 } }
                                IconButton { label: "처리 중", pending: true, Settings { size: 16 } }
                                CopyButton { text: "복사할 글" }
                                Shortcut { keys: vec!["⇧".to_owned(), "⌘".to_owned(), "P".to_owned()] }
                                Tooltip { label: rsx! { "툴팁입니다" },
                                    span { class: "muted", "data-gallery": "tooltip", "올려 보십시오" }
                                }
                                span { class: "muted", title: "title 속성도 같은 툴팁으로 뜹니다", "data-gallery": "title", "title 속성" }
                            }
                        }

                        Group { title: "떠 있는 것",
                            Line {
                                Menu {
                                    trigger: |menu: MenuTrigger| rsx! {
                                        Button { "data-gallery": "menu", aria_pressed: menu.is_open, on_click: move |_| menu.open.call(()), "메뉴" }
                                    },
                                    items: menu.clone(),
                                }
                                Menu {
                                    align: MenuAlign::Right,
                                    trigger: |menu: MenuTrigger| rsx! {
                                        IconButton { label: "오른쪽 맞춤 메뉴", on_click: move |_| menu.open.call(()), Plus { size: 16 } }
                                    },
                                    items: short_menu,
                                }
                                Button {
                                    "data-gallery": "context",
                                    reference: context_button,
                                    on_click: move |_| context.set(context_button.read().map(|button| ContextMenuAt::Button(button.rect()))),
                                    "단추에 붙인 메뉴"
                                }
                                div {
                                    class: "outlined-box muted",
                                    "data-gallery": "context-area",
                                    style: "padding:6px 12px",
                                    oncontextmenu: move |event| {
                                        event.prevent_default();
                                        context.set(Some(ContextMenuAt::pointer(&event)));
                                    },
                                    "여기를 우클릭"
                                }
                                Button { "data-gallery": "dialog", on_click: move |_| dialog.set(true), "창 열기" }
                                Button { "data-gallery": "bare", on_click: move |_| bare.set(true), "제목 없는 창" }
                                Button { "data-gallery": "confirm", on_click: move |_| confirm.set(true), "확인 창" }
                            }
                        }

                        Group { title: "칩 · 배지 · 표시",
                            Line {
                                Chip { "중립" }
                                Chip { role: Role::Accent, "진행" }
                                Chip { role: Role::Brand, "판단 대기" }
                                Chip { role: Role::Blue, "알림" }
                                Chip { role: Role::Green, "완료" }
                                Chip { role: Role::Yellow, "주의" }
                                Chip { role: Role::Red, "실패" }
                                Chip { role: Role::Purple, "병합" }
                                Chip { role: Role::Green,
                                    Bell { size: 12 }
                                    "아이콘과"
                                }
                                Badge { count: 3 }
                                Badge { count: 128 }
                            }
                            Line {
                                StatusDot { label: "중립" }
                                StatusDot { role: Role::Accent, pulse: true, label: "진행 중" }
                                StatusDot { role: Role::Brand, label: "판단 대기" }
                                StatusDot { role: Role::Green, label: "완료" }
                                StatusDot { role: Role::Yellow, label: "주의" }
                                StatusDot { role: Role::Red, label: "실패" }
                                Spinner { size: 12 }
                                Spinner {}
                                Spinner { size: 18 }
                                Spinner { size: 28 }
                            }
                            Line {
                                div { style: "width:160px",
                                    ProgressBar { value: 0.42, label: "기본" }
                                }
                                div { style: "width:160px",
                                    ProgressBar { value: 0.8, role: Role::Accent, label: "강조" }
                                }
                                div { style: "width:160px",
                                    ProgressBar { value: 0.6, role: Role::Green, label: "완료" }
                                }
                                div { style: "width:160px",
                                    ProgressBar { value: 0.95, role: Role::Red, height: 4.0, label: "가는 막대" }
                                }
                            }
                        }

                        Group { title: "탭",
                            Line {
                                Tabs {
                                    id: "gallery",
                                    panel: "gallery-tab-panel",
                                    value: tab(),
                                    on_change: move |value| tab.set(value),
                                    options: vec![
                                        TabOption::new("one", "하나"),
                                        TabOption::new("two", rsx! { "둘" Chip { "3" } }).text("둘3"),
                                        TabOption::new("three", "셋"),
                                    ],
                                }
                            }
                            div { id: "gallery-tab-panel", role: "tabpanel", class: "muted", "탭 「" "{tab}" "」 의 내용 — 고른 탭이 가리키는 판이 짧게 바뀌어 들어옵니다." }
                            Line {
                                Tabs {
                                    id: "gallery-view",
                                    variant: TabsVariant::Segmented,
                                    value: view(),
                                    on_change: move |value| view.set(value),
                                    options: vec![TabOption::new("split", "나란히"), TabOption::new("unified", "한 열")],
                                }
                            }
                        }

                        Group { title: "움직임",
                            Line {
                                Popover {
                                    content: rsx! {
                                        div { class: "vstack", style: "width:220px",
                                            Text { r#type: TextType::Label, "팝오버" }
                                            Text { color: TextColor::Secondary, "닻 쪽 모서리에서 들고, 닫히면 짧게 물러납니다." }
                                        }
                                    },
                                    Button { "data-gallery": "popover", "팝오버" }
                                }
                                HoverCard {
                                    content: rsx! {
                                        Text { color: TextColor::Secondary, "가리키면 뜨는 카드입니다." }
                                    },
                                    span { class: "muted", "data-gallery": "hover-card", tabindex: 0, "가리키면 뜨는 카드" }
                                }
                                Button { "data-gallery": "drawer", on_click: move |_| drawer.set(true), "옆 서랍" }
                                button { r#type: "button", class: "ui-pill", "data-gallery": "pill", "누르는 pill" }
                                span { class: "ui-breathe muted", "data-gallery": "breathe", "생각하는 중…" }
                            }
                            Line {
                                SegmentedControl { label: "기간", value: segment(), on_change: set_segment,
                                    SegmentedControlItem { value: "day", label: "일" }
                                    SegmentedControlItem { value: "week", label: "주" }
                                    SegmentedControlItem { value: "month", label: "이번 달" }
                                    SegmentedControlItem { value: "off", label: "꺼진 갈래", is_disabled: true }
                                }
                                div { style: "width:240px",
                                    SegmentedControl { label: "채운 기간", layout: ControlLayout::Fill, size: ControlSize::Sm, value: segment(), on_change: set_segment,
                                        SegmentedControlItem { value: "day", label: "일" }
                                        SegmentedControlItem { value: "week", label: "주" }
                                        SegmentedControlItem { value: "month", label: "달" }
                                    }
                                }
                            }
                            div { class: "outlined-box", style: "padding:0 12px",
                                CollapsibleGroup { r#type: CollapsibleGroupType::Single, has_dividers: true,
                                    ui::Collapsible { value: "one", trigger: rsx! { "하나만 펼치는 묶음" },
                                        span { class: "muted", "높이가 접히고 펼쳐집니다. 꺾쇠가 같은 박자로 돕니다." }
                                    }
                                    ui::Collapsible { value: "two", trigger: rsx! { "둘째 묶음" },
                                        Button { size: Size::Sm, "접힌 동안에는 탭이 닿지 않는 버튼" }
                                    }
                                }
                            }
                            Line {
                                Button { size: Size::Sm, "data-gallery": "deal", on_click: move |_| deal += 1, "카드 다시 들이기" }
                            }
                            for deal in [deal()] {
                                div { key: "{deal}", "data-gallery": "cards", style: "display:grid;grid-template-columns:repeat(3, minmax(0, 1fr));gap:8px",
                                    for (index, label) in ["누르는 카드", "올리면 한 단계 뜹니다", "누르면 살짝 들어갑니다", "넷째", "다섯째"].into_iter().enumerate() {
                                        Appear { key: "{label}", index: index as i64,
                                            ClickableCard { label, padding: 3, on_click: |_| {}, Text { "{label}" } }
                                        }
                                    }
                                    Appear { index: 5,
                                        SelectableCard { label: "고르는 카드", padding: 3, is_selected: picked(), on_change: move |value| picked.set(value), Text { "고르는 카드" } }
                                    }
                                }
                            }
                            MotionParts {}
                        }

                        Group { title: "입력",
                            div { class: "stack", style: "max-width:420px",
                                Field { label: "이름", hint: rsx! { "힌트 한 줄" },
                                    TextField { value: text(), on_change: set_text, placeholder: "입력하십시오" }
                                }
                                TextField { value: "꺼진 입력란", on_change: |_| {}, disabled: true }
                                div { class: "hstack",
                                    TextField { value: text(), on_change: set_text, placeholder: "작은 입력란", size: Size::Sm }
                                    Button { size: Size::Sm, "찾기" }
                                }
                                SearchField { value: search(), on_change: set_search, placeholder: "찾는 동안 도는 표시", pending: true }
                                TextArea { value: text(), on_change: set_text, placeholder: "여러 줄" }
                                Select { value: choice(), on_change: set_choice, options: choices() }
                                Select { value: "a", on_change: |_| {}, options: vec![SelectOption::new("a", "잠긴 선택")], disabled: true }
                                ComboField { value: combo(), on_change: set_combo, placeholder: "고르거나 적으십시오", options: combo_options() }
                                ComboField { value: "후보가 없으면 그냥 입력란", on_change: |_| {}, options: Vec::new() }
                                Line {
                                    div { style: "width:160px",
                                        TimePicker { label: "시각", value: time(), on_change: set_time }
                                    }
                                    div { style: "width:160px",
                                        TimePicker { label: "잠긴 시각", value: "07:05", on_change: |_| {}, disabled: true }
                                    }
                                    span { class: "caption", "{time}" }
                                }
                                Line {
                                    Toggle { checked: on(), on_change: move |value| on.set(value), label: "켜짐" }
                                    Toggle { checked: off(), on_change: move |value| off.set(value), label: "꺼짐" }
                                    Toggle { checked: true, disabled: true, on_change: |_| {}, label: "잠김" }
                                    Toggle { checked: on(), on_change: move |value| on.set(value) }
                                }
                                Slider { label: "값", min: 0, max: 1, value: level(), on_change: move |value| level.set(value) }
                                Slider { label: "눈금이 있는 값", min: 12, max: 18, step: 1.0, value: step(), on_change: move |value| step.set(value) }
                                Slider { label: "잠긴 값", min: 0, max: 10, step: 1.0, value: 3, on_change: |_| {}, disabled: true }
                            }
                        }

                        Group { title: "카드 · 폼",
                            Card { title: "일반 카드", trailing: rsx! { Chip { role: Role::Green, "정상" } },
                                div { class: "stack",
                                    FormRow { label: "폼 행", hint: "설명은 컨트롤 위에 섭니다", help: "도움말입니다",
                                        TextField { value: text(), on_change: set_text, placeholder: "값" }
                                        Button { "찾기" }
                                    }
                                    FormRow { label: "고르는 행",
                                        Select { value: choice(), on_change: set_choice, options: choices() }
                                    }
                                    ToggleRow { label: "토글 행", hint: "켜고 끄는 것", help: "도움말입니다", checked: on(), on_change: move |value| on.set(value) }
                                    ToggleRow { label: "설명 없는 토글 행", checked: off(), on_change: move |value| off.set(value) }
                                    div { class: "form-note", "폼 아래에 붙는 안내 글입니다." }
                                }
                            }
                            Card { title: "테두리 카드", style: CardStyle::Outline,
                                Collapsible { title: rsx! { "접는 묶음" }, trailing: rsx! { span { class: "caption", "3" } }, default_open: true,
                                    div { class: "muted", style: "padding:4px 0 0 24px", "펼친 본문입니다" }
                                }
                                Collapsible { title: rsx! { "닫힌 묶음" }, div {} }
                                Collapsible { title: rsx! { "바깥이 쥔 묶음" }, open: !folded(), on_toggle: move |open: bool| folded.set(!open),
                                    div { class: "muted", style: "padding:4px 0 0 24px", "바깥의 값으로 열고 닫습니다" }
                                }
                            }
                            Card { "제목 없는 카드입니다." }
                            CollapsibleCard { title: "본문 밖 목록", count: 2, initially_expanded: true,
                                Text { r#as: "div", r#type: TextType::Body,
                                    "백링크 하나 "
                                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, "wiki/concepts/one.html" }
                                }
                                Text { r#as: "div", r#type: TextType::Body,
                                    "백링크 둘 "
                                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, "wiki/concepts/two.html" }
                                }
                            }
                        }

                        Group { title: "알림 줄",
                            InlineError { message: "실패한 자리에 남는 오류입니다", on_retry: |_| {}, on_dismiss: |_| {} }
                            InlineError { message: "동작이 없는 오류입니다" }
                            ProblemRow { label: "전사", "갖춰지지 않은 것을 그 자리에서 말합니다" }
                            ProblemRow { "이름 없는 상태 줄입니다" }
                            NoticeBar { "알려만 주는 줄입니다" }
                        }

                        Group { title: "대화 · 본문",
                            div { class: "hstack", style: "justify-content:flex-end",
                                Bubble { "내가 쓴 말은 오른쪽 말풍선입니다" }
                            }
                            Markdown { source: SAMPLE }
                        }

                        Group { title: "빈 상태",
                            div { style: "height:200px",
                                Empty { title: "아직 없습니다", hint: "무엇을 하면 생기는지 적습니다", Button { "만들기" } }
                            }
                            div { style: "height:120px",
                                Empty { title: "동작이 없는 빈 자리입니다" }
                            }
                        }
                    }
                }
                Banner { role: Role::Yellow, "화면 아래에 뜨는 알림 띠입니다" }
            }
        }

        ContextMenu { at: context(), items: menu.clone(), on_close: move |_| context.set(None) }
        Drawer { is_open: drawer(), on_open_change: move |open| drawer.set(open), label: "옆 서랍", width: 320,
            div { class: "vstack",
                Text { r#type: TextType::Label, "옆 서랍" }
                Text { color: TextColor::Secondary, "옆에서 들고, 닫히면 짧게 물러납니다." }
                div {
                    Button { on_click: move |_| drawer.set(false), "닫기" }
                }
            }
        }
        Dialog {
            open: dialog(),
            on_close: move |_| dialog.set(false),
            title: "편집 창",
            actions: rsx! {
                Button { on_click: move |_| dialog.set(false), "취소" }
                Button { variant: ButtonVariant::Primary, on_click: move |_| dialog.set(false), "저장" }
            },
            Field { label: "이름", hint: rsx! { "창 안의 후보 판·선택 판·시각 판은 창 위에 뜹니다" },
                ComboField { value: combo(), on_change: set_combo, placeholder: "고르거나 적으십시오", options: combo_options() }
            }
            Select { value: choice(), on_change: set_choice, options: choices() }
            div { class: "hstack",
                div { style: "width:160px",
                    TimePicker { label: "시각", value: time(), on_change: set_time }
                }
                Menu {
                    trigger: |menu: MenuTrigger| rsx! {
                        Button { "data-gallery": "dialog-menu", on_click: move |_| menu.open.call(()), "창 안의 메뉴" }
                    },
                    items: menu,
                }
                Button {
                    "data-gallery": "dialog-context",
                    reference: dialog_context_button,
                    on_click: move |_| context.set(dialog_context_button.read().map(|button| ContextMenuAt::Button(button.rect()))),
                    "단추에 붙인 메뉴"
                }
            }
            TextArea { value: text(), on_change: set_text, placeholder: "여러 줄", rows: 2 }
        }
        Dialog { open: bare(), on_close: move |_| bare.set(false), width: 360, label: "제목 없는 창",
            div { "제목도 단추도 없는 창은 내용을 그대로 싣습니다." }
            div { class: "hstack", style: "justify-content:flex-end",
                Button { variant: ButtonVariant::Primary, on_click: move |_| bare.set(false), "닫기" }
            }
        }
        ConfirmDialog {
            open: confirm(),
            title: "지우시겠습니까?",
            message: rsx! { "되돌릴 수 없습니다." },
            confirm_label: "삭제",
            danger: true,
            on_confirm: |_| {},
            on_close: move |_| confirm.set(false),
        }
    }
}
