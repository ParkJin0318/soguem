use ui_base::prelude::*;
use ui_kit::ui::{
    Alignment, ContainerRevealOptions, ContentRevealOptions, Item, ItemDensity, Placement, Popover, PopoverTriggerRenderProps, Text, TextColor, TextType,
    use_container_reveal,
};
use ui_kit::{IconButton, Menu, MenuAlign, MenuItem, MenuTrigger, Size};

pub type PickerTrigger = PopoverTriggerRenderProps;

pub const HOVER_INTENT_MS: i64 = 90;

#[component]
pub fn Picker(
    open: bool,
    on_open_change: EventHandler<bool>,
    label: String,
    #[props(default = 380.0)] width: f64,
    trigger: Callback<PickerTrigger, Element>,
    children: Element,
) -> Element {
    rsx! {
        Popover {
            is_open: open,
            on_open_change,
            label,
            close_button_label: t!("Close"),
            padding: 0,
            width,
            placement: Placement::Below,
            alignment: Alignment::Start,
            class: "git-picker-layer",
            content: rsx! { div { class: "git-picker", {children} } },
            render_trigger: trigger,
        }
    }
}

#[component]
pub fn PickerHead(children: Element) -> Element {
    rsx! { div { class: "git-picker-head", {children} } }
}

#[component]
pub fn PickerBody(label: String, children: Element) -> Element {
    rsx! { div { class: "git-picker-body", role: "listbox", "aria-label": "{label}", {children} } }
}

#[component]
pub fn PickerFoot(children: Element) -> Element {
    rsx! { div { class: "git-picker-foot", {children} } }
}

#[component]
pub fn PickerGroup(children: Element) -> Element {
    rsx! { Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "git-picker-group", {children} } }
}

#[component]
pub fn PickerNote(children: Element) -> Element {
    rsx! { Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "git-picker-note", {children} } }
}

#[derive(Clone, PartialEq)]
pub struct RowMenu {
    pub label: String,
    pub items: Vec<MenuItem>,
}

#[component]
pub fn PickerRow(
    selected: bool,
    #[props(default)] disabled: bool,
    icon: Element,
    label: String,
    description: Option<String>,
    title: Option<String>,
    mark: Option<Element>,
    menu: Option<RowMenu>,
    on_pick: EventHandler<()>,
    on_double_click: Option<EventHandler<()>>,
) -> Element {
    let mut toggle = use_hook(|| CopyValue::new(None::<EventHandler<()>>));
    let mut menu_open = use_signal(|| false);
    let reveal = use_container_reveal(menu.is_some());
    let container = reveal.get_container_props(ContainerRevealOptions { is_active: menu_open(), hover_delay: HOVER_INTENT_MS });
    let content = reveal.get_content_reveal_props(ContentRevealOptions { is_layout_preserved: true, ..Default::default() });
    let double_click = use_callback(move |_: MouseEvent| {
        if let Some(on_double_click) = on_double_click {
            on_double_click.call(());
        }
    });
    let context_menu = use_callback(move |event: MouseEvent| {
        event.prevent_default();
        let open = *toggle.peek();
        if let Some(open) = open {
            open.call(());
        }
    });
    let on_open = use_callback(move |open: bool| {
        if *menu_open.peek() != open {
            menu_open.set(open);
        }
    });
    let has_menu = menu.is_some();
    let end_content = (mark.is_some() || has_menu).then(|| {
        rsx! {
            span { class: "git-picker-end", onclick: move |event| event.halt(),
                {mark}
                if let Some(RowMenu { label, items }) = menu {
                    span { class: classes!("git-reveal", content.class), style: content.style,
                        Menu {
                            align: MenuAlign::Right,
                            items,
                            trigger: move |MenuTrigger { open, is_open }| {
                                toggle.set(Some(open));
                                rsx! {
                                    OpenSignal { open: is_open, on_change: on_open }
                                    IconButton { label: label.clone(), size: Size::Xs, on_click: move |_| open.call(()), ui_base::icons::MoreHorizontal { size: 14 } }
                                }
                            },
                        }
                    }
                }
            }
        }
    });
    rsx! {
        Item {
            r#as: "div",
            role: "option",
            aria_selected: selected,
            density: ItemDensity::Compact,
            class: classes!("git-picker-row", container.class),
            style: container.style,
            is_selected: selected,
            is_disabled: disabled,
            title,
            start_content: rsx! { span { class: "git-picker-icon", {icon} } },
            label: rsx! { "{label}" },
            description: description.map(|description| rsx! { "{description}" }),
            on_click: move |_| on_pick.call(()),
            on_double_click: on_double_click.map(|_| double_click),
            on_context_menu: has_menu.then_some(context_menu),
            end_content,
        }
    }
}

#[component]
pub fn OpenSignal(open: bool, on_change: EventHandler<bool>) -> Element {
    use_layout(open, move || on_change.call(open));
    rsx! {}
}

pub(crate) fn current_icon(is_current: bool, other: Element) -> Element {
    if is_current {
        rsx! { ui_base::icons::Check { size: 16 } }
    } else {
        other
    }
}
