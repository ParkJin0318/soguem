use ui_base::prelude::*;
use web_sys::{ScrollIntoViewOptions, ScrollLogicalPosition};

use super::hooks::emit;
use crate::icons::Search;

#[component]
pub fn CommandPaletteInput(
    value: String,
    on_value_change: EventHandler<String>,
    label: Option<String>,
    placeholder: Option<String>,
    end_content: Option<Element>,
    class: Option<String>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    on_focus: Option<EventHandler<FocusEvent>>,
    on_blur: Option<EventHandler<FocusEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let own = use_element();
    let input = reference.unwrap_or(own);
    use_mount(move || input.focus());
    rsx! {
        div { class: classes!("flex h-12 min-w-0 items-center gap-3 px-4", class),
            Search { size: 16, "aria-hidden": "true", class: "flex-none text-ink-tertiary" }
            input {
                onmounted: input.mount(),
                r#type: "text",
                value,
                "aria-label": label.unwrap_or_else(|| tc!("palette", "Search")),
                placeholder: placeholder.unwrap_or_else(|| tc!("palette", "Search")),
                autocomplete: "off",
                "autocorrect": "off",
                spellcheck: "false",
                oninput: move |event| on_value_change.call(event.value()),
                onkeydown: move |event| emit(on_key_down, event),
                onfocus: move |event| emit(on_focus, event),
                onblur: move |event| emit(on_blur, event),
                class: "h-full min-w-0 flex-1 bg-transparent text-item text-ink outline-none placeholder:text-ink-tertiary",
                ..attributes,
            }
            if let Some(end_content) = end_content {
                div { class: "flex flex-none items-center gap-2", {end_content} }
            }
        }
    }
}

#[component]
pub fn CommandPaletteList(id: Option<String>, label: Option<String>, class: Option<String>, children: Element) -> Element {
    rsx! {
        div {
            id,
            role: "listbox",
            "aria-label": label.unwrap_or_else(|| t!("Results")),
            class: classes!("flex min-h-0 flex-col gap-2 overflow-y-auto p-1.5", class),
            {children}
        }
    }
}

#[component]
pub fn CommandPaletteGroup(heading: String, class: Option<String>, children: Element) -> Element {
    let heading_id = use_id();
    rsx! {
        div { role: "group", "aria-labelledby": "{heading_id}", class: classes!("flex min-w-0 flex-col gap-px", class),
            div { id: "{heading_id}", class: "ui-menu-label", "{heading}" }
            {children}
        }
    }
}

#[component]
pub fn CommandPaletteItem(
    value: String,
    #[props(default = false)] is_selected: bool,
    on_select: Option<EventHandler<String>>,
    on_mouse_move: Option<EventHandler<MouseEvent>>,
    class: Option<String>,
    children: Element,
) -> Element {
    let row = use_element();
    use_layout(is_selected, move || {
        if let Some(row) = row.get().filter(|_| is_selected) {
            let nearest = ScrollIntoViewOptions::new();
            nearest.set_block(ScrollLogicalPosition::Nearest);
            row.scroll_into_view_with_scroll_into_view_options(&nearest);
        }
    });
    let picked = value.clone();
    rsx! {
        div {
            onmounted: row.mount(),
            role: "option",
            "aria-selected": is_selected.to_string(),
            "data-value": "{value}",
            onmousedown: move |event| event.prevent_default(),
            onmousemove: move |event| emit(on_mouse_move, event),
            onclick: move |_| emit(on_select, picked.clone()),
            class: classes!(
                "flex min-h-[30px] min-w-0 items-center gap-2 rounded-md px-2 py-1.5 text-body text-ink",
                is_selected.then_some("bg-menu-hover"),
                class,
            ),
            {children}
        }
    }
}

#[component]
pub fn CommandPaletteEmpty(children: Element) -> Element {
    rsx! { div { class: "flex min-h-20 items-center justify-center px-4 py-6 text-center text-body text-ink-secondary", {children} } }
}

#[component]
pub fn CommandPaletteFooter(class: Option<String>, children: Element) -> Element {
    rsx! { div { class: classes!("flex h-9 min-w-0 items-center gap-4 px-4 text-meta text-ink-tertiary", class), {children} } }
}
