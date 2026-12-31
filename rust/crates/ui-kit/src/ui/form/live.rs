use dioxus::events::CompositionData;
use ui_base::NativeEvent;
use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlInputElement, HtmlTextAreaElement};

use crate::ui::hooks::{Rerender, use_rerender};

pub fn is_ime_key(event: &KeyboardEvent) -> bool {
    event.is_composing() || event.native().and_then(|native| native.dyn_into::<web_sys::KeyboardEvent>().ok()).is_some_and(|native| native.key_code() == 229)
}

fn dom_value(node: &web_sys::Element) -> Option<String> {
    node.dyn_ref::<HtmlInputElement>().map(HtmlInputElement::value).or_else(|| node.dyn_ref::<HtmlTextAreaElement>().map(HtmlTextAreaElement::value))
}

#[derive(Clone, Copy)]
pub struct LiveText {
    composing: CopyValue<Option<String>>,
    rerender: Rerender,
}

impl LiveText {
    pub fn start(mut self, event: &Event<CompositionData>) {
        self.composing.set(event.native_target().as_ref().and_then(dom_value));
    }

    pub fn typed(mut self, text: &str) {
        if self.composing.peek().is_some() {
            self.composing.set(Some(text.to_owned()));
        } else {
            self.rerender.now();
        }
    }

    pub fn end(mut self) {
        self.composing.set(None);
        self.rerender.now();
    }

    pub fn shown(&self, value: &str) -> String {
        self.composing.peek().clone().unwrap_or_else(|| value.to_owned())
    }
}

pub fn use_live_text() -> LiveText {
    let composing = use_hook(|| CopyValue::new(None));
    LiveText { composing, rerender: use_rerender() }
}

/// The browser keeps a run of typing in a text area as one undo step until the default value is written, which React does after every change.
pub fn use_undo_steps(area: ElementRef, value: &str) {
    use_layout(value.to_owned(), {
        let value = value.to_owned();
        move || {
            let area = area.get().and_then(|node| node.dyn_into::<HtmlTextAreaElement>().ok());
            if let Some(area) = area.filter(|area| area.default_value().is_ok_and(|now| now != value)) {
                let _ = area.set_default_value(&value);
            }
        }
    });
}

pub fn use_checked(input: ElementRef, checked: bool) -> Rerender {
    use_after_every_render(move || {
        let Some(input) = input.get().and_then(|node| node.dyn_into::<HtmlInputElement>().ok()) else { return };
        if input.checked() != checked {
            input.set_checked(checked);
        }
    });
    use_rerender()
}
