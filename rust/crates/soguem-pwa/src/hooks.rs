use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::future::Future;
use std::rc::Rc;

use percent_encoding::percent_decode_str;
use shared_protocol::{Topic, topics};
use ui_base::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{
    Element as DomElement, EventTarget, FocusEvent, FocusOptions, HashChangeEvent, HtmlElement, HtmlInputElement, HtmlTextAreaElement, ScrollIntoViewOptions,
    ScrollLogicalPosition, TouchEvent,
};

use crate::components::toast::{ToastOptions, toast, toast_error, toast_with};
use crate::device::{browser, is_apple_mobile, touch_point};
use crate::push::{PushSupport, describe_error, enable_push, push_support, test_push};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    List,
    Session { session_id: String, card: Option<String> },
    New,
    Settings,
}

impl Route {
    pub fn session(id: impl Into<String>) -> Self {
        Route::Session { session_id: id.into(), card: None }
    }
}

fn decoded(text: &str) -> String {
    percent_decode_str(text).decode_utf8_lossy().into_owned()
}

fn query_value(query: &str, name: &str) -> Option<String> {
    let form = |text: &str| decoded(&text.replace('+', " "));
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (form(key) == name).then(|| form(value))
    })
}

pub fn parse_route(hash: &str) -> Route {
    let hash = hash.strip_prefix('#').unwrap_or(hash);
    let mut halves = hash.split('?');
    let (path, query) = (halves.next().unwrap_or_default(), halves.next().unwrap_or_default());
    let mut parts = path.split('/').filter(|part| !part.is_empty());
    match (parts.next(), parts.next()) {
        (Some("s"), Some(id)) => Route::Session { session_id: decoded(id), card: query_value(query, "card") },
        (Some("new"), _) => Route::New,
        (Some("settings"), _) => Route::Settings,
        _ => Route::List,
    }
}

fn location_hash() -> String {
    window().location().hash().unwrap_or_default()
}

pub fn use_route() -> ReadSignal<Route> {
    use_external_store(
        |changed: Notify| {
            let listener = listen(&window(), "hashchange", ListenerOptions::default(), move |_| changed());
            Subscription::new(move || listener.detach())
        },
        || parse_route(&location_hash()),
    )
}

pub fn route_href(route: &Route) -> String {
    match route {
        Route::Session { session_id, card } => {
            let card = card.as_ref().map(|card| format!("?card={}", encode_uri_component(card))).unwrap_or_default();
            format!("#/s/{}{card}", encode_uri_component(session_id))
        }
        Route::List => "#/".to_owned(),
        Route::New => "#/new".to_owned(),
        Route::Settings => "#/settings".to_owned(),
    }
}

pub fn navigate(route: &Route, replace: bool) {
    let hash = route_href(route);
    if !replace {
        let _ = window().location().set_hash(&hash);
        return;
    }
    if let Ok(history) = window().history() {
        let _ = history.replace_state_with_url(&JsValue::NULL, "", Some(&hash));
    }
    if let Ok(event) = HashChangeEvent::new("hashchange") {
        let _ = window().dispatch_event(&event);
    }
}

fn media_matches(query: &str) -> bool {
    window().match_media(query).ok().flatten().is_some_and(|media| media.matches())
}

pub fn use_media(query: &'static str) -> ReadSignal<bool> {
    use_external_store(
        move |changed: Notify| {
            let media = window().match_media(query).ok().flatten();
            let listener = media.map(|media| listen(&media, "change", ListenerOptions::default(), move |_| changed()));
            Subscription::new(move || drop(listener))
        },
        move || media_matches(query),
    )
}

fn inner_height() -> f64 {
    window().inner_height().ok().and_then(|height| height.as_f64()).unwrap_or_default()
}

fn is_typing() -> bool {
    active_element().is_some_and(|active| matches!(active.tag_name().as_str(), "TEXTAREA" | "INPUT") || active.is_content_editable())
}

