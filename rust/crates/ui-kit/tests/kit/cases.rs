use dioxus::prelude::*;
use ui_kit::gallery::KitGallery;
use ui_kit::icons::{Bell, FileText};
use ui_kit::*;

type Case = (&'static str, fn() -> Element);

const SIZES: [Size; 3] = [Size::Md, Size::Sm, Size::Xs];

fn roles() -> Vec<Option<Role>> {
    [None, Some(Role::Red), Some(Role::Yellow), Some(Role::Blue), Some(Role::Green), Some(Role::Purple), Some(Role::Accent), Some(Role::Brand)].to_vec()
}

fn options() -> Vec<SelectOption<&'static str>> {
    vec![SelectOption::new("a", "Apple"), SelectOption::new("b", "Banana")]
}

fn tabs() -> Vec<TabOption<&'static str>> {
    vec![TabOption::new("a", "Apple"), TabOption::new("b", "Banana")]
}

fn part(text: &str, mark: bool) -> MarkedPart {
    MarkedPart { text: text.to_owned(), mark }
}

fn keys(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

pub fn all() -> Vec<Case> {
    vec![
        ("gallery", || rsx! { KitGallery {} }),
        ("buttons", || {
            rsx! {
                for variant in ButtonVariant::ALL.iter().copied() {
                    for size in SIZES {
                        Button { variant, size, "x" }
                    }
                }
            }
        }),
        ("button states", || {
            rsx! {
                Button { pending: true, size: Size::Xs, "x" }
                Button { r#type: ui::ButtonType::Submit, class: "k", title: "T", id: "i", aria_label: "L", "x" }
                Button { aria_pressed: false, Bell { size: 14 } "x" }
                Button { disabled: true, title: "T", "x" }
                Button { style: "color:red", "data-x": "1", b { "x" } }
            }
        }),
        ("icon buttons", || {
            rsx! {
                for size in SIZES {
                    IconButton { label: "L", size, Bell { size: 16 } }
                    IconButton { label: "L", size, pending: true, class: "k", Bell { size: 16 } }
                    IconButton { label: "L", size, disabled: true, aria_pressed: true, Bell { size: 16 } }
                }
            }
        }),
        ("chips", || {
            rsx! {
                for role in roles() {
                    Chip { role, "x" }
                }
            }
        }),
        ("badges", || {
            rsx! {
                for count in [0, 1, 99, 100, 1000] {
                    Badge { count }
                }
            }
        }),
        ("dots", || {
            rsx! {
                for role in roles() {
                    StatusDot { role }
                    StatusDot { role, pulse: true, label: "L" }
                }
            }
        }),
        ("progress", || {
            rsx! {
                for value in [0.0, 0.333, 1.0, 1.5, -1.0] {
                    ProgressBar { value }
                    ProgressBar { value, role: Role::Green, height: 4.0, label: "L" }
                }
            }
        }),
        ("spinners", || {
            rsx! {
                for size in [10, 12, 14, 16, 18, 20, 24, 28] {
                    Spinner { size }
                }
            }
        }),
        ("text fields", || {
            rsx! {
                TextField { value: "", on_change: |_| {} }
                TextField { value: "v", on_change: |_| {}, size: Size::Sm, pending: true, class: "k" }
                TextField { value: "v", on_change: |_| {}, size: Size::Sm, read_only: true, spell_check: true }
                TextField {
                    value: "v", on_change: |_| {}, r#type: "password", id: "i", aria_label: "L", input_mode: "numeric", max_length: 4, auto_complete: "off", placeholder: "P",
                }
            }
        }),
        ("search fields", || {
            rsx! {
                SearchField { value: "", on_change: |_| {}, placeholder: "P" }
                SearchField { value: "v", on_change: |_| {}, size: Size::Sm }
                SearchField { value: "v", on_change: |_| {}, pending: true, class: "k", aria_label: "L" }
                SearchField { value: "v", on_change: |_| {}, disabled: true }
            }
        }),
        ("text areas", || {
            rsx! {
                TextArea { value: "", on_change: |_| {} }
                TextArea { value: "a\nb", on_change: |_| {}, rows: 6, class: "k", placeholder: "P", max_length: 9 }
                TextArea { value: "v", on_change: |_| {}, disabled: true, id: "i", aria_label: "L" }
                TextArea { value: "v", on_change: |_| {}, read_only: true, spell_check: true }
            }
        }),
        ("selects", || {
            rsx! {
                Select { value: "a", options: options(), on_change: |_| {} }
                Select { value: "b", options: options(), on_change: |_| {}, size: Size::Sm, label: "L" }
                Select { value: "a", options: options(), on_change: |_| {}, disabled: true }
                Select { value: "z", options: options(), on_change: |_| {} }
                Select { value: "a", options: Vec::new(), on_change: |_| {} }
            }
        }),
        ("combo fields", || {
            let detailed = vec![ComboOption::new("a"), ComboOption { detail: Some("D".to_owned()), recommended: true, ..ComboOption::new("b") }];
            let grouped = vec![ComboOption { group: Some("G".to_owned()), ..ComboOption::new("a") }];
            rsx! {
                ComboField { value: "", options: Vec::new(), on_change: |_| {} }
                ComboField { value: "a", options: detailed, on_change: |_| {} }
                ComboField { value: "a", options: grouped, on_change: |_| {}, size: Size::Sm, placeholder: "P", disabled: true, class: "k", id: "i", aria_label: "L" }
            }
        }),
        ("toggles", || {
            rsx! {
                for checked in [true, false] {
                    Toggle { checked, on_change: |_| {} }
                    Toggle { checked, on_change: |_| {}, label: "L" }
                    Toggle { checked, on_change: |_| {}, label: rsx! { b { "L" } }, disabled: true }
                    Toggle { checked, on_change: |_| {}, disabled: true }
                }
            }
        }),
        ("sliders", || {
            rsx! {
                Slider { value: 0.4, min: 0, max: 1, label: "L", on_change: |_| {} }
                Slider { value: 3, min: 0, max: 10, step: 1.0, label: "L", on_change: |_| {}, disabled: true }
                Slider { value: 14, min: 12, max: 18, step: 0.5, label: "L", on_change: |_| {} }
            }
        }),
        ("time pickers", || {
            rsx! {
                TimePicker { value: "23:30", on_change: |_| {} }
                TimePicker { value: "07:05", on_change: |_| {}, minute_step: 1, label: "L" }
                TimePicker { value: "", on_change: |_| {}, disabled: true }
                TimePicker { value: "bad", on_change: |_| {} }
            }
        }),
        ("fields", || {
            rsx! {
                Field { label: "L", input {} }
                Field { label: "L", hint: rsx! { "H" }, TextField { value: "", on_change: |_| {} } }
                Field { label: "L", hint: rsx! { b { "H" } }, "x" }
            }
        }),
        ("page headers", || {
            rsx! {
                PageHeader { title: rsx! { "T" } }
                PageHeader { title: rsx! { "T" }, subtitle: rsx! { "S" }, divider: false, Button { "x" } }
                PageHeader { title: rsx! { b { "T" } }, leading: rsx! { i { "L" } }, compact: true, tabs: rsx! { u { "tabs" } } }
            }
        }),
        ("cards", || {
            rsx! {
                Card { "x" }
                Card { title: "T", "x" }
                Card { trailing: rsx! { b { "t" } }, "x" }
                Card { title: "T", trailing: rsx! { "t" }, style: CardStyle::Outline, "x" }
            }
        }),
        ("empties", || {
            rsx! {
                Empty { title: "T" }
                Empty { title: "T", hint: "H" }
                Empty { title: "T", hint: "H", Button { "x" } }
            }
        }),
        ("rows", || {
            rsx! {
                ListGroupHeader { "G" }
                ListRow { "x" }
                ListRow { on_select: |_| {}, "x" }
                ListRow { on_select: |_| {}, selected: true, class: "k", b { "x" } }
                ListRow { fresh: true, "x" }
                ListRow { selected: true, fresh: true, on_select: |_| {}, "x" }
            }
        }),
        ("marks", || {
            rsx! {
                MarkedText { parts: Vec::new() }
                MarkedText { parts: vec![part("a", false), part("b", true), part("c", false)] }
            }
        }),
        ("shortcuts", || {
            rsx! {
                Shortcut { keys: keys(&["⌘"]) }
                Shortcut { keys: keys(&["⇧", "⌘", "P"]) }
            }
        }),
        ("sections", || {
            rsx! {
                SectionTitle { "x" }
                SectionTitle { trailing: rsx! { b { "t" } }, "x" }
            }
        }),
        ("collapsibles", || {
            rsx! {
                Collapsible { title: rsx! { "T" }, "x" }
                Collapsible { title: rsx! { "T" }, default_open: true, trailing: rsx! { "t" }, "x" }
                Collapsible { title: rsx! { b { "T" } }, open: true, on_toggle: |_| {}, "x" }
                Collapsible { title: rsx! { "T" }, open: false, on_toggle: |_| {}, trailing: rsx! { i { "t" } }, "x" }
            }
        }),
        ("notices", || {
            rsx! {
                for role in roles() {
                    Banner { role, "x" }
                }
                InlineError { message: "M" }
                InlineError { message: "M", on_retry: |_| {} }
                InlineError { message: "M", on_dismiss: |_| {} }
                Bubble { "x" }
                Bubble { class: "k", "x" }
            }
        }),
        ("tabs", || {
            let marked = || vec![TabOption::new("a", rsx! { b { "A" } }), TabOption::new("b", "B")];
            rsx! {
                for variant in [TabsVariant::Underline, TabsVariant::Segmented] {
                    Tabs { id: "t", options: tabs(), value: "a", on_change: |_| {}, variant }
                    Tabs { id: "t", options: marked(), value: "b", on_change: |_| {}, variant, panel: "p" }
                }
            }
        }),
        ("tooltips", || {
            rsx! {
                Tooltip { label: rsx! { "T" }, span { "x" } }
                Tooltip { span { "x" } }
                Tooltip { label: rsx! { "T" }, side: TooltipSide::Bottom, IconButton { label: "L", Bell { size: 16 } } }
            }
        }),
        ("menus", || {
            let items = vec![MenuItem::new("A", || {}), MenuItem::new(rsx! { FileText { size: 14 } }, || {}).danger(true)];
            rsx! {
                Menu { trigger: |menu: MenuTrigger| rsx! { Button { on_click: move |_| menu.open.call(()), aria_pressed: menu.is_open, "x" } }, items }
                ContextMenu { at: None, items: Vec::new(), on_close: |_| {} }
            }
        }),
        ("dialogs closed", || {
            rsx! {
                Dialog { open: false, on_close: |_| {}, title: "T", "x" }
                ConfirmDialog { open: false, title: "T", confirm_label: "C", on_confirm: |_| {}, on_close: |_| {} }
            }
        }),
        ("dialog", || rsx! { Dialog { open: true, on_close: |_| {}, title: "T", actions: rsx! { Button { "ok" } }, "x" } }),
        ("dialog bare", || rsx! { Dialog { open: true, on_close: |_| {}, label: "L", width: 360, class: "k", "x" } }),
        (
            "dialog wide",
            || rsx! { Dialog { open: true, on_close: |_| {}, title: "T", width: DialogWidth::Content, closable: false, placement: DialogPlacement::Top, "x" } },
        ),
        ("dialog confirm", || {
            rsx! {
                ConfirmDialog { open: true, title: "T", message: rsx! { "M" }, confirm_label: "C", danger: true, on_confirm: |_| {}, on_close: |_| {} }
            }
        }),
        ("dialog confirm plain", || rsx! { ConfirmDialog { open: true, title: "T", confirm_label: "C", on_confirm: |_| {}, on_close: |_| {} } }),
        ("form rows", || {
            rsx! {
                FormRow { label: "L", "x" }
                FormRow { label: "L", hint: "H", help: "?", input {} }
                ToggleRow { label: "L", checked: true, on_change: |_| {} }
                ToggleRow { label: "L", hint: "H", help: "?", checked: false, on_change: |_| {} }
                NoticeBar { "x" }
                ProblemRow { label: "L", "x" }
                ProblemRow { "x" }
            }
        }),
        ("list detail", || {
            rsx! {
                ListDetail { open: false, on_back: |_| {}, back_label: "B", class: "k",
                    ListColumn { label: "L", class: "k", "l" }
                    DetailColumn { bar: rsx! { b { "bar" } }, swap: "s", class: "k", "d" }
                }
            }
        }),
        ("list detail beside", || {
            let more = rsx! {
                p { "x" }
                "y"
            };
            rsx! {
                section {
                    ListDetail { open: false, on_back: |_| {}, back_label: "B",
                        ListColumn { "l" }
                        DetailColumn { "d" }
                        Badge { count: 1 }
                        if false {
                            b {}
                        }
                        {more}
                    }
                }
            }
        }),
        ("list detail rest", || {
            rsx! {
                section {
                    ListDetail { open: false, on_back: |_| {}, back_label: "B", rest: rsx! { Badge { count: 1 } p { "x" } "y" },
                        ListColumn { "l" }
                        DetailColumn { "d" }
                    }
                }
            }
        }),
        ("list detail open", || {
            rsx! {
                ListDetail { open: true, on_back: |_| {}, back_label: "B",
                    ListColumn { "l" }
                    DetailColumn { "d" }
                }
            }
        }),
        ("reading", || {
            rsx! {
                ReadingHeader { title: rsx! { "T" }, meta: rsx! { "M" } }
                ReadingHeader { title: rsx! { "T" }, meta: rsx! { span { "M" } }, leading: rsx! { i { "L" } }, actions: rsx! { Button { "x" } } }
                CollapsibleCard { title: "T", count: 0, "x" }
                CollapsibleCard { title: "T", count: 3, initially_expanded: true, "x" }
            }
        }),
    ]
}
