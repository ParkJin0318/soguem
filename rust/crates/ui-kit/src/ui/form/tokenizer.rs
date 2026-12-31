use std::rc::Rc;

use futures::future::LocalBoxFuture;
use jskit::text;
use ui_base::NativeEvent;
use ui_base::icons::X;
use ui_base::prelude::*;

use super::field::{Description, FieldLabel};
use super::{ControlSize, use_live_text, width_style};
use crate::ui::hooks::{emit, use_latest};
use crate::ui::layout::{Length, rendered};
use crate::ui::overlay::{Popover, PopoverRole};

#[derive(Clone, PartialEq)]
pub struct SearchableItem<T = ()> {
    pub id: String,
    pub label: String,
    pub element: Option<Element>,
    pub auxiliary_data: T,
}

pub type SearchAnswer<T> = LocalBoxFuture<'static, Result<Vec<SearchableItem<T>>>>;

pub struct SearchSource<T: 'static> {
    pub search: Rc<dyn Fn(String) -> SearchAnswer<T>>,
    pub bootstrap: Rc<dyn Fn() -> SearchAnswer<T>>,
    pub cancel: Option<Rc<dyn Fn()>>,
}

impl<T> SearchSource<T> {
    pub fn new(search: impl Fn(String) -> SearchAnswer<T> + 'static, bootstrap: impl Fn() -> SearchAnswer<T> + 'static) -> Self {
        SearchSource { search: Rc::new(search), bootstrap: Rc::new(bootstrap), cancel: None }
    }
}

impl<T> Clone for SearchSource<T> {
    fn clone(&self) -> Self {
        SearchSource { search: self.search.clone(), bootstrap: self.bootstrap.clone(), cancel: self.cancel.clone() }
    }
}

impl<T> PartialEq for SearchSource<T> {
    fn eq(&self, other: &Self) -> bool {
        let same_cancel = match (&self.cancel, &other.cancel) {
            (Some(own), Some(other)) => Rc::ptr_eq(own, other),
            (None, None) => true,
            _ => false,
        };
        same_cancel && Rc::ptr_eq(&self.search, &other.search) && Rc::ptr_eq(&self.bootstrap, &other.bootstrap)
    }
}

#[component]
pub fn TypeaheadItem<T: Clone + PartialEq + 'static>(item: SearchableItem<T>, icon: Option<Element>, description: Option<Element>) -> Element {
    let SearchableItem { label, element, .. } = item;
    let label = element.unwrap_or_else(|| rsx! { "{label}" });
    rsx! {
        if let Some(icon) = icon {
            span { "aria-hidden": "true", class: "flex shrink-0 items-center", {icon} }
        }
        span { class: "flex min-w-0 flex-1 flex-col",
            span { class: "truncate", {label} }
            if let Some(description) = rendered(description) {
                span { class: "truncate text-meta text-ink-tertiary", {description} }
            }
        }
    }
}

fn unchosen<T: Clone>(results: &[SearchableItem<T>], chosen: &[SearchableItem<T>], most: usize) -> Vec<SearchableItem<T>> {
    results.iter().filter(|item| !chosen.iter().any(|own| own.id == item.id)).take(most).cloned().collect()
}

fn stepped_entry(active: usize, down: bool, count: usize) -> usize {
    if down { (active + 1).min(count.saturating_sub(1)) } else { active.saturating_sub(1) }
}

#[component]
fn TokenSlot<T: Clone + PartialEq + 'static>(
    item: SearchableItem<T>,
    render_token: Option<Callback<(SearchableItem<T>, EventHandler<()>), Element>>,
    remove: Callback<String>,
    is_disabled: bool,
) -> Element {
    let id = item.id.clone();
    let on_remove = use_callback(move |(): ()| remove.call(id.clone()));
    if let Some(render) = render_token {
        return render.call((item, on_remove));
    }
    let label = item.label;
    rsx! {
        span { class: "ui-chip",
            span { class: "truncate", "{label}" }
            if !is_disabled {
                button {
                    r#type: "button",
                    class: "ui-chip-remove",
                    "aria-label": t!("Remove {label}", label = label),
                    onclick: move |_| on_remove.call(()),
                    X { size: 12 }
                }
            }
        }
    }
}