pub fn use_visual_viewport_height() {
    use_mount(|| {
        let viewport = window().visual_viewport()?;
        let seen = viewport.clone();
        let update = move || {
            let typing = is_typing();
            let (height, full) = (seen.height(), inner_height());
            let shown = if typing { height } else { height.max(full) };
            let root = document_element();
            root.set_style("--app-height", &format!("{}px", jskit::num::round(shown)));
            let _ = root.toggle_attribute_with_force("data-keyboard", typing && full - height > 120.0);
            if seen.offset_top() > 0.0 {
                window().scroll_to_with_x_and_y(0.0, 0.0);
            }
        };
        update();
        let (update, later) = {
            let update = Rc::new(update);
            let run = update.clone();
            (
                update,
                Rc::new(move || {
                    after(350, {
                        let run = run.clone();
                        move || run()
                    })
                }),
            )
        };
        let (viewport, window, document): (EventTarget, EventTarget, EventTarget) = (viewport.into(), window().into(), document().into());
        let on = |target: &EventTarget, event: &'static str, run: Rc<dyn Fn()>| listen(target, event, ListenerOptions::default(), move |_| run());
        let listeners = [
            on(&viewport, "resize", update.clone()),
            on(&viewport, "scroll", update.clone()),
            on(&window, "resize", update.clone()),
            on(&window, "pageshow", update.clone()),
            on(&document, "visibilitychange", later.clone()),
            on(&document, "focusin", update),
            on(&document, "focusout", later),
        ];
        Some(move || drop(listeners))
    });
}

const PICKER_INPUTS: [&str; 15] =
    ["checkbox", "radio", "range", "color", "file", "image", "button", "submit", "reset", "hidden", "date", "datetime-local", "month", "time", "week"];

fn opens_keyboard(target: &EventTarget) -> bool {
    if let Some(input) = target.dyn_ref::<HtmlInputElement>() {
        return !PICKER_INPUTS.contains(&input.type_().as_str()) && !input.read_only() && !input.disabled();
    }
    if let Some(area) = target.dyn_ref::<HtmlTextAreaElement>() {
        return !area.read_only() && !area.disabled();
    }
    target.dyn_ref::<HtmlElement>().is_some_and(HtmlElement::is_content_editable)
}

fn keyboard_field(event: &web_sys::Event) -> Option<HtmlElement> {
    event.target().filter(opens_keyboard)?.dyn_into().ok()
}

fn lift(field: HtmlElement) {
    field.set_style("transform", "translateY(-2000px)");
    frame(move || field.set_style("transform", ""));
}

pub fn use_keyboard_without_pan() {
    use_mount(|| {
        let (user_agent, touch_points) = browser();
        if !is_apple_mobile(&user_agent, touch_points) {
            return None;
        }
        let start = Rc::new(Cell::new(None::<(f64, f64)>));
        let started = start.clone();
        let capture = |passive| ListenerOptions { capture: true, passive };
        let touched = listen(&document(), "touchstart", capture(Some(true)), move |event| {
            let touches = event.unchecked_ref::<TouchEvent>().touches();
            started.set(touches.item(0).filter(|_| touches.length() == 1).map(|touch| touch_point(&touch)));
        });
        let released = listen(&document(), "touchend", capture(Some(false)), move |event| {
            let touch = event.unchecked_ref::<TouchEvent>().changed_touches().item(0);
            let (Some(field), Some((left, top)), Some((x, y))) = (keyboard_field(&event), touch.as_ref().map(touch_point), start.get()) else { return };
            if active_element().as_ref() == Some(&field) || (left - x).hypot(top - y) > 10.0 {
                return;
            }
            event.prevent_default();
            lift(field.clone());
            let options = FocusOptions::new();
            options.set_prevent_scroll(true);
            let _ = field.focus_with_options(&options);
        });
        let focused = listen(&document(), "focusin", capture(None), move |event| {
            if let Some(field) = keyboard_field(event.unchecked_ref::<FocusEvent>()) {
                lift(field);
            }
        });
        let revealed = window().visual_viewport().map(|viewport| {
            let seen = viewport.clone();
            listen(&viewport, "resize", ListenerOptions::default(), move |_| {
                let Some(field) = active_element().filter(|field| opens_keyboard(field)) else { return };
                if field.rect().bottom > seen.height() {
                    let options = ScrollIntoViewOptions::new();
                    options.set_block(ScrollLogicalPosition::Nearest);
                    field.scroll_into_view_with_scroll_into_view_options(&options);
                }
            })
        });
        Some(move || drop((touched, released, focused, revealed)))
    });
}

