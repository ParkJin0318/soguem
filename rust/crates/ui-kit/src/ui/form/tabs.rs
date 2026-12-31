use ui_base::prelude::*;
use ui_base::{ElementExt, active_element};

use super::{ControlLayout, ControlSize};
use crate::ui::hooks::{emit, use_selection_indicator};
use crate::ui::layout::use_provided;
use crate::ui::motion::use_swap_panel;

#[derive(Clone, PartialEq)]
struct ChoiceState {
    value: String,
    on_change: EventHandler<String>,
    size: ControlSize,
    fill: bool,
    is_disabled: bool,
}

#[derive(Clone, Copy)]
struct SegmentScope(Signal<ChoiceState>);

#[derive(Clone, Copy)]
struct TabScope(Signal<ChoiceState>);

fn segment_height(size: ControlSize) -> &'static str {
    match size {
        ControlSize::Sm => "h-6",
        ControlSize::Md => "h-7",
        ControlSize::Lg => "h-8",
    }
}

fn segment_square(size: ControlSize) -> &'static str {
    match size {
        ControlSize::Sm => "w-6",
        ControlSize::Md => "w-7",
        ControlSize::Lg => "w-8",
    }
}

fn tab_height(size: ControlSize) -> &'static str {
    match size {
        ControlSize::Sm => "h-8",
        ControlSize::Md => "h-9",
        ControlSize::Lg => "h-10",
    }
}

#[component]
pub fn SegmentedControl(
    label: String,
    #[props(default = ControlSize::Md)] size: ControlSize,
    #[props(default = ControlLayout::Hug)] layout: ControlLayout,
    value: String,
    on_change: EventHandler<String>,
    #[props(default = false)] is_disabled: bool,
    panel_id: Option<String>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let fill = layout == ControlLayout::Fill;
    let indicator = use_selection_indicator("[aria-pressed=\"true\"]");
    let panel = panel_id.clone();
    use_swap_panel(&value, move || panel.clone());
    use_provided(ChoiceState { value, on_change, size, fill, is_disabled }, SegmentScope);
    rsx! {
        div {
            onmounted: indicator.container_ref.mount(),
            role: "group",
            "aria-label": "{label}",
            "aria-controls": panel_id,
            class: classes!(
                if fill { "flex w-full" } else { "inline-flex max-w-full" },
                "relative min-w-0 items-center gap-0.5 rounded-full p-0.5 inset-ring-1 inset-ring-line",
                class,
            ),
            ..attributes,
            span { onmounted: indicator.indicator_ref.mount(), "aria-hidden": "true", class: "ui-indicator" }
            {children}
        }
    }
}

#[component]
pub fn SegmentedControlItem(
    value: String,
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    icon: Option<Element>,
    #[props(default = false)] is_disabled: bool,
) -> Element {
    let scope = use_hook(try_consume_context::<SegmentScope>).map(|scope| scope.0.cloned());
    let size = scope.as_ref().map_or(ControlSize::Md, |scope| scope.size);
    let fill = scope.as_ref().is_some_and(|scope| scope.fill);
    let selected = scope.as_ref().is_some_and(|scope| scope.value == value);
    let is_disabled = is_disabled || scope.as_ref().is_some_and(|scope| scope.is_disabled);
    let on_change = scope.map(|scope| scope.on_change);
    rsx! {
        button {
            r#type: "button",
            "aria-pressed": selected,
            disabled: is_disabled,
            "aria-label": is_label_hidden.then(|| label.clone()),
            title: is_label_hidden.then(|| label.clone()),
            class: classes!(
                "relative inline-flex min-w-0 shrink-0 items-center justify-center gap-1.5 rounded-full text-body font-medium transition-colors duration-120 motion-reduce:transition-none",
                "disabled:opacity-50",
                segment_height(size),
                if is_label_hidden { segment_square(size) } else { "px-2.5" },
                fill.then_some("flex-1 shrink"),
                if selected { "text-ink" } else { "text-ink-secondary enabled:hover:bg-hover enabled:hover:text-ink" },
            ),
            onclick: move |_| {
                if !selected {
                    emit(on_change, value.clone());
                }
            },
            {icon}
            if !is_label_hidden {
                span { class: "truncate", "{label}" }
            }
        }
    }
}

