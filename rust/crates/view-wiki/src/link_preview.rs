use std::collections::HashMap;

use futures::FutureExt;
use futures::future::{LocalBoxFuture, Shared};
use shared_content::wiki::{WIKI_HREF_PREFIX, rendered_url_string};
use shared_protocol::WikiPageRef;
use ui_base::prelude::*;
use ui_kit::ui::{Alignment, HoverCard, HoverCardOptions, Placement, Skeleton, Text, TextColor, TextType, TextWeight, use_hover_card};
use ui_kit::{FramePreview, FramePreviewReply};
use wasm_bindgen::JsCast;
use web_sys::{Element as DomElement, EventTarget, HtmlElement, PointerEvent as NativePointerEvent};

const PREVIEW_FETCH_MS: u32 = 150;
const PREVIEW_SHOW_MS: u32 = 500;
const PREVIEW_HIDE_MS: u32 = 300;

type Requests = HashMap<String, Shared<LocalBoxFuture<'static, Option<FramePreview>>>>;

#[derive(Clone)]
struct Shown {
    anchor: HtmlElement,
    href: String,
    value: FramePreview,
    serial: u32,
}

#[component]
fn PreviewBody(title: String, path: Option<String>, summary: Option<String>, #[props(default = false)] pending: bool, error: Option<String>) -> Element {
    rsx! {
        div { class: "wiki-preview",
            Text { r#as: "div", r#type: TextType::Body, weight: TextWeight::Semibold, max_lines: 2, "{title}" }
            if let Some(path) = path {
                Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "wiki-aside-path", "{path}" }
            }
            if pending {
                div { class: "wiki-preview-lines",
                    Skeleton { width: "100%", height: 12, index: 0 }
                    Skeleton { width: "72%", height: 12, index: 1 }
                }
            } else if let Some(error) = error {
                Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, "{error}" }
            } else if let Some(summary) = summary {
                Text { r#as: "div", r#type: TextType::Body, color: TextColor::Secondary, max_lines: 5, "{summary}" }
            }
        }
    }
}

#[component]
pub fn LinkPreview(page: WikiPageRef, preview_of: Callback<String, FramePreviewReply>, children: Element) -> Element {
    let mut state = use_signal(|| None::<Result<FramePreview, String>>);
    let mut asked = use_hook(|| CopyValue::new(false));
    let on_open_change = use_callback({
        let page = page.clone();
        move |open: bool| {
            if !open || asked.replace(true) {
                return;
            }
            let page = page.clone();
            let reply = preview_of.call(format!("#{}", rendered_url_string(&page.id, None)));
            spawn(async move {
                let value = reply.await.map(|value| value.unwrap_or(FramePreview { title: page.title, path: Some(page.id), summary: None }));
                state.set(Some(value.map_err(error_message)));
            });
        }
    });
    let WikiPageRef { id, title } = page;
    let label = t!("Preview of {title}", title = title.clone());
    let (value, error, pending) = match state() {
        None => (None, None, true),
        Some(Ok(value)) => (Some(value), None, false),
        Some(Err(error)) => (None, Some(error), false),
    };
    let value = value.unwrap_or(FramePreview { title, path: None, summary: None });
    let content = rsx! {
        PreviewBody { title: value.title, path: value.path.unwrap_or(id), summary: value.summary, pending, error }
    };
    rsx! {
        HoverCard {
            placement: Placement::Start,
            alignment: Alignment::Start,
            delay: i64::from(PREVIEW_SHOW_MS),
            hide_delay: i64::from(PREVIEW_HIDE_MS),
            on_open_change,
            label,
            content,
            {children}
        }
    }
}

fn link_of(container: &HtmlElement, target: Option<EventTarget>) -> Option<HtmlElement> {
    let anchor = target?.dyn_into::<DomElement>().ok()?.closest_html("a[href]")?;
    let ours = container.contains(Some(&anchor)) && anchor.get_attribute("href").is_some_and(|href| href.starts_with(WIKI_HREF_PREFIX));
    ours.then_some(anchor)
}

fn now() -> f64 {
    window().performance().map(|performance| performance.now()).unwrap_or_default()
}