#[component]
pub fn Tokenizer<T: Clone + PartialEq + 'static>(
    label: String,
    #[props(default = false)] is_label_hidden: bool,
    description: Option<Element>,
    #[props(default = ControlSize::Md)] size: ControlSize,
    width: Option<Length>,
    placeholder: Option<String>,
    search_source: SearchSource<T>,
    value: Vec<SearchableItem<T>>,
    on_change: EventHandler<Vec<SearchableItem<T>>>,
    #[props(default = false)] has_entries_on_focus: bool,
    #[props(default = 0)] debounce_ms: i64,
    empty_search_text: Option<String>,
    #[props(default = false)] has_auto_focus: bool,
    #[props(default = false)] is_disabled: bool,
    #[props(default = 50)] max_entries: usize,
    render_item: Option<Callback<SearchableItem<T>, Element>>,
    render_token: Option<Callback<(SearchableItem<T>, EventHandler<()>), Element>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    container_class_name: Option<String>,
    control_class_name: Option<String>,
    class: Option<String>,
) -> Element {
    let input_id = use_id();
    let list_id = use_id();
    let frame = use_element();
    let input = use_element();
    let live = use_live_text();
    let timer = use_timer();
    let mut query = use_signal(String::new);
    let mut open = use_signal(|| false);
    let mut results = use_signal(|| None::<Vec<SearchableItem<T>>>);
    let mut active = use_signal(|| 0usize);
    let mut serial = use_hook(|| CopyValue::new(0u64));
    let source = use_latest(search_source);
    let chosen = use_latest(value.clone());
    use_mount(move || {
        if has_auto_focus {
            input.focus();
        }
    });

    let shown = unchosen(results.read().as_deref().unwrap_or_default(), &value, max_entries);
    let count = shown.len();
    let empty = empty_search_text.filter(|_| results.read().is_some() && count == 0 && !text::trim(&query.read()).is_empty());
    let visible = open() && !is_disabled && (count > 0 || empty.is_some());
    let active_index = active().min(count.saturating_sub(1));
    let entries = use_latest(shown.clone());

    let mut turn = move || {
        let next = *serial.peek() + 1;
        serial.set(next);
        next
    };
    let mut ask = move |text: String| {
        timer.clear();
        let mine = turn();
        let is_bare = text::trim(&text).is_empty();
        let run = move || {
            let source = source.peek().clone();
            if let Some(cancel) = &source.cancel {
                cancel();
            }
            let answer = if is_bare { (source.bootstrap)() } else { (source.search)(text) };
            spawn(async move {
                let found = answer.await;
                if *serial.peek() != mine {
                    return;
                }
                if found.is_ok() {
                    active.set(0);
                }
                results.set(Some(found.unwrap_or_default()));
            });
        };
        if is_bare || debounce_ms <= 0 {
            run();
        } else {
            timer.set(debounce_ms as u32, run);
        }
    };
    let mut close = move || {
        if *open.peek() {
            open.set(false);
        }
        timer.clear();
        turn();
    };
    let mut add = move |item: SearchableItem<T>| {
        let mut next = chosen.peek().clone();
        next.push(item);
        on_change.call(next);
        query.set(String::new());
        active.set(0);
        if has_entries_on_focus {
            ask(String::new());
        } else {
            results.set(None);
            close();
        }
    };
    let remove = use_callback(move |id: String| {
        let next = chosen.peek().iter().filter(|item| item.id != id).cloned().collect();
        on_change.call(next);
        input.focus();
    });
    let on_input = move |event: FormEvent| {
        let text = event.value();
        live.typed(&text);
        query.set(text.clone());
        open.set(true);
        if text::trim(&text).is_empty() && !has_entries_on_focus {
            turn();
            results.set(None);
        } else {
            ask(text);
        }
    };
    let on_input_key = move |event: KeyboardEvent| {
        emit(on_key_down, event.clone());
        if event.is_prevented() || event.is_composing() {
            return;
        }
        match event.key() {
            key @ (Key::ArrowDown | Key::ArrowUp) => {
                event.prevent_default();
                if !visible {
                    open.set(true);
                    if results.peek().is_none() {
                        let text = query.peek().clone();
                        ask(text);
                    }
                    return;
                }
                active.set(stepped_entry(active_index, key == Key::ArrowDown, count));
            }
            Key::Enter if visible => {
                let picked = entries.peek().get(active_index).cloned();
                if let Some(picked) = picked {
                    event.prevent_default();
                    add(picked);
                }
            }
            Key::Backspace if query.peek().is_empty() && !chosen.peek().is_empty() => {
                event.prevent_default();
                let mut next = chosen.peek().clone();
                next.pop();
                on_change.call(next);
            }
            Key::Escape if visible => {
                event.prevent_default();
                event.halt();
                close();
            }
            _ => {}
        }
    };

    let rows = shown.into_iter().enumerate().map(|(at, item)| {
        let content = match render_item {
            Some(render) => render.call(item.clone()),
            None => rsx! { TypeaheadItem { item: item.clone() } },
        };
        rsx! {
            div {
                key: "{item.id}",
                id: "{list_id}-{at}",
                role: "option",
                "aria-selected": at == active_index,
                "data-active": at == active_index,
                class: "ui-menu-row",
                onpointermove: move |_| {
                    if *active.peek() != at {
                        active.set(at);
                    }
                },
                onclick: move |_| add(item.clone()),
                {content}
            }
        }
    });
    let list = rsx! {
        div {
            role: "listbox",
            id: "{list_id}",
            "aria-label": "{label}",
            class: "flex max-h-72 flex-col gap-px overflow-y-auto overscroll-contain",
            onmousedown: move |event| event.prevent_default(),
            {rows}
            if let Some(text) = empty {
                div { class: "px-2 py-1.5 text-body text-ink-tertiary", "{text}" }
            }
        }
    };

    let hint = placeholder.filter(|_| value.is_empty());
    rsx! {
        div { class: classes!("flex min-w-0 flex-col gap-1.5", container_class_name, class), ..width_style(width.as_ref()),
            if !is_label_hidden {
                FieldLabel { html_for: input_id.clone(), label: label.clone() }
            }
            if let Some(content) = rendered(description) {
                Description { content }
            }
            div {
                onmounted: frame.mount(),
                class: classes!("ui-input h-auto flex-wrap gap-1 py-1", control_class_name),
                "data-size": (size == ControlSize::Sm).then_some("sm"),
                "data-disabled": is_disabled.then_some("true"),
                onpointerdown: move |event| {
                    if event.native_target() == frame.element() {
                        event.prevent_default();
                        input.focus();
                    }
                },
                for item in value {
                    span { key: "{item.id}", class: "contents",
                        TokenSlot { item, render_token, remove, is_disabled }
                    }
                }
                input {
                    onmounted: input.mount(),
                    id: "{input_id}",
                    r#type: "text",
                    value: live.shown(&query.read()),
                    placeholder: hint,
                    disabled: is_disabled,
                    "data-autofocus": has_auto_focus.then_some(""),
                    autocomplete: "off",
                    spellcheck: "false",
                    role: "combobox",
                    "aria-autocomplete": "list",
                    "aria-expanded": visible,
                    "aria-controls": visible.then(|| list_id.clone()),
                    "aria-activedescendant": (visible && count > 0).then(|| format!("{list_id}-{active_index}")),
                    "aria-label": is_label_hidden.then_some(label),
                    class: "ui-input-control min-w-[8ch] flex-1 py-0.5",
                    oncompositionstart: move |event| live.start(&event),
                    oncompositionend: move |_| live.end(),
                    onfocus: move |_| {
                        if has_entries_on_focus {
                            open.set(true);
                            let text = query.peek().clone();
                            ask(text);
                        }
                    },
                    onblur: move |_| close(),
                    oninput: on_input,
                    onkeydown: on_input_key,
                }
            }
            Popover {
                anchor_ref: frame,
                is_open: visible,
                on_open_change: move |next: bool| {
                    if !next {
                        close();
                    }
                },
                padding: 1,
                role: PopoverRole::None,
                has_close_button: false,
                has_auto_focus: false,
                class: "min-w-[anchor-size(width)]",
                content: list,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(ids: &[&str]) -> Vec<SearchableItem> {
        ids.iter().map(|id| SearchableItem { id: (*id).to_owned(), label: id.to_uppercase(), element: None, auxiliary_data: () }).collect()
    }

    #[test]
    fn 이미_고른_것은_빼고_정한_수만_보인다() {
        let left = unchosen(&items(&["a", "b", "c", "d"]), &items(&["b"]), 2);
        assert_eq!(left.iter().map(|item| item.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        assert!(unchosen(&items(&["a"]), &items(&["a"]), 50).is_empty());
    }

    #[test]
    fn 화살표는_목록_끝에서_멈춘다() {
        assert_eq!(stepped_entry(0, true, 3), 1);
        assert_eq!(stepped_entry(2, true, 3), 2);
        assert_eq!(stepped_entry(0, false, 3), 0);
        assert_eq!(stepped_entry(0, true, 0), 0);
    }
}
