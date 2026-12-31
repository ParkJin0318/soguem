use std::cell::Cell;
use std::rc::Rc;

use ui_base::icons::{Check, X};
use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{FocusOptions, HtmlDialogElement, HtmlElement};

use super::icons::{Glyph, Icon};
use crate::hooks::{PresenceState, used_keyboard_last};

const EXIT_MS: u32 = 200;
const FIRST_FIELD: &str = ".sheet-body :is(button, input, textarea, select, a[href])";

#[derive(Clone, Copy)]
struct SheetClose(EventHandler<()>);

pub fn use_sheet_close() -> EventHandler<()> {
    let nothing = use_callback(|()| {});
    use_hook(|| try_consume_context::<SheetClose>().map_or(nothing, |close| close.0))
}

fn focus_quietly(element: &HtmlElement) {
    let options = FocusOptions::new();
    options.set_prevent_scroll(true);
    let _ = element.focus_with_options(&options);
}

fn first_focus(dialog: &HtmlDialogElement) -> Option<HtmlElement> {
    let marked = dialog.query_html("[data-autofocus]");
    if used_keyboard_last() || marked.as_ref().is_some_and(|marked| marked.tag_name() == "INPUT") {
        marked.or_else(|| dialog.query_html(FIRST_FIELD))
    } else {
        dialog.query_html(".sheet-panel")
    }
}

