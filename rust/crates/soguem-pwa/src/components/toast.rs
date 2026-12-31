use std::cell::RefCell;
use std::rc::Rc;

use ui_base::icons::{CircleAlert, X};
use ui_base::prelude::*;

use super::icons::{Glyph, Icon};
use crate::hooks::use_presence;
use crate::push::JsFailure;

const SHOW_MS: u32 = 3_200;
const HOVER_CHECK_MS: u32 = 800;

#[derive(Clone)]
pub struct ToastAction {
    pub label: String,
    pub run: Rc<dyn Fn()>,
}

#[derive(Clone, Default)]
pub struct ToastOptions {
    pub error: bool,
    pub action: Option<ToastAction>,
}

impl ToastOptions {
    pub fn error() -> Self {
        ToastOptions { error: true, action: None }
    }

    pub fn action(label: impl Into<String>, run: impl Fn() + 'static) -> Self {
        ToastOptions { error: false, action: Some(ToastAction { label: label.into(), run: Rc::new(run) }) }
    }

    fn is_sticky(&self) -> bool {
        self.error || self.action.is_some()
    }
}

#[derive(Clone)]
struct Toast {
    serial: u64,
    text: String,
    options: ToastOptions,
}

impl PartialEq for Toast {
    fn eq(&self, other: &Self) -> bool {
        self.serial == other.serial
    }
}

thread_local! {
    static CURRENT: RefCell<(u64, Option<Toast>)> = const { RefCell::new((0, None)) };
    static CHANGES: Rc<Listeners<()>> = Rc::default();
}

fn notify() {
    CHANGES.with(Rc::clone).emit(&());
}

pub fn toast(text: impl Into<String>) {
    toast_with(text, ToastOptions::default());
}

pub fn toast_with(text: impl Into<String>, options: ToastOptions) {
    let text = text.into();
    let replaced = CURRENT.with_borrow_mut(|(serial, current)| {
        *serial += 1;
        current.replace(Toast { serial: *serial, text, options })
    });
    drop(replaced);
    notify();
}

pub fn error_text(error: &jskit::Error, fallback: String) -> String {
    let is_type_error = error.find::<JsFailure>().is_some_and(|failure| failure.name == "TypeError");
    let message = if is_type_error { String::new() } else { error.message() };
    match jskit::text::trim(&message) {
        "" => fallback,
        reason => reason.to_owned(),
    }
}

pub fn toast_error(error: &jskit::Error, fallback: impl Into<String>) {
    toast_with(error_text(error, fallback.into()), ToastOptions::error());
}

fn dismiss(serial: u64) {
    let dismissed = CURRENT.with_borrow_mut(|(_, current)| current.take_if(|toast| toast.serial == serial));
    if dismissed.is_some() {
        notify();
    }
}

fn expire(timer: Timer, ms: u32, hovering: CopyValue<bool>, serial: u64) {
    timer.set(ms, move || {
        if *hovering.peek() {
            expire(timer, HOVER_CHECK_MS, hovering, serial);
        } else {
            dismiss(serial);
        }
    });
}

#[component]
pub fn ToastHost() -> Element {
    let live =
        use_external_store(|changed: Notify| CHANGES.with(|changes| changes.add(move |()| changed())), || CURRENT.with_borrow(|(_, current)| current.clone()));
    let live = live();
    let presence = use_presence(live.is_some(), 150);
    let mut last = use_hook(|| CopyValue::new(None::<Toast>));
    let mut hovering = use_hook(|| CopyValue::new(false));
    let timer = use_timer();
    if live.is_some() {
        last.set(live.clone());
    }
    let shown = last.cloned().filter(|_| presence.mounted);

    let passing = live.as_ref().filter(|toast| !toast.options.is_sticky()).map(|toast| toast.serial);
    use_layout(live.as_ref().map(|toast| toast.serial), move || {
        timer.clear();
        if let Some(serial) = passing {
            expire(timer, SHOW_MS, hovering, serial);
        }
    });

    let said = |error: bool| live.as_ref().filter(|toast| toast.options.error == error).map(|toast| toast.text.clone()).unwrap_or_default();
    let (status, alert) = (said(false), said(true));
    let state = presence.state.as_str();
    rsx! {
        div { class: "toast-region chrome",
            div { class: "sr-only", role: "status", "{status}" }
            div { class: "sr-only", role: "alert", "{alert}" }
            for Toast { serial , text , options } in shown {
                div {
                    key: "{serial}",
                    class: if options.error { "toast error" } else { "toast " },
                    "data-state": state,
                    onpointerenter: move |_| hovering.set(true),
                    onpointerleave: move |_| hovering.set(false),
                    onfocusin: move |_| hovering.set(true),
                    onfocusout: move |_| hovering.set(false),
                    if options.error {
                        Icon { icon: Glyph(CircleAlert), class_name: "toast-icon" }
                    }
                    span { class: "toast-text", "{text}" }
                    if let Some(ToastAction { label, run }) = options.action.clone() {
                        button {
                            r#type: "button",
                            class: "toast-action",
                            onclick: move |_| {
                                run();
                                dismiss(serial);
                            },
                            "{label}"
                        }
                    }
                    if options.is_sticky() {
                        button { r#type: "button", class: "icon-btn toast-close", onclick: move |_| dismiss(serial), "aria-label": t!("Dismiss notification"),
                            Icon { icon: Glyph(X) }
                        }
                    }
                }
            }
        }
    }
}
