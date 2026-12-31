use shared_protocol::{LiveSessionSummary, LiveSessionsState, SESSIONS_LIVE_TOPIC};
use ui_base::icons::CloudOff;
use ui_base::prelude::*;
use ui_session::use_composer_injections_for_live_sessions;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use super::chat::Chat;
use super::icons::{Glyph, Icon};
use super::new_session::NewSession;
use super::page_header::{ShellLeading, leading_of};
use super::settings::Settings;
use super::sidebar::{Sidebar, SidebarPlace};
use super::toast::ToastHost;
use super::welcome::Welcome;
use crate::hooks::{
    ConnectionState, Route, navigate, use_connection, use_follow_focused_session, use_keyboard_without_pan, use_media, use_route, use_visual_viewport_height,
};
use crate::storage::storage_key;

fn write_hidden(hidden: bool) {
    let key = storage_key("sidebarHidden");
    if hidden {
        storage::set(&key, "1");
    } else {
        storage::remove(&key);
    }
}

fn show_app_badge(waiting: usize) {
    let navigator = window().navigator();
    let (name, args) = if waiting > 0 { ("setAppBadge", js_sys::Array::of1(&JsValue::from(waiting as f64))) } else { ("clearAppBadge", js_sys::Array::new()) };
    let method = js_sys::Reflect::get(&navigator, &name.into()).ok().and_then(|method| method.dyn_into::<js_sys::Function>().ok());
    let answer = method.and_then(|method| method.apply(&navigator, &args).ok()).and_then(|answer| answer.dyn_into::<js_sys::Promise>().ok());
    if let Some(answer) = answer {
        wasm_bindgen_futures::spawn_local(async move {
            let _ = JsFuture::from(answer).await;
        });
    }
}

pub fn document_title(route: &Route, sessions: &[LiveSessionSummary], waiting: usize) -> String {
    let place = match route {
        Route::Session { session_id, .. } => sessions.iter().find(|session| session.id == *session_id).map(|session| session.title.clone()),
        Route::New => Some(t!("New session")),
        Route::Settings => Some(t!("Settings")),
        Route::List => None,
    };
    let prefix = if waiting > 0 { format!("({waiting}) ") } else { String::new() };
    let place = place.map(|place| format!("{place} · ")).unwrap_or_default();
    format!("{prefix}{place}soguem")
}

pub fn neighbour_session<'a>(sessions: &'a [LiveSessionSummary], route: &Route, forward: bool) -> Option<&'a str> {
    let current = match route {
        Route::Session { session_id, .. } => sessions.iter().position(|session| session.id == *session_id),
        _ => None,
    };
    let next = match (current, forward) {
        (Some(current), true) => (current + 1).min(sessions.len().saturating_sub(1)),
        (Some(current), false) => current.saturating_sub(1),
        (None, _) => 0,
    };
    sessions.get(next).map(|session| session.id.as_str())
}

pub fn slide_class(wide: bool, show_sidebar: bool) -> &'static str {
    match (wide, show_sidebar) {
        (true, _) => "",
        (false, true) => "slide-from-start",
        (false, false) => "slide-from-end",
    }
}

fn connection_banner(connection: ConnectionState) -> Element {
    let (tone, text) = match connection {
        ConnectionState::Connected => return VNode::empty(),
        ConnectionState::Connecting => ("connecting", t!("Connecting to the Mac…")),
        ConnectionState::Reconnecting => ("reconnecting", t!("Reconnecting…")),
        ConnectionState::Unreachable => ("unreachable", t!("Can't reach the Mac. Make sure the Mac is awake and Tailscale is on.")),
    };
    rsx! {
        div { class: "conn-banner chrome {tone}",
            if connection == ConnectionState::Unreachable {
                Icon { icon: Glyph(CloudOff) }
            } else {
                span { class: "spinner", "aria-hidden": "true" }
            }
            span { "{text}" }
        }
    }
}