fn tab_step(key: &str, at: usize, count: usize) -> Option<usize> {
    match key {
        "ArrowRight" => Some((at + 1) % count),
        "ArrowLeft" => Some((at + count - 1) % count),
        "Home" => Some(0),
        "End" => Some(count - 1),
        _ => None,
    }
}

const SELECTED_TAB: &str = "[role=\"tab\"][aria-selected=\"true\"]";

#[component]
pub fn TabList(
    #[props(default = ControlSize::Md)] size: ControlSize,
    #[props(default = ControlLayout::Hug)] layout: ControlLayout,
    value: String,
    on_change: EventHandler<String>,
    #[props(default = false)] has_divider: bool,
    class: Option<String>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let indicator = use_selection_indicator(SELECTED_TAB);
    let container = indicator.container_ref;
    use_swap_panel(&value, move || container.get()?.query_html(SELECTED_TAB)?.get_attribute("aria-controls"));
    let state = ChoiceState { value: value.clone(), on_change, size, fill: layout == ControlLayout::Fill, is_disabled: false };
    use_provided(state, TabScope);
    let move_focus = move |event: KeyboardEvent| {
        emit(on_key_down, event.clone());
        if event.is_prevented() {
            return;
        }
        let Some(container) = container.get() else { return };
        let tabs = container.query_all_html("[role=\"tab\"]:not(:disabled)");
        let active = active_element();
        let Some(at) = tabs.iter().position(|tab| Some(tab) == active.as_ref()) else { return };
        let Some(next) = tab_step(&event.key().to_string(), at, tabs.len()) else { return };
        event.prevent_default();
        let _ = tabs[next].focus();
        if let Some(chosen) = tabs[next].get_attribute("data-value").filter(|chosen| *chosen != value) {
            on_change.call(chosen);
        }
    };
    rsx! {
        div {
            onmounted: container.mount(),
            role: "tablist",
            class: classes!("relative flex min-w-0 items-stretch gap-1", has_divider.then_some("border-b border-line"), class),
            onkeydown: move_focus,
            ..attributes,
            span { onmounted: indicator.indicator_ref.mount(), "aria-hidden": "true", "data-kind": "tab", class: "ui-indicator" }
            {children}
        }
    }
}

#[component]
pub fn Tab(
    value: String,
    label: String,
    panel_id: Option<String>,
    #[props(default = false)] is_label_hidden: bool,
    icon: Option<Element>,
    end_content: Option<Element>,
    #[props(default = false)] is_disabled: bool,
) -> Element {
    let scope = use_hook(try_consume_context::<TabScope>).map(|scope| scope.0.cloned());
    let size = scope.as_ref().map_or(ControlSize::Md, |scope| scope.size);
    let fill = scope.as_ref().is_some_and(|scope| scope.fill);
    let selected = scope.as_ref().is_some_and(|scope| scope.value == value);
    let on_change = scope.map(|scope| scope.on_change);
    rsx! {
        button {
            r#type: "button",
            role: "tab",
            "aria-selected": selected,
            "aria-controls": panel_id,
            tabindex: if selected { "0" } else { "-1" },
            "data-value": "{value}",
            "aria-label": is_label_hidden.then(|| label.clone()),
            disabled: is_disabled,
            class: classes!(
                "relative inline-flex min-w-0 items-center justify-center gap-1.5 px-2 text-body font-medium transition-colors duration-120 motion-reduce:transition-none disabled:opacity-50",
                tab_height(size),
                fill.then_some("flex-1"),
                if selected { "text-ink" } else { "text-ink-secondary enabled:hover:text-ink" },
            ),
            onclick: move |_| {
                if !selected {
                    emit(on_change, value.clone());
                }
            },
            {icon}
            if !is_label_hidden {
                span { class: "truncate", "{label}" }
            }
            {end_content}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 탭은_끝에서_처음으로_돈다() {
        assert_eq!(tab_step("ArrowRight", 2, 3), Some(0));
        assert_eq!(tab_step("ArrowLeft", 0, 3), Some(2));
        assert_eq!(tab_step("Home", 2, 3), Some(0));
        assert_eq!(tab_step("End", 0, 3), Some(2));
        assert_eq!(tab_step("ArrowDown", 0, 3), None);
        assert_eq!(tab_step("ArrowRight", 0, 1), Some(0));
    }
}