#[component]
pub fn Sheet(title: String, on_close: EventHandler<()>, actions: Option<Element>, children: Element) -> Element {
    let dialog = use_element();
    let trigger = use_hook(active_element);
    let title_id = use_id();
    let mut state = use_signal(|| PresenceState::Opening);

    let close = use_callback(move |()| {
        if *state.peek() == PresenceState::Closing {
            return;
        }
        state.set(PresenceState::Closing);
        after(EXIT_MS, move || on_close.call(()));
    });
    use_context_provider(|| SheetClose(close));

    use_mount(move || {
        let node: HtmlDialogElement = dialog.get()?.dyn_into().ok()?;
        if !node.open() {
            let _ = node.show_modal();
        }
        if let Some(first) = first_focus(&node) {
            focus_quietly(&first);
        }
        let own = node.clone();
        let cancelled = listen(&node, "cancel", ListenerOptions::default(), move |event| {
            if event.target().is_some_and(|target| target == ****own) {
                event.prevent_default();
                close.call(());
            }
        });
        let opening = Rc::new(Cell::new(None::<Frame>));
        let inner = opening.clone();
        opening.set(Some(frame(move || {
            inner.set(Some(frame(move || {
                if *state.peek() == PresenceState::Opening {
                    state.set(PresenceState::Open);
                }
            })));
        })));
        Some(move || {
            if let Some(frame) = opening.take() {
                frame.cancel();
            }
            cancelled.detach();
            wasm_bindgen_futures::spawn_local(async move {
                if node.open() {
                    node.close();
                }
                if let Some(trigger) = trigger.filter(|trigger| trigger.is_connected()) {
                    focus_quietly(&trigger);
                }
            });
        })
    });

    rsx! {
        dialog {
            onmounted: dialog.mount(),
            class: "sheet",
            "data-state": state().as_str(),
            "aria-labelledby": "{title_id}",
            onclick: move |event| {
                if event.native_target().is_some_and(|target| dialog.element().is_some_and(|own| own == target)) {
                    close.call(());
                }
            },
            div { class: "sheet-panel", tabindex: "-1",
                div { class: "sheet-grabber", "aria-hidden": "true" }
                header { class: "sheet-head",
                    h2 { id: "{title_id}", class: "sheet-title", "{title}" }
                    button { r#type: "button", class: "icon-btn sheet-close", onclick: move |_| close.call(()), "aria-label": t!("Close"), Icon { icon: Glyph(X) } }
                }
                div { class: "sheet-body", {children} }
                if let Some(actions) = actions {
                    div { class: "sheet-actions", {actions} }
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct ChoiceOption {
    pub value: String,
    pub label: String,
    pub detail: Option<String>,
    pub icon: Option<LucideIcon>,
}

impl PartialEq for ChoiceOption {
    fn eq(&self, other: &Self) -> bool {
        let drawn = |option: &Self| option.icon.map(|icon| icon as usize);
        self.value == other.value && self.label == other.label && self.detail == other.detail && drawn(self) == drawn(other)
    }
}

#[component]
pub fn ChoiceSheet(
    title: String,
    options: Vec<ChoiceOption>,
    value: Option<String>,
    on_choose: EventHandler<String>,
    on_close: EventHandler<()>,
    note: Option<String>,
) -> Element {
    rsx! {
        Sheet { title, on_close,
            if let Some(note) = note {
                p { class: "sheet-note", "{note}" }
            }
            ChoiceRows { options, value, on_choose }
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct ChoiceGroup {
    pub key: String,
    pub title: Option<String>,
    pub options: Vec<ChoiceOption>,
    pub value: Option<String>,
    pub on_choose: EventHandler<String>,
}

#[component]
pub fn GroupedChoiceSheet(title: String, groups: Vec<ChoiceGroup>, on_close: EventHandler<()>, note: Option<String>) -> Element {
    let titled = groups.len() > 1;
    rsx! {
        Sheet { title, on_close,
            if let Some(note) = note {
                p { class: "sheet-note", "{note}" }
            }
            for ChoiceGroup { key , title , options , value , on_choose } in groups {
                section { key: "{key}", class: "choice-group", "aria-label": title.clone(),
                    if let Some(title) = title.as_ref().filter(|_| titled) {
                        h3 { class: "choice-group-title", "{title}" }
                    }
                    ChoiceRows { options, value, on_choose }
                }
            }
        }
    }
}

#[component]
fn ChoiceRows(options: Vec<ChoiceOption>, value: Option<String>, on_choose: EventHandler<String>) -> Element {
    let close = use_sheet_close();
    rsx! {
        div { class: "group",
            for option in options {
                ChoiceRow { key: "{option.value}", selected: value.as_ref() == Some(&option.value), option, on_choose, close }
            }
        }
    }
}

#[component]
fn ChoiceRow(option: ChoiceOption, selected: bool, on_choose: EventHandler<String>, close: EventHandler<()>) -> Element {
    let ChoiceOption { value, label, detail, icon } = option;
    let tone = if selected { "selected" } else { "" };
    rsx! {
        button {
            r#type: "button",
            class: "group-row choice {tone}",
            "aria-current": selected.then_some("true"),
            "data-autofocus": selected.then_some(""),
            onclick: move |_| {
                on_choose.call(value.clone());
                close.call(());
            },
            span { class: "row-check",
                if selected {
                    Icon { icon: Glyph(Check), class_name: "bold" }
                }
            }
            if let Some(icon) = icon {
                span { class: "row-tile", Icon { icon } }
            }
            span { class: "row-text",
                span { class: "row-title", "{label}" }
                if let Some(detail) = detail {
                    span { class: "row-sub", "{detail}" }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConfirmTone {
    #[default]
    Primary,
    Danger,
}

impl ConfirmTone {
    pub(super) fn button_class(self) -> &'static str {
        match self {
            ConfirmTone::Primary => "btn btn-primary",
            ConfirmTone::Danger => "btn btn-danger",
        }
    }
}

#[component]
pub fn ConfirmSheet(
    title: String,
    body: Element,
    confirm_label: String,
    on_confirm: EventHandler<()>,
    on_close: EventHandler<()>,
    #[props(default)] tone: ConfirmTone,
) -> Element {
    rsx! {
        Sheet { title, on_close, actions: rsx! { ConfirmActions { confirm_label, on_confirm, tone } },
            div { class: "sheet-prose", {body} }
        }
    }
}

#[component]
fn ConfirmActions(confirm_label: String, on_confirm: EventHandler<()>, tone: ConfirmTone) -> Element {
    let close = use_sheet_close();
    rsx! {
        button { r#type: "button", class: "btn btn-secondary", onclick: move |_| close.call(()), "data-autofocus": "", {t!("Cancel")} }
        button {
            r#type: "button",
            class: tone.button_class(),
            onclick: move |_| {
                on_confirm.call(());
                close.call(());
            },
            "{confirm_label}"
        }
    }
}
