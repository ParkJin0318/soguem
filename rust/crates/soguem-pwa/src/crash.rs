use std::panic;

use ui_base::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{HtmlDialogElement, HtmlElement};

const CRASH_ID: &str = "crash";
const PAGE_STYLE: &str = "position:fixed;inset:0;box-sizing:border-box;width:100%;height:100%;max-width:none;max-height:none;margin:0;border:0;\
     padding:24px;display:flex;flex-direction:column;align-items:center;justify-content:center;gap:16px;overflow:auto;\
     background:var(--color-app);color:var(--color-ink)";
const DETAIL_STYLE: &str = "max-width:100%;margin:0;overflow-wrap:anywhere;text-align:center;color:var(--color-ink-secondary)";

struct CrashText {
    title: String,
    reload: String,
}

fn element(tag: &str, class: &str, text: &str) -> Result<HtmlElement, JsValue> {
    let element: HtmlElement = document().create_element(tag)?.unchecked_into();
    element.set_class_name(class);
    element.set_text_content(Some(text));
    Ok(element)
}

fn native_reload() -> Result<js_sys::Function, JsValue> {
    let location = window().location();
    let reload: js_sys::Function = js_sys::Reflect::get(&location, &"reload".into())?.dyn_into()?;
    Ok(reload.bind0(&location))
}

fn show(text: &CrashText, detail: &str) -> Result<(), JsValue> {
    let document = document();
    let Some(body) = document.body().filter(|_| document.get_element_by_id(CRASH_ID).is_none()) else { return Ok(()) };
    let page: HtmlDialogElement = element("dialog", "", "")?.unchecked_into();
    page.set_id(CRASH_ID);
    page.set_attribute("role", "alertdialog")?;
    page.set_attribute("aria-label", &text.title)?;
    page.set_attribute("closedby", "none")?;
    page.set_attribute("style", PAGE_STYLE)?;
    let title = element("h1", "settings-title", &text.title)?;
    let note = element("p", "", detail)?;
    note.set_attribute("style", DETAIL_STYLE)?;
    let button = element("button", "btn btn-primary large", &text.reload)?;
    button.set_attribute("type", "button")?;
    button.add_event_listener_with_callback("click", &native_reload()?)?;
    page.append_with_node_3(&title, &note, &button)?;
    body.append_child(&page)?;
    page.show_modal()
}

pub fn offer_reload_after_panic() {
    let text = CrashText { title: t!("Script error"), reload: tc!("browser", "Reload") };
    let report = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        report(info);
        let detail = info.payload_as_str().unwrap_or_default();
        if let Err(error) = show(&text, detail) {
            web_sys::console::error_1(&error);
        }
    }));
}