#[component]
pub fn App() -> Element {
    use_locale_sync();
    use_visual_viewport_height();
    use_keyboard_without_pan();
    let route = use_route();
    let wide = use_media("(min-width: 900px)");
    let connection = use_connection();
    let live = use_topic::<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
    let mut hidden = use_signal(|| storage::get(&storage_key("sidebarHidden")).as_deref() == Some("1"));
    let mut slide = use_hook(|| CopyValue::new((None::<bool>, "")));
    let place = route();
    use_composer_injections_for_live_sessions();
    use_follow_focused_session(&place);

    let mut set_hidden = move |value: bool| {
        write_hidden(value);
        hidden.set(value);
    };
    let show_sidebar = use_callback(move |()| set_hidden(false));
    let hide_sidebar = use_callback(move |()| set_hidden(true));
    let leading = use_memo(move || leading_of(wide(), hidden()));
    use_context_provider(|| ShellLeading { leading, show_sidebar });

    let (waiting, title) = {
        let live = live.read();
        let sessions = live.as_ref().map(|live| live.sessions.as_slice()).unwrap_or_default();
        let waiting = sessions.iter().filter(|session| session.pending_count > 0).count();
        (waiting, document_title(&place, sessions, waiting))
    };
    use_layout(waiting, move || show_app_badge(waiting));
    use_layout(title.clone(), move || document().set_title(&title));

    use_listener(Target::Window, "keydown", false, move |event| {
        let Some(key) = event.dyn_ref::<web_sys::KeyboardEvent>() else { return };
        if key.alt_key() && key.code() == "KeyN" {
            event.prevent_default();
            navigate(&Route::New, false);
            return;
        }
        let forward = match key.key().as_str() {
            "]" => true,
            "[" => false,
            _ => return,
        };
        let next = {
            let live = live.peek();
            let sessions = live.as_ref().map(|live| live.sessions.as_slice()).unwrap_or_default();
            neighbour_session(sessions, &route.peek(), forward).filter(|_| key.meta_key()).map(Route::session)
        };
        if let Some(next) = next {
            event.prevent_default();
            navigate(&next, false);
        }
    });

    let is_wide = wide();
    let shows_sidebar = if is_wide { !hidden() } else { place == Route::List };
    let (last, mut sliding) = slide.cloned();
    if last.is_some_and(|last| last != shows_sidebar) {
        sliding = slide_class(is_wide, shows_sidebar);
    }
    slide.set((Some(shows_sidebar), sliding));
    let slide_of = |own: &'static str| if sliding == own { own } else { "" };
    let (aside_slide, main_slide) = (slide_of("slide-from-start"), slide_of("slide-from-end"));

    let selected_id = match &place {
        Route::Session { session_id, .. } => Some(session_id.clone()),
        _ => None,
    };
    let current = match place {
        Route::New | Route::List => Some(SidebarPlace::New),
        Route::Settings => Some(SidebarPlace::Settings),
        Route::Session { .. } => None,
    };
    let main = match place {
        Route::Session { session_id, card } => rsx! {
            for session_id in [session_id] {
                Chat { key: "{session_id}", session_id, card: card.clone() }
            }
        },
        Route::Settings => rsx! { Settings {} },
        Route::New | Route::List => rsx! { NewSession {} },
    };

    rsx! {
        div { class: format!("app {} {}", if is_wide { "wide" } else { "narrow" }, if shows_sidebar { "on-sidebar" } else { "" }),
            div { class: "top-edge", "aria-hidden": "true" }
            div { class: "conn-region", role: "status", {connection_banner(connection)} }
            div { class: "shell",
                if shows_sidebar {
                    aside { class: "sidebar chrome {aside_slide}", "aria-label": tc!("pwa", "Sessions"),
                        Sidebar { selected_id, current: current.filter(|_| is_wide), on_hide: is_wide.then_some(hide_sidebar) }
                    }
                }
                if is_wide || !shows_sidebar {
                    main { class: "main {main_slide}", {main} }
                }
            }
            ToastHost {}
            Welcome {}
        }
    }
}
