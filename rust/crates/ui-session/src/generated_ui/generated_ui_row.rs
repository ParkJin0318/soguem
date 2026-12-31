use std::rc::Rc;

use shared_protocol::ComposerInjection;
use shared_session::{FRAME_DEFAULT_HEIGHT, GeneratedUIContent, ToolCall, ToolCallState, generated_ui_content, open_link_url, send_prompt_text};
use ui_base::prelude::*;
use ui_kit::icons::{Download, TriangleAlert};
use ui_kit::{Button, ButtonVariant, CopyButton, Dialog, IconButton, Size, Spinner};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Blob, BlobPropertyBag, HtmlAnchorElement, HtmlIFrameElement, MessageEvent, Url};

use super::frame_document::{ExportDocumentInput, export_document};
use super::frame_driver::{FrameDriver, FrameEvent};
use super::theme::frame_theme;
use crate::composer_state::composer_state;
use crate::session_image::use_image_session;

const PREVIEW_INTERVAL_MS: u32 = 120;
const REVOKE_AFTER_MS: u32 = 10_000;

fn frame_url() -> String {
    let base = document().base_uri().ok().flatten().unwrap_or_default();
    Url::new_with_base("genui-frame.html", &base).map(|url| url.href()).unwrap_or_else(|_| "genui-frame.html".to_owned())
}

fn frame_window(frame: ElementRef) -> Option<web_sys::Window> {
    frame.element()?.dyn_into::<HtmlIFrameElement>().ok()?.content_window()
}

fn milestone(content: &GeneratedUIContent) -> String {
    let (functions, expressions) = (content.js_functions_complete, content.js_expressions.len());
    format!("{}|{}|{functions}|{expressions}|{}", content.css_complete, content.html_complete, content.generating)
}

fn message_data(data: &JsValue) -> Option<Value> {
    serde_json::from_str(&js_sys::JSON::stringify(data).ok()?.as_string()?).ok()
}

fn download(html: &str) -> Option<()> {
    let options = BlobPropertyBag::new();
    options.set_type("text/html");
    let blob = Blob::new_with_str_sequence_and_options(&js_sys::Array::of1(&html.into()), &options).ok()?;
    let url = Url::create_object_url_with_blob(&blob).ok()?;
    let anchor: HtmlAnchorElement = document().create_element("a").ok()?.dyn_into().ok()?;
    anchor.set_href(&url);
    anchor.set_download("generated-ui.html");
    anchor.click();
    ScopeHandle::root().run(|| {
        after(REVOKE_AFTER_MS, move || {
            let _ = Url::revoke_object_url(&url);
        });
    });
    Some(())
}

#[derive(Clone, PartialEq)]
struct LinkRequest {
    id: String,
    url: String,
}

fn put<T: PartialEq + 'static>(mut signal: Signal<T>, value: T) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