pub fn use_height_var(name: &'static str, on_change: impl FnMut(f64, f64) + 'static) -> EventHandler<MountedEvent> {
    let latest = use_hook(|| Rc::new(RefCell::new(None::<Box<dyn FnMut(f64, f64)>>)));
    latest.replace(Some(Box::new(on_change)));
    let element = use_element();
    let node = element.read();
    use_layout((node.clone(), name), move || {
        let node = node?;
        let host = node.parent_element()?;
        let previous = Cell::new(None::<f64>);
        let apply = {
            let (node, host) = (node.clone(), host.clone());
            move || {
                let height = jskit::num::round(node.rect().height);
                if previous.get() == Some(height) {
                    return;
                }
                host.set_style(name, &format!("{height}px"));
                if let (Some(before), Some(on_change)) = (previous.replace(Some(height)), latest.borrow_mut().as_mut()) {
                    on_change(height, before);
                }
            }
        };
        apply();
        let watch = watch_resize(&[node.unchecked_ref::<DomElement>()], apply);
        Some(move || {
            drop(watch);
            host.remove_style(name);
        })
    });
    element.mount()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PresenceState {
    Opening,
    Open,
    Closing,
}

impl PresenceState {
    pub fn as_str(self) -> &'static str {
        match self {
            PresenceState::Opening => "opening",
            PresenceState::Open => "open",
            PresenceState::Closing => "closing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Presence {
    pub mounted: bool,
    pub state: PresenceState,
}

pub fn use_presence(open: bool, exit_ms: u32) -> Presence {
    let mut presence = use_signal(|| Presence { mounted: open, state: if open { PresenceState::Opening } else { PresenceState::Closing } });
    let timer = use_timer();
    use_layout((open, exit_ms), move || {
        let frames = Rc::new(Cell::new(None::<Frame>));
        if open {
            timer.clear();
            presence.set(Presence { mounted: true, state: PresenceState::Opening });
            let inner = frames.clone();
            frames.set(Some(frame(move || {
                inner.set(Some(frame(move || presence.set(Presence { mounted: true, state: PresenceState::Open }))));
            })));
        } else {
            presence.with_mut(|presence| presence.state = PresenceState::Closing);
            timer.set(exit_ms, move || presence.with_mut(|presence| presence.mounted = false));
        }
        move || {
            if let Some(frame) = frames.take() {
                frame.cancel();
            }
            timer.clear();
        }
    });
    presence()
}

thread_local! {
    static KEYBOARD_LAST: Cell<bool> = const { Cell::new(false) };
    static OPENED_ONCE: Cell<bool> = const { Cell::new(false) };
    static DOWN_AT: Cell<Option<i64>> = const { Cell::new(None) };
    static SWITCH_EXPECTED_AT: Cell<i64> = const { Cell::new(0) };
}

pub fn watch_keyboard() {
    let capture = ListenerOptions { capture: true, passive: None };
    let pressed = listen(&window(), "keydown", capture, |event| {
        let key = event.unchecked_ref::<web_sys::KeyboardEvent>();
        if !key.meta_key() && !key.alt_key() && !key.ctrl_key() {
            KEYBOARD_LAST.set(true);
        }
    });
    let pointed = listen(&window(), "pointerdown", capture, |_| KEYBOARD_LAST.set(false));
    std::mem::forget((pressed, pointed));
}

pub fn count_connection_from_here() {
    DOWN_AT.set(Some(jskit::time::now_ms()));
}

pub fn used_keyboard_last() -> bool {
    KEYBOARD_LAST.get()
}

pub fn relative_time(at: i64, now: i64) -> String {
    let rounded = |value: f64| jskit::num::round(value);
    let seconds = rounded((now - at) as f64 / 1000.0).max(0.0);
    if seconds < 45.0 {
        return t!("just now");
    }
    let minutes = rounded(seconds / 60.0);
    if minutes < 60.0 {
        return t!("{minutes} min ago", minutes = minutes);
    }
    let hours = rounded(minutes / 60.0);
    if hours < 24.0 {
        return t!("{hours} hr ago", hours = hours);
    }
    let days = rounded(hours / 24.0);
    if days < 7.0 {
        return t!("{days, plural, one {# day} other {# days}} ago", days = days);
    }
    month_day(at)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Reconnecting,
    Unreachable,
}

const UNREACHABLE_AFTER_MS: i64 = 8_000;

pub fn connection_state(open: bool, opened_once: bool, down_for: i64) -> ConnectionState {
    match (open, opened_once) {
        (true, _) => ConnectionState::Connected,
        _ if down_for > UNREACHABLE_AFTER_MS => ConnectionState::Unreachable,
        (false, true) => ConnectionState::Reconnecting,
        (false, false) => ConnectionState::Connecting,
    }
}

pub fn use_connection() -> ConnectionState {
    let open = use_connection_status()() == ConnectionStatus::Open;
    let ticked = use_now(if open { 60_000 } else { 1_000 })();
    let now = ticked.max(jskit::time::now_ms());
    let down_at = if open {
        OPENED_ONCE.set(true);
        None
    } else {
        Some(DOWN_AT.get().unwrap_or(now))
    };
    DOWN_AT.set(down_at);
    connection_state(open, OPENED_ONCE.get(), down_at.map_or(0, |at| now - at))
}

pub fn then<T: 'static>(work: impl Future<Output = T> + 'static, done: impl FnOnce(T) + 'static) {
    let slot = Rc::new(RefCell::new(None::<T>));
    let run = ScopeHandle::current().once({
        let slot = slot.clone();
        move || {
            if let Some(value) = slot.take() {
                done(value);
            }
        }
    });
    wasm_bindgen_futures::spawn_local(async move {
        let value = work.await;
        slot.replace(Some(value));
        run();
    });
}

#[derive(Clone, PartialEq)]
pub struct PushSetup {
    pub support: PushSupport,
    pub busy: bool,
    pub failure: Option<String>,
    pub ready: bool,
    pub enable: EventHandler<()>,
    pub test: EventHandler<()>,
}

async fn send_test(core: Core) {
    match test_push(core).await {
        Ok(reply) if reply.ok => toast(t!("Test notification sent.")),
        Ok(reply) => {
            let text = reply.error.unwrap_or_else(|| t!("No notification was sent. Tap “Register again” and send it again."));
            toast_with(text, ToastOptions::error());
        }
        Err(error) => toast_error(&error, t!("Couldn't send the test notification. Check the connection and tap again.")),
    }
}

pub fn use_push_setup() -> PushSetup {
    let core = use_core();
    let ready = use_connection_status()() == ConnectionStatus::Open;
    let mut support = use_signal(push_support);
    let mut busy = use_signal(|| false);
    let mut failure = use_signal(|| None::<String>);
    let enable = use_callback(move |()| {
        if *busy.peek() {
            return;
        }
        busy.set(true);
        failure.set(None);
        then(enable_push(core), move |result| {
            match result {
                Ok(next) => support.set(next),
                Err(error) => {
                    support.set(push_support());
                    failure.set(Some(describe_error(&error)));
                }
            }
            busy.set(false);
        });
    });
    let test = use_callback(move |()| {
        if !*busy.peek() {
            busy.set(true);
            then(send_test(core), move |()| busy.set(false));
        }
    });
    PushSetup { support: support(), busy: busy(), failure: failure(), ready, enable, test }
}

const SWITCH_WINDOW_MS: i64 = 30_000;

pub fn expect_session_switch() {
    SWITCH_EXPECTED_AT.set(jskit::time::now_ms());
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LiveSessions {
    pub focused: Option<String>,
    pub ids: HashSet<String>,
}

pub fn followed_session(before: Option<&LiveSessions>, live: &LiveSessions, route: &Route, expected: bool) -> Option<String> {
    let before = before?;
    let focused = live.focused.as_ref().filter(|focused| before.focused.as_ref() != Some(focused))?;
    let Route::Session { session_id, .. } = route else { return None };
    let gone = before.ids.contains(session_id) && !live.ids.contains(session_id);
    (session_id != focused && (expected || gone)).then(|| focused.clone())
}

pub fn use_follow_focused_session(route: &Route) {
    let live = use_topic::<<topics::SessionsLive as Topic>::Value>(topics::SessionsLive::NAME);
    let previous = use_hook(|| Rc::new(RefCell::new(None::<LiveSessions>)));
    use_effect(use_reactive(route, move |route| {
        let live = live.read();
        let Some(live) = live.as_ref() else { return };
        let next = LiveSessions { focused: live.focused_session_id.clone(), ids: live.sessions.iter().map(|session| session.id.clone()).collect() };
        let expected = jskit::time::now_ms() - SWITCH_EXPECTED_AT.get() < SWITCH_WINDOW_MS;
        let before = previous.replace(Some(next.clone()));
        if let Some(focused) = followed_session(before.as_ref(), &next, &route, expected) {
            SWITCH_EXPECTED_AT.set(0);
            navigate(&Route::session(focused), true);
        }
    }));
}
