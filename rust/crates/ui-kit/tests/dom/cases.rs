use std::rc::Rc;

use dioxus::prelude::*;
use futures::FutureExt;
use serde_json::{Map, Value, json};
use ui_kit::icons::{Check, X};
use ui_kit::ui::*;

type Case = (&'static str, fn() -> Element);

const STEPS: [f64; 11] = [0.0, 0.5, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0, 10.0];

fn step(value: f64) -> SpacingStep {
    SpacingStep::from(value)
}

fn b(text: &'static str) -> Element {
    rsx! { b { {text} } }
}

fn t(text: &'static str) -> Element {
    rsx! { {text} }
}

#[component]
fn Resized(#[props(default = ResizableDirection::Horizontal)] direction: ResizableDirection, default_is_collapsed: Option<bool>) -> Element {
    let region = use_resizable(ResizableOptions {
        default_size: 240.0,
        min_size: 100.0,
        max_size: 400.0,
        collapsible: true,
        direction,
        default_is_collapsed,
        ..ResizableOptions::default()
    });
    rsx! {
        LayoutPanel { resizable: region, has_divider: true, label: "Side", "p" }
        ResizeHandle { resizable: region, has_divider: true, label: "Resize side" }
        ResizeHandle { resizable: region, direction: ResizableDirection::Vertical, is_reversed: true }
    }
}

fn tree() -> Vec<TreeListItemData> {
    let item = |id: &str, label: Element| TreeListItemData {
        id: id.to_owned(),
        label,
        start_content: None,
        end_content: None,
        children: Vec::new(),
        on_click: None,
        is_selected: false,
        is_expanded: false,
    };
    vec![
        TreeListItemData {
            is_expanded: true,
            start_content: Some(b("s")),
            end_content: Some(b("e")),
            children: vec![
                TreeListItemData { on_click: Some(EventHandler::new(|_| {})), ..item("a1", t("A1")) },
                TreeListItemData { children: vec![item("a2x", t("X"))], ..item("a2", t("A2")) },
            ],
            ..item("a", t("A"))
        },
        TreeListItemData { is_selected: true, ..item("b", b("B")) },
    ]
}

fn outline() -> Vec<OutlineItem> {
    [("a", "A", 1), ("b", "B", 2), ("c", "C", 3), ("d", "D", 6)]
        .into_iter()
        .map(|(id, label, level)| OutlineItem { id: id.to_owned(), label: label.to_owned(), level })
        .collect()
}

fn fruits() -> Vec<SelectorOption> {
    [("a", "Apple", false), ("b", "Banana", true), ("c", "Cherry", false)]
        .into_iter()
        .map(|(value, label, is_disabled)| SelectorOption { value: value.to_owned(), label: label.to_owned(), is_disabled })
        .collect()
}

fn people() -> Vec<SearchableItem> {
    [("u1", "Ann"), ("u2", "Bo")]
        .into_iter()
        .map(|(id, label)| SearchableItem { id: id.to_owned(), label: label.to_owned(), element: None, auxiliary_data: () })
        .collect()
}

fn source() -> SearchSource<()> {
    SearchSource { search: Rc::new(|_| async { Ok(Vec::new()) }.boxed_local()), bootstrap: Rc::new(|| async { Ok(Vec::new()) }.boxed_local()), cancel: None }
}

fn rows() -> Vec<Map<String, Value>> {
    let row = |value: Value| value.as_object().cloned().expect("줄");
    vec![row(json!({ "id": "r1", "name": "One", "count": 1, "ok": true })), row(json!({ "id": "r2", "name": "Two", "count": 2.5, "ok": null }))]
}

fn status(kind: FieldStatusType, message: Option<&str>) -> FieldStatus {
    FieldStatus { r#type: kind, message: message.map(str::to_owned) }
}

pub fn first() -> Vec<Case> {
    vec![
        ("stack plain", || rsx! { VStack { "x" } }),
        ("stack gaps", || rsx! { for gap in STEPS { VStack { gap: step(gap), "x" } } }),
        ("stack paddings", || rsx! { for padding in STEPS { HStack { padding: step(padding), "x" } } }),
        ("stack mixed", || {
            rsx! {
                HStack {
                    gap: 2, wrap: StackWrap::Wrap, padding_inline: 3, padding_block_start: 1, padding_block_end: 0.5, height: 40, r#as: "section",
                    h_align: MainAlign::Between, v_align: CrossAlign::Center, class: "k1", style: "color: red", id: "s", "aria-label": "L",
                    {b("x")}
                }
            }
        }),
        ("stack aligns", || {
            rsx! {
                for h_align in CrossAlign::ALL {
                    for v_align in MainAlign::ALL {
                        VStack { h_align: *h_align, v_align: *v_align, wrap: StackWrap::WrapReverse, height: "50%", "x" }
                    }
                }
            }
        }),
        ("stack items", || {
            rsx! {
                StackItem { "x" }
                StackItem { size: StackItemSize::Fill, r#as: "li", class: "k", "x" }
            }
        }),
        ("grids", || {
            let fluid = |min_width, max, repeat| GridColumns::Fluid { min_width, max, repeat };
            let columns = [
                GridColumns::from(1),
                GridColumns::from(3),
                GridColumns::min_width(200.0),
                fluid(200.0, Some(3.0), GridRepeat::Fill),
                fluid(160.5, Some(4.0), GridRepeat::Fill),
            ];
            rsx! {
                for columns in columns {
                    for gap in [None, Some(2.0), Some(0.5)] {
                        Grid { columns, gap: gap.map(step), "x" }
                    }
                }
            }
        }),
        ("grid mixed", || rsx! { Grid { column_gap: 2, row_gap: 4, align: CrossAlign::Center, class: "k", style: "color: red", "x" } }),
        ("layout full", || {
            rsx! {
                Layout {
                    header: rsx! { LayoutHeader { has_divider: true, "h" } },
                    footer: rsx! { LayoutFooter { "f" } },
                    start: rsx! { LayoutPanel { width: 200, "s" } },
                    end: rsx! { LayoutPanel { has_divider: true, width: "20%", padding: 2, is_scrollable: false, "e" } },
                    content: rsx! { LayoutContent { label: "Main", role: "main", "c" } },
                    padding: 3,
                    content_width: 720,
                }
            }
        }),
        ("layout auto", || {
            rsx! {
                Layout {
                    height: LayoutHeight::Auto,
                    default_has_dividers: true,
                    header: rsx! { LayoutHeader { padding: 0, label: "H", role: "banner", "h" } },
                    content: rsx! { LayoutContent { is_scrollable: false, padding: 6, "c" } },
                    footer: rsx! { LayoutFooter { has_divider: false, "f" } },
                    class: "k",
                    style: "color: red",
                }
            }
        }),
        ("layout children", || rsx! { Layout { "only" } }),
        ("resizable", || rsx! { Resized {} }),
        ("resizable vertical", || rsx! { Resized { direction: ResizableDirection::Vertical, default_is_collapsed: true } }),
        ("toolbars", || {
            rsx! {
                for size in ToolbarSize::ALL {
                    Toolbar { label: "T", size: *size, gap: 2, dividers: vec![ToolbarSide::Top, ToolbarSide::End], start_content: b("s"), end_content: b("e"), "c" }
                }
            }
        }),
        ("toolbar bare", || rsx! { Toolbar { label: "T", class: "k", dividers: vec![ToolbarSide::Bottom, ToolbarSide::Start] } }),
        ("sections", || {
            rsx! {
                for variant in SectionVariant::ALL {
                    Section { variant: *variant, padding: 2, padding_block_start: 0, dividers: vec![SectionSide::Top, SectionSide::Bottom], class: "k", "x" }
                }
            }
        }),
        ("section plain", || rsx! { Section { "x" } }),
        ("badges", || rsx! { for variant in BadgeVariant::ALL { Badge { variant: *variant, label: "New" } } }),
        ("badge counts", || rsx! { for count in [0, 7, 1000] { Badge { label: count, icon: rsx! { Check { size: 14 } }, class: "k" } } }),
        ("tokens", || rsx! { for color in TokenColor::ALL { Token { color: *color, label: "tok" } } }),
        ("token parts", || {
            rsx! {
                Token { label: "tok", size: TokenSize::Sm, icon: b("i"), end_content: b("e"), on_remove: |_| {} }
                Token { label: "tok", on_click: |_| {}, on_remove: |_| {}, is_disabled: true }
                Token { label: "tok", on_click: |_| {} }
            }
        }),
        ("status dots", || {
            rsx! {
                for variant in StatusDotVariant::ALL {
                    StatusDot { variant: *variant }
                    StatusDot { variant: *variant, is_pulsing: true, label: "Live" }
                }
            }
        }),
        ("banners", || {
            rsx! {
                for status in BannerStatus::ALL {
                    Banner { status: *status, title: t("T") }
                    Banner {
                        status: *status, title: t("T"), description: t("D"), container: BannerContainer::Section, end_content: b("e"),
                        is_dismissable: true, elevation: SurfaceElevation::Low,
                    }
                }
            }
        }),
        ("banner icon", || rsx! { Banner { title: t("T"), icon: b("i"), is_dismissable: true, dismiss_label: "Hide", class: "k" } }),
        ("empty states", || {
            rsx! {
                EmptyState { title: t("None") }
                EmptyState { title: t("None"), description: t("D"), icon: b("i"), actions: b("a"), heading_level: 2, is_compact: true, class: "k" }
            }
        }),
        ("cards", || rsx! { for variant in CardVariant::ALL { Card { variant: *variant, "x" } } }),
        ("card lifts", || {
            rsx! {
                for elevation in SurfaceElevation::ALL {
                    for variant in [CardVariant::Default, CardVariant::Muted, CardVariant::Transparent] {
                        Card { elevation: *elevation, variant, padding: 2, class: "k", style: "color: red", "x" }
                    }
                }
            }
        }),
        ("clickable cards", || {
            rsx! {
                ClickableCard { label: "Open", on_click: |_| {}, "x" }
                ClickableCard { label: "Open", is_disabled: true, variant: CardVariant::Muted, padding: 0, elevation: SurfaceElevation::Low, "x" }
            }
        }),
        ("selectable cards", || {
            rsx! {
                for is_selected in [false, true] {
                    for is_disabled in [false, true] {
                        SelectableCard { label: "Pick", is_selected, is_disabled, on_change: |_| {}, "x" }
                    }
                }
            }
        }),
        ("skeletons", || {
            let radii = [
                SkeletonRadius::None,
                SkeletonRadius::S0,
                SkeletonRadius::S1,
                SkeletonRadius::S2,
                SkeletonRadius::S3,
                SkeletonRadius::S4,
                SkeletonRadius::Rounded,
            ];
            rsx! { for (index , radius) in radii.into_iter().enumerate() { Skeleton { radius, index: index as i64, width: 40, height: "1em" } } }
        }),
        ("skeleton plain", || rsx! { Skeleton {} }),
        ("spinners", || rsx! { for size in SpinnerSize::ALL { Spinner { size: *size } } }),
        ("spinner named", || rsx! { Spinner { "aria-label": "Loading", class: "k" } }),
        ("progress", || {
            rsx! {
                for (at , variant) in ProgressVariant::ALL.iter().enumerate() {
                    ProgressBar { variant: *variant, value: at as f64 * 30.0, max: 90, label: "P" }
                }
            }
        }),
        ("progress hidden", || rsx! { ProgressBar { value: 33.3, label: "P", is_label_hidden: true, class: "k" } }),
        ("avatars", || rsx! { for name in ["Ann Lee", "김하나", "bo", " x y ", "élan", "Zed", "", "👍 ok"] { Avatar { name, tooltip: false } } }),
        ("avatar sizes", || rsx! { for size in [16, 20, 24, 32, 36, 40, 48] { Avatar { name: "Ann", size, tooltip: false } } }),
        ("avatar image", || rsx! { Avatar { name: "Ann", src: "/a.png", tooltip: false, class: "k" } }),
        ("avatar group", || {
            rsx! {
                AvatarGroup { size: 24, class: "k",
                    Avatar { name: "Ann", tooltip: false }
                    Avatar { name: "Bo", tooltip: false }
                    AvatarGroupOverflow { count: 3 }
                }
            }
        }),
        ("metadata", || {
            rsx! {
                MetadataList { title: t("T"),
                    MetadataListItem { label: t("A"), "1" }
                    MetadataListItem { label: t("B"), class: "k", {b("2")} }
                }
                MetadataList { columns: MetadataColumns::Multi, MetadataListItem { label: t("A"), "1" } }
                MetadataList { columns: 3, label: MetadataLabel { position: Some(MetadataLabelPosition::Start), width: Some(Length::from(120)) },
                    MetadataListItem { label: t("A"), "1" }
                }
                MetadataList { orientation: MetadataOrientation::Horizontal, label: MetadataLabel { position: Some(MetadataLabelPosition::Top), width: None },
                    MetadataListItem { label: t("A"), "1" }
                }
                MetadataList { orientation: MetadataOrientation::Horizontal, MetadataListItem { label: t("A"), "1" } }
            }
        }),
        ("breadcrumbs", || {
            rsx! {
                Breadcrumbs { label: "Path", class: "k",
                    BreadcrumbItem { on_click: |_| {}, "One" }
                    BreadcrumbItem { "Two" }
                    BreadcrumbItem { is_current: true, "Three" }
                }
            }
        }),
        ("icons", || {
            rsx! {
                Icon { icon: IconName::Check }
                Icon { icon: Check as ui_base::LucideIcon, size: IconSize::Lg, color: IconColor::Accent, label: "Ok", class: "k" }
                Icon { icon: IconName::Warning, size: IconSize::Xsm, color: IconColor::Warning }
                Icon { icon: IconName::Close, size: IconSize::Md, color: IconColor::Tertiary }
            }
        }),
        ("links", || {
            rsx! {
                Link { href: "/a", "a" }
                Link { href: "https://x.io", is_external_link: true, "a" }
                Link { href: "/a", target: "_blank", rel: "nofollow", is_standalone: true, r#type: TextLook::Supporting, title: "t", label: "l", class: "k", "a" }
                Link { href: "/a", is_disabled: true, "a" }
                Link { on_click: |_| {}, "a" }
            }
        }),
        ("steppers", || {
            rsx! {
                for density in StepperDensity::ALL {
                    Stepper { active_step: 1, density: *density, label: "S",
                        Step { step: 0, label: "A", description: "D" }
                        Step { step: 1, label: "B" }
                        Step { step: 2, label: "C", is_disabled: true }
                    }
                }
            }
        }),
        ("stepper on track", || {
            rsx! {
                Stepper {
                    active_step: 2, on_step_click: |_| {}, indicator_position: StepperIndicatorPosition::OnTrack,
                    horizontal_options: StepperHorizontalOptions { minimum_step_width: 90.0, collapsed_variant: StepperCollapsedVariant::WithLabel },
                    Step { step: 0, label: "A", indicator: StepIndicator::Number }
                    Step { step: 1, label: "B", indicator: StepIndicator::None }
                    Step { step: 2, label: "C", indicator: b("i") }
                }
            }
        }),
        ("timestamps", || {
            rsx! {
                for format in [TimestampFormat::DateTime, TimestampFormat::DateWeekday, TimestampFormat::Time] {
                    Timestamp { value: "2024-03-05T06:07:08Z", format, r#type: TextLook::Body, color: InkColor::Primary, weight: TextWeight::Medium }
                }
            }
        }),
        ("timestamp units", || {
            rsx! {
                Timestamp { value: TimestampValue::Seconds(1709618828.0), format: TimestampFormat::DateTime }
                Timestamp { value: "2024-03-05T06:07:08Z", format: TimestampFormat::DateTime, has_tooltip: false, title: "t", class: "k" }
            }
        }),
        ("items", || {
            rsx! {
                for density in ItemDensity::ALL {
                    for align in ItemAlign::ALL {
                        Item { label: t("L"), description: t("D"), start_content: b("s"), end_content: b("e"), density: *density, align: *align }
                    }
                }
            }
        }),
        ("item states", || {
            rsx! {
                Item { label: t("L"), on_click: |_| {} }
                Item { label: t("L"), on_click: |_| {}, is_selected: true }
                Item { label: t("L"), on_click: |_| {}, is_disabled: true }
                Item { label: t("L"), is_highlighted: true, is_selected: true }
                Item { label: t("L"), role: "option", is_selected: true, on_click: |_| {}, tabindex: "-1" }
                Item { label: t("L"), role: "option", "aria-selected": false, is_disabled: true }
            }
        }),
        ("item lines", || {
            rsx! {
                Item { label: t("L"), description: t("D"), layout: ItemLayout::Inline }
                Item { label: t("L"), label_lines: 1, description: t("D"), description_lines: 2 }
                Item { label: b("L"), description: b("D"), label_lines: 3 }
                Item { label: t("L"), r#as: "li", class: "k", style: "color: red", "aria-current": "page" }
            }
        }),
        ("lists", || {
            rsx! {
                for edge in ListEdge::ALL {
                    for has_dividers in [false, true] {
                        List { edge: *edge, has_dividers, header: t("H"), density: ItemDensity::Compact,
                            ListItem { label: t("A") }
                            ListItem { label: t("B"), description: t("D"), on_click: |_| {}, is_selected: true }
                        }
                    }
                }
            }
        }),
        ("list bare", || rsx! { List { class: "k", ListItem { label: t("A"), "data-x": "1" } } }),
        ("trees", || rsx! { for density in ItemDensity::ALL { TreeList { items: tree(), density: *density, "aria-label": "Files", class: "k" } } }),
        ("tree flat", || {
            let items = tree().into_iter().map(|item| TreeListItemData {
                children: Vec::new(),
                start_content: None,
                end_content: None,
                is_selected: false,
                is_expanded: false,
                ..item
            });
            let items = items.zip(["A", "B"]).map(|(item, label)| TreeListItemData { label: t(label), ..item }).collect::<Vec<_>>();
            rsx! { TreeList { items } }
        }),
        ("outlines", || rsx! { for density in OutlineDensity::ALL { Outline { items: outline(), active_id: "b", density: *density, label: "On page" } } }),
        ("collapsibles", || {
            rsx! {
                Collapsible { trigger: t("T"), is_open: true, "x" }
                Collapsible { trigger: t("T"), is_open: false, class: "k", "x" }
                Collapsible { trigger: b("T"), is_open: true, chevron_position: ChevronPosition::Start, "x" }
            }
        }),
        ("collapsible groups", || {
            rsx! {
                for density in ItemDensity::ALL {
                    CollapsibleGroup {
                        r#type: CollapsibleGroupType::Multiple, value: vec!["a".to_owned()], has_dividers: true, density: *density, chevron_position: ChevronPosition::Start,
                        Collapsible { trigger: t("A"), value: "a", "x" }
                        Collapsible { trigger: t("B"), value: "b", "y" }
                    }
                }
            }
        }),
    ]
}

pub fn second() -> Vec<Case> {
    vec![
        ("chat layouts", || rsx! { for density in ChatDensity::ALL { ChatLayout { density: *density, composer: b("c"), empty_state: t("none"), "x" } } }),
        ("chat layout empty", || rsx! { ChatLayout { composer: b("c"), empty_state: t("none"), class: "k" } }),
        ("chat scroll buttons", || {
            rsx! {
                ChatLayoutScrollButton { is_visible: true, on_click: |_| {} }
                ChatLayoutScrollButton { is_visible: false, label: "New", on_click: |_| {}, class: "k" }
            }
        }),
        ("chat messages", || {
            rsx! {
                for density in ChatDensity::ALL {
                    ChatMessageList { density: *density, is_streaming: *density == ChatDensity::Compact,
                        ChatMessage { sender: ChatMessageSender::User, avatar: b("a"), metadata: t("m"), ChatMessageBubble { "x" } }
                        ChatMessage { sender: ChatMessageSender::Assistant, metadata: t("m"),
                            ChatMessageBubble { variant: ChatBubbleVariant::Ghost, width: 300, metadata: t("bm"), style: "color: red", "x" }
                        }
                        ChatMessage { sender: ChatMessageSender::System, ChatMessageBubble { "x" } }
                    }
                }
            }
        }),
        ("chat metadata", || {
            rsx! {
                ChatMessage { sender: ChatMessageSender::User,
                    ChatMessageMetadata { timestamp: t("t"), footer: t("f"), class: "k", "x" }
                    ChatMessageMetadata {}
                }
            }
        }),
        ("chat system", || {
            rsx! {
                ChatSystemMessage { "x" }
                ChatSystemMessage { variant: ChatSystemMessageVariant::Divider, icon: b("i"), class: "k", "x" }
            }
        }),
        ("chat composers", || {
            rsx! {
                for density in ChatDensity::ALL {
                    ChatComposer { density: *density, on_submit: |_| {}, value: "", placeholder: "Ask" }
                }
                ChatComposer {
                    on_submit: |_| {}, on_stop: |_| {}, is_stop_shown: true, value: "hi", elevation: ChatComposerElevation::None, drawer: b("d"),
                    footer_actions: b("f"), send_actions: b("s"), status: ChatComposerStatus { r#type: ChatStatusType::Error, message: Some("bad".to_owned()) },
                }
                ChatComposer {
                    on_submit: |_| {}, is_disabled: true, value: "hi", input: b("in"), send_button: b("go"),
                    status: ChatComposerStatus { r#type: ChatStatusType::Warning, message: Some("w".to_owned()) }, status_position: ChatStatusPosition::Top, class: "k",
                }
            }
        }),
        ("chat drawer", || rsx! { ChatComposerDrawer { label: "Files", class: "k", "x" } }),
        ("chat send", || {
            rsx! {
                ChatSendButton { on_send: |_| {} }
                ChatSendButton { is_stop_shown: true, on_stop: |_| {}, size: ChatSendButtonSize::Sm }
                ChatSendButton { is_disabled: true, size: ChatSendButtonSize::Md, send_icon: b("i") }
            }
        }),
        ("text inputs", || {
            rsx! {
                for size in ControlSize::ALL {
                    TextInput { label: "L", size: *size, value: "v" }
                    TextInput { label: "L", size: *size, value: "", is_label_hidden: true, placeholder: "p", is_disabled: true }
                }
            }
        }),
        ("text input parts", || {
            rsx! {
                TextInput {
                    id: "me", label: "L", description: t("D"), label_tooltip: "why", value: "v", r#type: TextInputType::Search, width: 200, is_required: true,
                    is_loading: true, has_spell_check: false, start_icon: rsx! { X { size: 14 } }, end_content: b("e"), has_clear: true, class: "k1",
                    container_class_name: "k2", control_class_name: "k3", autocomplete: "off", name: "n", role: "combobox", "aria-expanded": true,
                    "aria-describedby": "z", has_auto_focus: true,
                }
            }
        }),
        ("text input read only", || {
            rsx! {
                TextInput { label: "L", value: "v", is_read_only: true, has_clear: true, "aria-label": "own", is_label_hidden: true, has_spell_check: true }
            }
        }),
        ("text input status", || {
            rsx! {
                for kind in FieldStatusType::ALL {
                    for variant in StatusVariant::ALL {
                        TextInput { label: "L", value: "", status: status(*kind, Some("m")), status_variant: *variant }
                    }
                }
            }
        }),
        ("text areas", || {
            rsx! {
                TextArea { label: "L", value: "a\nb" }
                TextArea {
                    id: "me", label: "L", is_label_hidden: true, value: "", rows: 6, size: ControlSize::Sm, is_disabled: true, placeholder: "p", width: "100%",
                    control_class_name: "k3", has_auto_focus: true, description: t("D"),
                }
                TextArea {
                    label: "L", value: "v", is_read_only: true, has_spell_check: false, status: status(FieldStatusType::Error, Some("m")),
                    status_variant: StatusVariant::Tooltip,
                }
                TextArea { label: "L", value: "v", status: status(FieldStatusType::Warning, Some("m")) }
            }
        }),
        ("selectors", || rsx! { for size in ControlSize::ALL { Selector { label: "L", size: *size, options: fruits(), value: "c", on_change: |_| {} } } }),
        ("selector parts", || {
            rsx! {
                Selector {
                    id: "me", label: "L", options: fruits(), placeholder: "Pick", on_change: |_| {}, description: t("D"), label_tooltip: "why", width: 160,
                    status: status(FieldStatusType::Error, None), container_class_name: "k2", control_class_name: "k3",
                }
                Selector { label: "L", is_label_hidden: true, is_disabled: true, options: fruits(), value: "a", on_change: |_| {} }
            }
        }),
        ("switches", || {
            rsx! {
                Switch { label: "L", value: true }
                Switch {
                    label: "L", value: false, size: ControlSize::Sm, description: t("D"), label_tooltip: "why", label_position: LabelPosition::Start,
                    label_spacing: LabelSpacing::Spread, is_disabled: true, class: "k", width: 100, "data-x": "1",
                }
                Switch { id: "me", label: "L", value: true, is_label_hidden: true, class: "k", "data-x": "1", width: 20 }
            }
        }),
        ("checkboxes", || {
            rsx! {
                CheckboxInput { label: "L", value: true }
                CheckboxInput { id: "me", name: "n", label: "L", value: CheckboxValue::Indeterminate, description: t("D"), is_disabled: true, class: "k", size: ControlSize::Sm }
                CheckboxInput { label: "L", value: false, is_label_hidden: true, class: "k" }
            }
        }),
        ("checkbox lists", || {
            rsx! {
                for density in FormDensity::ALL {
                    CheckboxList { label: "L", density: *density, description: t("D"), label_tooltip: "why", value: vec!["a".to_owned()], on_change: |_| {},
                        CheckboxListItem { value: "a", label: "A" }
                        CheckboxListItem { value: "b", label: "B", is_disabled: true, description: t("d") }
                    }
                }
            }
        }),
        ("radio lists", || {
            rsx! {
                RadioList { label: "L", value: "a", on_change: |_| {},
                    RadioListItem { value: "a", label: "A" }
                    RadioListItem { value: "b", label: "B", description: t("d"), is_disabled: true }
                }
                RadioList { label: "L", is_label_hidden: true, is_disabled: true, value: "a", on_change: |_| {}, class: "k", description: t("D"),
                    RadioListItem { value: "a", label: "A" }
                }
            }
        }),
        ("sliders", || {
            rsx! {
                Slider { label: "L", value: 30 }
                Slider {
                    label: "L", is_label_hidden: true, min: -1, max: 1, step: 0.1, value: 0.3, value_display: SliderValueDisplay::Text,
                    format_value: |value: f64| format!("{value}x"), is_disabled: true, width: 200, class: "k", container_class_name: "k2", description: t("D"),
                }
                Slider { label: "L", min: 5, max: 5, value: 5, value_display: SliderValueDisplay::None }
            }
        }),
        ("segments", || {
            rsx! {
                for size in ControlSize::ALL {
                    SegmentedControl { label: "L", size: *size, value: "a", on_change: |_| {}, panel_id: "p", class: "k", "data-tabs": "",
                        SegmentedControlItem { value: "a", label: "A", icon: b("i") }
                        SegmentedControlItem { value: "b", label: "B", is_label_hidden: true, icon: b("i") }
                        SegmentedControlItem { value: "c", label: "C", is_disabled: true }
                    }
                }
            }
        }),
        ("segments fill", || {
            rsx! {
                SegmentedControl { label: "L", layout: ControlLayout::Fill, value: "a", on_change: |_| {}, is_disabled: true, SegmentedControlItem { value: "a", label: "A" } }
            }
        }),
        ("tabs", || {
            rsx! {
                for size in ControlSize::ALL {
                    TabList {
                        size: *size, value: "a", on_change: |_| {}, has_divider: *size == ControlSize::Md,
                        layout: if *size == ControlSize::Lg { ControlLayout::Fill } else { ControlLayout::Hug }, "aria-label": "L",
                        Tab { value: "a", label: "A", panel_id: "p", end_content: b("e") }
                        Tab { value: "b", label: "B", is_label_hidden: true, icon: b("i") }
                        Tab { value: "c", label: "C", is_disabled: true }
                    }
                }
            }
        }),
        ("time inputs", || {
            rsx! {
                TimeInput { label: "L", value: "09:05" }
                TimeInput { label: "L", value: "21:05:09", hour_format: HourFormat::H24, size: ControlSize::Sm, is_label_hidden: true }
                TimeInput { label: "L", hour_format: HourFormat::H24 }
                TimeInput { label: "L", value: "00:30", placeholder: "p", is_disabled: true, width: 90, class: "k", description: t("D") }
            }
        }),
        ("form layouts", || {
            rsx! {
                for direction in FormDirection::ALL {
                    FormLayout { direction: *direction, class: "k",
                        Field { label: "L", input_id: "i", description: t("D"), label_tooltip: "why", "x" }
                        Field { label: "L", is_label_hidden: true, class: "k2", "x" }
                    }
                }
            }
        }),
        ("tokenizers", || {
            rsx! {
                Tokenizer { label: "L", search_source: source(), value: people(), on_change: |_| {}, placeholder: "Add" }
                Tokenizer {
                    label: "L", is_label_hidden: true, search_source: source(), value: Vec::new(), on_change: |_| {}, placeholder: "Add", size: ControlSize::Sm,
                    width: 300, description: t("D"), container_class_name: "k2", control_class_name: "k3", has_auto_focus: true,
                }
                Tokenizer { label: "L", search_source: source(), value: people(), on_change: |_| {}, is_disabled: true }
            }
        }),
        ("typeahead items", || {
            let [first, second] = <[_; 2]>::try_from(people()).ok().expect("두 사람");
            rsx! {
                TypeaheadItem { item: first }
                TypeaheadItem { item: second, icon: b("i"), description: t("D") }
            }
        }),
        ("calendars", || {
            rsx! {
                for week_starts_on in [WeekdayName::Sun, WeekdayName::Mon] {
                    for value in ["2024-02-29", "2023-10-01", "2026-02-15"] {
                        Calendar { value: Some(Some(value.to_owned())), on_change: |_| {}, week_starts_on }
                    }
                }
            }
        }),
        ("calendar inside", || rsx! { Calendar { value: Some(None), focus_date: "2021-05-20", has_outside_days: false, class: "k" } }),
        ("code blocks", || {
            rsx! {
                CodeBlock { code: "let a = 1;\nb" }
                CodeBlock { code: "x", language: "ts", size: CodeBlockSize::Md, is_wrapped: true, max_height: 200, has_copy_button: false, class: "k" }
                CodeBlock { code: "x", language: "ts", has_language_label: false }
            }
        }),
        ("code tokens", || {
            rsx! {
                CodeBlock {
                    code: "let a = \"😀b\";", language: "ts",
                    tokenizer: |_| {
                        vec![
                            CodeBlockToken { r#type: "keyword".to_owned(), start: 0, end: 3 },
                            CodeBlockToken { r#type: "string".to_owned(), start: 8, end: 13 },
                        ]
                    },
                }
            }
        }),
        ("tables", || {
            let column = |key: &str, header: Element, width| TableColumn { key: key.to_owned(), header: Some(header), width, render_cell: None };
            let columns = || {
                vec![
                    column("name", t("Name"), Some(TableColumnWidth::Proportional { value: 2.0, min_width: Some(80.0) })),
                    column("count", t("Count"), Some(TableColumnWidth::Pixel { value: 90.0 })),
                    column("ok", b("Ok"), None),
                ]
            };
            let aligns = [TableVerticalAlign::Middle, TableVerticalAlign::Top, TableVerticalAlign::Bottom, TableVerticalAlign::Middle];
            rsx! {
                for (at , dividers) in TableDividers::ALL.iter().enumerate() {
                    for density in TableDensity::ALL {
                        Table {
                            data: rows(), id_key: TableIdKey::Field("id".to_owned()), dividers: *dividers, density: *density, has_hover: at % 2 == 1,
                            vertical_align: aligns[at], columns: columns(),
                        }
                    }
                }
            }
        }),
        ("table rendered", || {
            let render_cell = Some(Callback::new(|row: Map<String, Value>| {
                let name = row["name"].as_str().unwrap_or_default().to_owned();
                rsx! { b { "{name}" } }
            }));
            let columns = vec![TableColumn { key: "name".to_owned(), header: Some(t("Name")), width: None, render_cell }];
            rsx! { Table { data: rows(), id_key: TableIdKey::Field("id".to_owned()), aria_label: "T", class: "k", columns } }
        }),
    ]
}
