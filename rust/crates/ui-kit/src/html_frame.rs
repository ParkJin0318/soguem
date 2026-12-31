use std::collections::HashMap;
use std::rc::Rc;

use futures::FutureExt;
use futures::future::{LocalBoxFuture, Shared};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use ui_base::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{HtmlIFrameElement, HtmlInputElement, MessageEvent, MouseEventInit};

use crate::frame_contract::{
    FrameContent, FrameExternalLink, FrameFound, FrameHover, FrameKeyAction, FramePreviewTarget, FrameSize, HtmlFrameMessage, frame_content,
    frame_external_link, frame_found, frame_hover, frame_key, frame_layout, frame_navigation, frame_scroll, measured_at_pane, preview_place,
};
use crate::icons::{ChevronDown, ChevronUp, X};
use crate::kit::{Button, ButtonVariant, Dialog, IconButton, Size, TextField};
use crate::ui::hooks::use_latest;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FramePreview {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

pub type FramePreviewReply = LocalBoxFuture<'static, jskit::Result<Option<FramePreview>>>;

jskit::string_enum! {
    pub enum HistoryDirection { Back = "back", Forward = "forward" }
}

const FIND_DEBOUNCE_MS: u32 = 120;
const PREVIEW_FETCH_MS: u32 = 150;
const PREVIEW_SHOW_MS: f64 = 500.0;
const PREVIEW_HIDE_MS: u32 = 300;

#[derive(Clone, Copy, PartialEq)]
struct FrameActions {
    reveal: EventHandler<String>,
    open_find: EventHandler<()>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct HtmlFrameHandle(CopyValue<Option<FrameActions>>);

impl HtmlFrameHandle {
    fn actions(&self) -> Option<FrameActions> {
        self.0.try_peek().ok().and_then(|actions| *actions)
    }

    pub fn reveal(&self, anchor: impl Into<String>) {
        if let Some(actions) = self.actions() {
            actions.reveal.call(anchor.into());
        }
    }

    pub fn open_find(&self) {
        if let Some(actions) = self.actions() {
            actions.open_find.call(());
        }
    }
}

pub fn use_html_frame() -> HtmlFrameHandle {
    use_hook(|| HtmlFrameHandle(CopyValue::new(None)))
}

#[derive(Clone, Debug, Default, PartialEq)]
struct FindState {
    query: String,
    index: i64,
    result: Option<FrameFound>,
}

impl FindState {
    fn count(&self) -> i64 {
        self.result.map_or(0, |result| result.count)
    }

    fn position(&self) -> String {
        if self.query.is_empty() {
            return String::new();
        }
        match self.result {
            None => "…".to_owned(),
            Some(FrameFound { count: 0, .. }) => t!("No results"),
            Some(FrameFound { count, index, capped }) => format!("{} / {count}{}", index + 1, if capped { "+" } else { "" }),
        }
    }
}

#[derive(Clone, PartialEq)]
struct ShownPreview {
    target: FramePreviewTarget,
    value: FramePreview,
}

type Previews = HashMap<String, Shared<LocalBoxFuture<'static, Option<FramePreview>>>>;

fn frame_url() -> String {
    let base = document().base_uri().ok().flatten().unwrap_or_default();
    web_sys::Url::new_with_base("html-frame.html", &base).map(|url| url.href()).unwrap_or_else(|_| "html-frame.html".to_owned())
}

fn message_data(data: &JsValue) -> Option<Value> {
    let text = js_sys::JSON::stringify(data).ok()?.as_string()?;
    serde_json::from_str(&text).ok()
}

fn frame_message(r#type: HtmlFrameMessage, fields: &[(&str, JsValue)]) -> js_sys::Object {
    let message = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&message, &"type".into(), &r#type.as_str().into());
    for (name, value) in fields {
        let _ = js_sys::Reflect::set(&message, &(*name).into(), value);
    }
    message
}

fn now() -> f64 {
    window().performance().map(|performance| performance.now()).unwrap_or_default()
}

#[derive(Clone, PartialEq, Props)]
pub struct HtmlFrameProps {
    pub handle: Option<HtmlFrameHandle>,
    #[props(into)]
    pub html: Rc<str>,
    #[props(into)]
    pub title: String,
    #[props(default)]
    pub plain: bool,
    pub theme: Option<String>,
    pub fragment: Option<String>,
    pub scroll_y: Option<f64>,
    pub on_navigate: EventHandler<String>,
    pub preview: Option<Callback<String, FramePreviewReply>>,
    pub on_history: Option<EventHandler<HistoryDirection>>,
    pub on_scroll: Option<EventHandler<f64>>,
    pub on_section: Option<EventHandler<Option<String>>>,
}

#[derive(Clone, Copy, PartialEq)]
struct FrameTimers {
    fetch: Timer,
    show: Timer,
    hide: Timer,
    find: Timer,
}

#[derive(Clone, Copy, PartialEq)]
struct Frame {
    props: CopyValue<HtmlFrameProps>,
    element: ElementRef,
    find_input: ElementRef,
    pane: Signal<FrameSize>,
    content: Signal<Option<FrameContent>>,
    link: Signal<Option<FrameExternalLink>>,
    hover: Signal<Option<FrameHover>>,
    preview: Signal<Option<ShownPreview>>,
    find: Signal<Option<FindState>>,
    pointing: CopyValue<u64>,
    timers: FrameTimers,
    over_card: CopyValue<bool>,
    previews: CopyValue<Previews>,
    fragment: CopyValue<Option<String>>,
    scroll_y: CopyValue<Option<f64>>,
    last_y: CopyValue<f64>,
    loader_ready: CopyValue<bool>,
}

fn use_frame(props: &HtmlFrameProps) -> Frame {
    Frame {
        props: use_latest(props.clone()),
        element: use_element(),
        find_input: use_element(),
        pane: use_signal(FrameSize::default),
        content: use_signal(|| None),
        link: use_signal(|| None),
        hover: use_signal(|| None),
        preview: use_signal(|| None),
        find: use_signal(|| None),
        pointing: use_hook(|| CopyValue::new(0)),
        timers: FrameTimers { fetch: use_timer(), show: use_timer(), hide: use_timer(), find: use_timer() },
        over_card: use_hook(|| CopyValue::new(false)),
        previews: use_hook(|| CopyValue::new(Previews::new())),
        fragment: use_hook(|| CopyValue::new(props.fragment.clone())),
        scroll_y: use_hook(|| CopyValue::new(props.scroll_y)),
        last_y: use_hook(|| CopyValue::new(0.0)),
        loader_ready: use_hook(|| CopyValue::new(false)),
    }
}

impl Frame {
    fn iframe(&self) -> Option<HtmlIFrameElement> {
        self.element.get()?.dyn_into().ok()
    }

    fn post(&self, r#type: HtmlFrameMessage, fields: &[(&str, JsValue)]) {
        if let Some(target) = self.iframe().and_then(|frame| frame.content_window()) {
            let _ = target.post_message(&frame_message(r#type, fields), "*");
        }
    }

    fn send_find(&self, query: &str, index: i64) {
        self.post(HtmlFrameMessage::Find, &[("query", query.into()), ("index", (index as f64).into())]);
    }

    fn schedule_hide(&self) {
        let (over_card, mut preview) = (self.over_card, self.preview);
        self.timers.hide.set(PREVIEW_HIDE_MS, move || {
            if !over_card.cloned() && preview.peek().is_some() {
                preview.set(None);
            }
        });
    }

    fn point(mut self, next: Option<FrameHover>) {
        self.over_card.set(false);
        let target = next.as_ref().and_then(|hover| hover.preview.clone());
        self.hover.set(next);
        let mine = self.pointing.cloned() + 1;
        self.pointing.set(mine);
        self.timers.fetch.clear();
        self.timers.show.clear();
        let Some((target, preview_of)) = target.zip(self.props.peek().preview) else {
            self.schedule_hide();
            return;
        };
        self.timers.hide.clear();
        let shown = self.preview.peek().clone().filter(|shown| shown.target.href == target.href);
        self.preview.set(shown.map(|shown| ShownPreview { target: target.clone(), ..shown }));
        let started = now();
        self.timers.fetch.set(PREVIEW_FETCH_MS, move || {
            let known = self.previews.peek().get(&target.href).cloned();
            let request = known.unwrap_or_else(|| {
                let request = preview_of.call(target.href.clone()).map(|reply| reply.ok().flatten()).boxed_local().shared();
                self.previews.write().insert(target.href.clone(), request.clone());
                request
            });
            spawn(async move {
                let Some(value) = request.await else { return };
                if self.pointing.cloned() != mine {
                    return;
                }
                let wait = f64::max(0.0, PREVIEW_SHOW_MS - (now() - started));
                self.timers.show.set(wait as u32, move || {
                    if self.pointing.cloned() == mine {
                        self.preview.set(Some(ShownPreview { target, value }));
                    }
                });
            });
        });
    }

    fn close_preview(mut self) {
        self.pointing += 1;
        self.timers.fetch.clear();
        self.timers.show.clear();
        self.timers.hide.clear();
        self.over_card.set(false);
        if self.preview.peek().is_some() {
            self.preview.set(None);
        }
    }

    fn write(mut self) {
        self.content.set(None);
        self.hover.set(None);
        self.close_preview();
        self.previews.write().clear();
        if self.iframe().and_then(|frame| frame.content_window()).is_none() {
            return;
        }
        let y = self.scroll_y.cloned().unwrap_or_else(|| self.last_y.cloned());
        let mut fields = Vec::new();
        {
            let props = self.props.peek();
            fields.push(("html", JsValue::from_str(&props.html)));
            fields.extend(self.fragment.cloned().map(|fragment| ("fragment", fragment.into())));
            fields.extend((y > 0.0).then(|| ("scrollY", y.into())));
            fields.extend(props.plain.then_some(("plain", true.into())));
            fields.extend(props.theme.as_deref().map(|theme| ("style", theme.into())));
        }
        self.post(HtmlFrameMessage::Document, &fields);
        self.fragment.set(None);
        self.scroll_y.set(None);
        if let Some(find) = self.find.peek().as_ref().filter(|find| !find.query.is_empty()) {
            self.send_find(&find.query, 0);
        }
    }

    fn open_find(mut self) {
        if self.find.peek().is_none() {
            self.find.set(Some(FindState::default()));
        }
        let input = self.find_input;
        frame(move || {
            if let Some(input) = input.get().and_then(|input| input.dyn_into::<HtmlInputElement>().ok()) {
                input.select();
            }
        });
    }

    fn close_find(mut self) {
        self.find.set(None);
        self.send_find("", 0);
        self.element.focus();
    }

    fn step(mut self, by: i64) {
        let next = self.find.peek().clone().and_then(|find| {
            let result = find.result.filter(|result| result.count > 0)?;
            Some(FindState { index: (result.index + by + result.count) % result.count, ..find })
        });
        if next.is_some() {
            self.find.set(next);
        }
    }

    fn answer(mut self, open: bool) {
        let link = self.link.peek().clone();
        if let Some(link) = link.filter(|_| open) {
            let _ = window().open_with_url_and_target_and_features(&link.url, "_blank", "noopener,noreferrer");
        }
        self.link.set(None);
    }

    fn receive(mut self, event: &MessageEvent) {
        let Some(element) = self.iframe() else { return };
        let from_frame = event.source().zip(element.content_window()).is_some_and(|(source, frame)| {
            let (source, frame): (&JsValue, &JsValue) = (source.as_ref(), frame.as_ref());
            source == frame
        });
        if !from_frame {
            return;
        }
        let Some(data) = message_data(&event.data()) else { return };
        let Some(message) = data.get("type").and_then(Value::as_str).and_then(HtmlFrameMessage::parse) else { return };
        match message {
            HtmlFrameMessage::Loader => {
                self.loader_ready.set(true);
                self.write();
            }
            HtmlFrameMessage::Size => {
                let measured = frame_content(&data).filter(|measured| measured_at_pane(measured, *self.pane.peek()));
                if measured.is_some() && *self.content.peek() != measured {
                    self.content.set(measured);
                }
            }
            HtmlFrameMessage::Navigate => {
                if let Some(href) = frame_navigation(&data) {
                    let on_navigate = self.props.peek().on_navigate;
                    on_navigate.call(href);
                }
            }
            HtmlFrameMessage::Link => {
                let external = frame_external_link(&data);
                if external.is_some() && self.link.peek().is_none() {
                    self.link.set(external);
                }
            }
            HtmlFrameMessage::Hover => {
                if let Some(next) = frame_hover(&data) {
                    self.point(next);
                }
            }
            HtmlFrameMessage::Scroll => {
                let Some(position) = frame_scroll(&data) else { return };
                self.last_y.set(position.y);
                let (on_scroll, on_section) = {
                    let props = self.props.peek();
                    (props.on_scroll, props.on_section)
                };
                if let Some(on_scroll) = on_scroll {
                    on_scroll.call(position.y);
                }
                if let Some(on_section) = on_section {
                    on_section.call(position.section);
                }
            }
            HtmlFrameMessage::Found => {
                let open = self.find.peek().clone();
                let found = open.and_then(|find| Some(FindState { result: Some(frame_found(&data, &find.query)?), ..find }));
                if found.is_some() {
                    self.find.set(found);
                }
            }
            HtmlFrameMessage::Key => {
                let on_history = self.props.peek().on_history;
                match frame_key(&data) {
                    Some(FrameKeyAction::Back) => crate::ui::hooks::emit(on_history, HistoryDirection::Back),
                    Some(FrameKeyAction::Forward) => crate::ui::hooks::emit(on_history, HistoryDirection::Forward),
                    Some(FrameKeyAction::Find) => self.open_find(),
                    Some(FrameKeyAction::Escape) => {
                        self.close_preview();
                        if self.find.peek().is_some() {
                            self.close_find();
                        }
                    }
                    None => {}
                }
            }
            HtmlFrameMessage::Pointer => {
                let init = MouseEventInit::new();
                init.set_bubbles(true);
                if let Ok(event) = web_sys::MouseEvent::new_with_mouse_event_init_dict("mousedown", &init) {
                    let _ = element.dispatch_event(&event);
                }
            }
            HtmlFrameMessage::Document | HtmlFrameMessage::Find | HtmlFrameMessage::Reveal => {}
        }
    }
}

#[component]
pub fn HtmlFrame(props: HtmlFrameProps) -> Element {
    let stage = use_element();
    let state = use_frame(&props);
    let Frame { element, find_input, mut pane, content, link, hover, preview, mut find, .. } = state;

    let reveal = use_callback(move |anchor: String| state.post(HtmlFrameMessage::Reveal, &[("anchor", anchor.into())]));
    let open_find = use_callback(move |()| state.open_find());
    if let Some(HtmlFrameHandle(mut slot)) = props.handle {
        let actions = Some(FrameActions { reveal, open_find });
        if slot.cloned() != actions {
            slot.set(actions);
        }
    }
    let handle = use_latest(props.handle);
    dioxus::core::use_drop(move || {
        if let Some(HtmlFrameHandle(mut slot)) = handle.try_peek().ok().and_then(|handle| *handle)
            && let Ok(mut slot) = slot.try_write()
        {
            *slot = None;
        }
    });

    use_resize(stage, move |width, height| {
        let measured = FrameSize { width, height };
        if *pane.peek() != measured {
            pane.set(measured);
        }
    });

    use_listener(Target::Window, "message", false, move |event| {
        if let Some(event) = event.dyn_ref::<MessageEvent>() {
            state.receive(event);
        }
    });

    use_effect(use_reactive(&(props.html.clone(), props.theme.clone()), move |_| {
        if state.loader_ready.cloned() {
            state.write();
        }
    }));

    let asked = find.read().as_ref().map(|find| (find.query.clone(), find.index));
    use_effect(use_reactive!(|asked| {
        let Some((query, index)) = asked else {
            state.timers.find.clear();
            return;
        };
        state.timers.find.set(if index == 0 { FIND_DEBOUNCE_MS } else { 0 }, move || state.send_find(&query, index));
    }));

    let layout = frame_layout(pane(), content.read().as_ref());
    let style = layout
        .map(|layout| format!("width: {}px; height: {}px; transform: translateX({}px) scale({});", layout.width, layout.height, layout.left, layout.scale));
    let found = find.read().clone();
    let shown = preview.read().clone().map(|shown| {
        let place = preview_place(shown.target.rect, pane(), layout.as_ref());
        (shown, place)
    });
    let hovered = hover.read().clone();
    let asked_link = link.read().clone();
    let action = asked_link.as_ref().map_or_else(|| t!("Open"), |link| link.action.clone());
    rsx! {
        div { class: "html-frame-stage ui-swap", onmounted: stage.mount(),
            iframe {
                class: "html-frame",
                title: props.title,
                src: frame_url(),
                "sandbox": "allow-scripts",
                "allow": "",
                "referrerpolicy": "no-referrer",
                style,
                onmounted: element.mount(),
            }
            if let Some(found) = found {
                div { class: "html-frame-find", role: "search",
                    TextField {
                        reference: find_input,
                        auto_focus: true,
                        value: found.query.clone(),
                        placeholder: t!("Find in page"),
                        aria_label: t!("Find in page"),
                        on_change: move |query| find.set(Some(FindState { query, ..FindState::default() })),
                        on_key_down: move |event: KeyboardEvent| {
                            if event.is_composing() {
                                return;
                            }
                            match event.key() {
                                Key::Enter => {
                                    event.prevent_default();
                                    state.step(if event.modifiers().shift() { -1 } else { 1 });
                                }
                                Key::Escape => {
                                    event.prevent_default();
                                    state.close_find();
                                }
                                _ => {}
                            }
                        },
                    }
                    span { class: "html-frame-find-count", aria_live: "polite", {found.position()} }
                    IconButton { size: Size::Md, label: t!("Previous"), disabled: found.count() == 0, on_click: move |_| state.step(-1),
                        ChevronUp { size: 16, stroke_width: 1.75 }
                    }
                    IconButton { size: Size::Md, label: t!("Next"), disabled: found.count() == 0, on_click: move |_| state.step(1),
                        ChevronDown { size: 16, stroke_width: 1.75 }
                    }
                    IconButton { size: Size::Md, label: t!("Close"), on_click: move |_| state.close_find(), X { size: 16, stroke_width: 1.75 } }
                }
            }
            div {
                class: "html-frame-link-status",
                "data-shown": "{hovered.is_some() && shown.is_none()}",
                "data-missing": "{hovered.as_ref().is_some_and(|hover| hover.missing)}",
                aria_hidden: "true",
                {hovered.as_ref().map(|hover| hover.text.clone())}
            }
            if let Some((ShownPreview { target, value }, place)) = shown.clone() {
                div {
                    class: "html-frame-preview floating",
                    "data-above": "{place.above}",
                    style: "left: {place.left}px; top: {place.top}px;",
                    onmouseenter: move |_| {
                        let mut over_card = state.over_card;
                        over_card.set(true);
                        state.timers.hide.clear();
                    },
                    onmouseleave: move |_| {
                        let mut over_card = state.over_card;
                        over_card.set(false);
                        state.schedule_hide();
                    },
                    button {
                        r#type: "button",
                        class: "html-frame-preview-body",
                        onclick: move |_| {
                            state.close_preview();
                            let on_navigate = state.props.peek().on_navigate;
                            on_navigate.call(target.href.clone());
                        },
                        span { class: "html-frame-preview-title", "{value.title}" }
                        if let Some(path) = value.path {
                            span { class: "html-frame-preview-path", "{path}" }
                        }
                        if let Some(summary) = value.summary {
                            span { class: "html-frame-preview-summary", "{summary}" }
                        }
                    }
                }
            }
            Dialog {
                open: asked_link.is_some(),
                on_close: move |()| state.answer(false),
                title: t!("Open this link?"),
                actions: rsx! {
                    Button { on_click: move |_| state.answer(false), {t!("Cancel")} }
                    Button { variant: ButtonVariant::Primary, on_click: move |_| state.answer(true), "{action}" }
                },
                div { class: "muted", {t!("The page wants to open this address. Check that it carries nothing you don't expect.")} }
                div { class: "html-frame-link-preview selectable", {asked_link.as_ref().map(|link| link.url.clone())} }
            }
        }
    }
}
