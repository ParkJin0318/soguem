use std::rc::Rc;

use ui_base::prelude::*;
use wasm_bindgen::JsValue;
use web_sys::HtmlElement;

use crate::device::write_clipboard;

mod inline;
mod parse;
mod sanitize;

const COPY_ICON: &str = r#"<svg class="icon copy-glyph" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/></svg>"#;
const CHECK_ICON: &str = r#"<svg class="icon check-glyph" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M20 6 9 17l-5-5"/></svg>"#;
const CODE: &str = "<pre><code";

fn code_language(rest: &str) -> Option<(Option<&str>, &str)> {
    if let Some(rest) = rest.strip_prefix('>') {
        return Some((None, rest));
    }
    let (language, rest) = rest.strip_prefix(" class=\"language-")?.split_once("\">")?;
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '+' | '#' | '.' | '-');
    (!language.is_empty() && language.chars().all(is_plain)).then_some((Some(language), rest))
}

fn decorate(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(at) = rest.find(CODE) {
        out.push_str(&rest[..at]);
        rest = &rest[at + CODE.len()..];
        let Some((language, after)) = code_language(rest) else {
            out.push_str(CODE);
            continue;
        };
        let name = language.unwrap_or_default();
        let label = t!("Copy code");
        out.push_str(&format!(
            "<div class=\"code-block\"><div class=\"code-head\"><span class=\"code-lang\">{name}</span><button type=\"button\" class=\"code-copy\" aria-label=\"{label}\">{COPY_ICON}{CHECK_ICON}</button></div>{CODE}"
        ));
        if let Some(language) = language {
            out.push_str(&format!(" class=\"language-{language}\""));
        }
        out.push('>');
        rest = after;
    }
    out.push_str(rest);
    out.replace("</code></pre>", "</code></pre></div>").replace("<table>", "<div class=\"table-wrap\"><table>").replace("</table>", "</table></div>")
}

pub fn rendered_markdown(text: &str, is_taken: &dyn Fn(&str) -> bool) -> String {
    decorate(&sanitize::sanitize(&parse::parse(text), is_taken))
}

fn is_property_name(name: &str) -> bool {
    let document = document();
    let has = |target: &JsValue| js_sys::Reflect::has(target, &JsValue::from_str(name)).unwrap_or(false);
    has(&document) || document.create_element("form").is_ok_and(|form| has(&form))
}

async fn copy(button: HtmlElement, copying: impl Future<Output = Result<(), JsValue>>) {
    if copying.await.is_err() {
        return;
    }
    let _ = button.set_attribute("data-copied", "true");
    let _ = button.set_attribute("aria-label", &t!("Copied"));
    sleep(1_600).await;
    let _ = button.remove_attribute("data-copied");
    let _ = button.set_attribute("aria-label", &t!("Copy code"));
}

fn copy_clicked(event: Event<MouseData>) {
    let Some(button) = event.native_target().and_then(|target| target.closest_html(".code-copy")) else { return };
    let Some(code) = button.closest_html(".code-block").and_then(|block| block.query_html("pre")) else { return };
    wasm_bindgen_futures::spawn_local(copy(button, write_clipboard(&code.text_content().unwrap_or_default())));
}

#[component]
pub fn Markdown(#[props(into)] text: String, #[props(default, into)] class_name: String) -> Element {
    let html = use_memo(use_reactive!(|text| Rc::new(rendered_markdown(&text, &is_property_name))));
    rsx! {
        div { class: "markdown {class_name}", onclick: copy_clicked, dangerous_inner_html: "{html}" }
    }
}
