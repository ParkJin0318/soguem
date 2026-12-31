use std::panic;

use js_sys::{Function, Reflect};
use ui_base::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Element, HtmlDialogElement};

const NOTICE_ID: &str = "soguem-crash";

struct Texts {
    title: String,
    description: String,
    close: String,
    reload: String,
}

fn add(parent: &Element, tag: &str, class: &str, text: &str) -> std::result::Result<Element, JsValue> {
    let child = document().create_element(tag)?;
    child.set_class_name(class);
    child.set_text_content(Some(text));
    parent.append_child(&child)?;
    Ok(child)
}

fn show_notice(texts: &Texts) -> std::result::Result<(), JsValue> {
    let document = document();
    let Some(body) = document.body().filter(|_| document.get_element_by_id(NOTICE_ID).is_none()) else { return Ok(()) };
    let dialog: HtmlDialogElement = document.create_element("dialog")?.dyn_into()?;
    dialog.set_id(NOTICE_ID);
    dialog.set_class_name("ui-modal fixed inset-0 m-auto h-fit flex-col overflow-auto text-ink outline-none open:flex");
    dialog.set_attribute("style", "width: min(400px, calc(100vw - 32px)); max-height: calc(100dvh - 16px); word-break: keep-all")?;
    dialog.set_attribute("role", "alertdialog")?;
    dialog.set_attribute("aria-label", &texts.title)?;
    let content = add(&dialog, "div", "flex flex-col gap-2 p-5", "")?;
    add(&content, "h2", "text-section font-semibold text-ink", &texts.title)?;
    add(&content, "div", "text-body text-ink-secondary", &texts.description)?;
    let actions = add(&content, "form", "mt-3 flex justify-end gap-2", "")?;
    actions.set_attribute("method", "dialog")?;
    add(&actions, "button", "ui-button", &texts.close)?;
    let button = add(&actions, "button", "ui-button ui-button-primary", &texts.reload)?;
    button.set_attribute("type", "button")?;
    button.set_attribute("autofocus", "")?;
    let location = window().location();
    let reload: Function = Reflect::get(&location, &"reload".into())?.dyn_into()?;
    button.add_event_listener_with_callback("click", &reload.bind0(&location))?;
    body.append_child(&dialog)?;
    dialog.show_modal()
}

pub fn offer_reload_on_panic() {
    let texts = Texts {
        title: t!("This window ran into an error"),
        description: t!("It may not respond anymore. Reload to go back to the screen you were on."),
        close: t!("Close"),
        reload: t!("Reload"),
    };
    let report = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        report(info);
        if let Err(error) = show_notice(&texts) {
            web_sys::console::error_1(&error);
        }
    }));
}