#[component]
pub fn MarkdownLinkPreview(container: ElementRef, page_id: String, preview_of: Callback<String, FramePreviewReply>, on_open: EventHandler<String>) -> Element {
    let mut shown = use_signal(|| None::<Shown>);
    let mut anchored = use_hook(|| CopyValue::new(None::<HtmlElement>));
    let mut over_card = use_hook(|| CopyValue::new(false));
    let pointing = use_hook(|| CopyValue::new(0_u32));
    let mut requests = use_hook(|| CopyValue::new(Requests::new()));
    let (fetch, show, hide) = (use_timer(), use_timer(), use_timer());

    let advance = move || {
        let mut pointing = pointing;
        pointing += 1;
        *pointing.peek()
    };
    let mut dismiss = move || {
        if shown.peek().is_some() {
            shown.set(None);
        }
    };
    let schedule_hide = move || {
        hide.set(PREVIEW_HIDE_MS, move || {
            if !*over_card.peek() {
                dismiss();
            }
        });
    };

    use_layout(page_id, move || {
        requests.write().clear();
        dismiss();
        let root = container.get()?;
        let over = listen(&root, "pointerover", ListenerOptions::default(), {
            let root = root.clone();
            move |event| {
                let Some(anchor) = link_of(&root, event.target()) else { return };
                hide.clear();
                if anchored.peek().as_ref() == Some(&anchor) {
                    return;
                }
                let href = anchor.get_attribute("href").unwrap_or_default();
                let mine = advance();
                fetch.clear();
                show.clear();
                let started = now();
                fetch.set(PREVIEW_FETCH_MS, move || {
                    let request = requests
                        .write()
                        .entry(href.clone())
                        .or_insert_with(|| preview_of.call(href.clone()).map(|reply| reply.ok().flatten()).boxed_local().shared())
                        .clone();
                    spawn(async move {
                        let Some(value) = request.await else { return };
                        if *pointing.peek() != mine {
                            return;
                        }
                        let wait = (f64::from(PREVIEW_SHOW_MS) - (now() - started)).max(0.0);
                        show.set(wait as u32, move || {
                            if *pointing.peek() == mine {
                                anchored.set(Some(anchor.clone()));
                                shown.set(Some(Shown { anchor, href, value, serial: mine }));
                            }
                        });
                    });
                });
            }
        });
        let out = listen(&root, "pointerout", ListenerOptions::default(), {
            let root = root.clone();
            move |event| {
                let Some(anchor) = link_of(&root, event.target()) else { return };
                let next = event.dyn_ref::<NativePointerEvent>().and_then(|event| event.related_target());
                if link_of(&root, next).as_ref() == Some(&anchor) {
                    return;
                }
                advance();
                fetch.clear();
                show.clear();
                schedule_hide();
            }
        });
        Some(move || {
            drop((over, out));
            fetch.clear();
            show.clear();
            hide.clear();
        })
    });

    let current = shown();
    let card = use_hover_card(HoverCardOptions {
        placement: Placement::Below,
        alignment: Alignment::Start,
        is_open: Some(current.is_some()),
        label: Some(match &current {
            None => t!("Link preview"),
            Some(shown) => t!("Preview of {title}", title = shown.value.title.clone()),
        }),
        ..HoverCardOptions::default()
    });
    let position = card.position_ref;
    use_layout(current.as_ref().map(|shown| shown.serial), {
        let anchor = current.as_ref().map(|shown| shown.anchor.clone());
        move || {
            if anchor.is_none() {
                anchored.set(None);
            }
            position.set(anchor);
        }
    });

    let body = current.map(|Shown { href, value: FramePreview { title, path, summary }, .. }| {
        rsx! {
            button {
                r#type: "button",
                class: "wiki-preview-card",
                onpointerenter: move |_| {
                    over_card.set(true);
                    hide.clear();
                },
                onpointerleave: move |_| {
                    over_card.set(false);
                    schedule_hide();
                },
                onclick: move |_| {
                    over_card.set(false);
                    shown.set(None);
                    on_open.call(href.clone());
                },
                PreviewBody { title, path, summary }
            }
        }
    });
    card.render_hover_card(body, None)
}