#[component]
pub fn GeneratedUIRow(call: Rc<ToolCall>) -> Element {
    let content = use_memo(use_reactive!(|call| Rc::new(generated_ui_content(&call))))();
    let theme_css = use_external_store(|changed: Notify| frame_theme::subscribe(move || changed()), frame_theme::snapshot)();
    let session_id = use_image_session();

    let frame = use_element();
    let mut driver = use_hook(|| CopyValue::new(None::<Rc<FrameDriver>>));
    let mut latest = use_hook(|| CopyValue::new((content.clone(), theme_css.clone())));
    let mut sent_milestone = use_hook(|| CopyValue::new(String::new()));
    let mut waiting = use_hook(|| CopyValue::new(false));
    let height = use_signal(|| None::<i64>);
    let settled = use_signal(|| false);
    let error = use_signal(|| None::<String>);
    let mut link = use_signal(|| None::<LinkRequest>);
    let timer = use_timer();
    latest.set((content.clone(), theme_css.clone()));

    let shows_frame = content.css_complete && (!content.html.is_empty() || content.html_complete);
    let failed = call.state == ToolCallState::Failed;

    use_layout(shows_frame, move || {
        if !shows_frame {
            return None;
        }
        driver.set(Some(FrameDriver::new(move |message| {
            if let (Some(target), Ok(message)) = (frame_window(frame), js_sys::JSON::parse(&message.to_string())) {
                let _ = target.post_message(&message, "*");
            }
        })));
        Some(move || driver.set(None))
    });

    use_listener(Target::Window, "message", false, move |event| {
        let Some(driver) = driver.peek().clone() else { return };
        let Some(event) = event.dyn_ref::<MessageEvent>() else { return };
        let from_frame =
            event.source().zip(frame_window(frame)).is_some_and(|(source, target)| *AsRef::<JsValue>::as_ref(&source) == *AsRef::<JsValue>::as_ref(&target));
        if !from_frame {
            return;
        }
        let received = message_data(&event.data()).and_then(|data| driver.receive(&data));
        put(settled, driver.is_settled());
        let (id, name, args) = match received {
            None => return,
            Some(FrameEvent::Resize { height: next }) => return put(height, Some(next)),
            Some(FrameEvent::Error { message }) => return put(error, Some(message)),
            Some(FrameEvent::Call { id, name, args }) => (id, name, args),
        };
        match name.as_str() {
            "sendPrompt" => {
                let result = match (send_prompt_text(&args), session_id.as_deref()) {
                    (None, _) => Err(t!("text must be 1 to 4,000 characters.")),
                    (_, None) => Err(t!("This conversation is read-only, so nothing can be sent.")),
                    (Some(draft), Some(session)) => {
                        composer_state(session).inject(ComposerInjection { draft, ..Default::default() });
                        Ok(json!({ "ok": true, "drafted": true }))
                    }
                };
                driver.reply(&id, result);
            }
            "openLink" => match open_link_url(&args) {
                None => driver.reply(&id, Err(t!("Only https addresses can be opened."))),
                Some(_) if link.peek().is_some() => driver.reply(&id, Err(t!("Another link confirmation is already open."))),
                Some(url) => link.set(Some(LinkRequest { id, url })),
            },
            _ => driver.reply(&id, Err(t!("The host has no such function: {name}", name = name))),
        }
    });

    use_layout((content.clone(), theme_css.clone(), shows_frame), move || {
        if !shows_frame {
            return;
        }
        let mut flush = move || {
            waiting.set(false);
            let Some(driver) = driver.peek().clone() else { return };
            let (content, theme_css) = latest.peek().clone();
            sent_milestone.set(milestone(&content));
            driver.update(content, theme_css);
            put(settled, driver.is_settled());
        };
        let (content, _) = latest.peek().clone();
        if milestone(&content) != *sent_milestone.peek() || !content.generating {
            timer.clear();
            flush();
        } else if !*waiting.peek() {
            waiting.set(true);
            timer.set(PREVIEW_INTERVAL_MS, flush);
        }
    });

    let answer_link = use_callback(move |opened: bool| {
        let Some(request) = link.take() else { return };
        let result = if opened {
            let _ = window().open_with_url_and_target_and_features(&request.url, "_blank", "noopener,noreferrer");
            Ok(json!({ "ok": true }))
        } else {
            Err(t!("The user didn't open the link."))
        };
        if let Some(driver) = driver.peek().as_ref() {
            driver.reply(&request.id, result);
        }
    });

    let exported = use_memo(use_reactive((&content, &theme_css), move |(content, theme_css)| {
        settled().then(|| {
            Rc::<str>::from(export_document(ExportDocumentInput {
                html: &content.html,
                css: &content.css,
                theme_css: &theme_css,
                js_functions: &content.js_functions,
                js_expressions: &content.js_expressions,
            }))
        })
    }))();
    let message = content.placeholder_messages.last().cloned().unwrap_or_else(|| t!("Building the view…"));
    let failure = call.result.clone().filter(|result| !result.is_empty()).unwrap_or_else(|| t!("Couldn't build the view."));
    let frame_height = height().or(content.initial_height).unwrap_or(FRAME_DEFAULT_HEIGHT);
    let address = link().map(|link| link.url).unwrap_or_default();
    rsx! {
        div { class: "ss-genui", "data-generating": content.generating.then_some("true"),
            if failed {
                div { class: "ss-genui-note", "data-tone": "danger",
                    TriangleAlert { size: 13 }
                    span { class: "selectable", "{failure}" }
                }
            }
            if !failed && content.generating {
                div { class: "ss-genui-status",
                    Spinner { size: 12 }
                    span { class: "truncate", "{message}" }
                }
            }
            if !failed && !shows_frame && !content.generating {
                div { class: "ss-genui-note", {t!("Nothing to draw.")} }
            }
            if shows_frame {
                div { class: "ss-genui-stage",
                    if let Some(exported) = exported {
                        div { class: "ss-genui-tools",
                            CopyButton { text: exported.to_string() }
                            IconButton {
                                label: t!("Save as HTML file"), size: Size::Sm,
                                on_click: move |_| {
                                    let _ = download(&exported);
                                },
                                Download { size: 13 }
                            }
                        }
                    }
                    iframe {
                        onmounted: frame.mount(), class: "ss-genui-frame", title: t!("Generated view"), src: frame_url(),
                        "sandbox": "allow-scripts", "allow": "", "referrerpolicy": "no-referrer",
                        style: "height: {frame_height}px;",
                    }
                }
            }
            if let Some(error) = error() {
                div { class: "ss-genui-note", "data-tone": "warning",
                    TriangleAlert { size: 13 }
                    span { class: "selectable truncate", {t!("View script error: {error}", error = error)} }
                }
            }
            Dialog {
                open: link().is_some(), on_close: move |()| answer_link.call(false), title: t!("Open this link?"),
                actions: rsx! {
                    Button { on_click: move |_| answer_link.call(false), {t!("Cancel")} }
                    Button { variant: ButtonVariant::Primary, on_click: move |_| answer_link.call(true), {t!("Open in browser")} }
                },
                div { class: "muted", {t!("The generated view wants to open this address. Check that it doesn't carry anything you don't want to send.")} }
                div { class: "ss-genui-link selectable", "{address}" }
            }
        }
    }
}
