use shared_protocol::intents::SessionsRegistryWatch;
use shared_protocol::*;
use shared_session::{AgentKind, SessionSearchHit};
use ui_base::prelude::*;
use ui_kit::ConfirmDialog;
use ui_session::{dev_fixture, use_composer_injections_for_live_sessions};
use wasm_bindgen::JsCast;

use crate::search_palette::{SessionSearchPalette, SessionSearchStart};
use crate::session_actions::{Selection, SessionActions, put, use_session_actions};

#[derive(Clone, Copy, PartialEq)]
pub struct SessionsValue {
    pub actions: SessionActions,
    pub open_search: EventHandler<()>,
    pub list_shown: Signal<bool>,
}

pub fn use_sessions() -> SessionsValue {
    try_use_context::<SessionsValue>().expect("SessionsProvider 밖에서 세션 상태를 읽었습니다")
}

pub fn fixture_requested(hash: &str, search: &str) -> bool {
    hash.starts_with("#/session/fixture") || search.contains("fixture=sessions")
}

thread_local! {
    static FIXTURE: bool = {
        let location = window().location();
        fixture_requested(&location.hash().unwrap_or_default(), &location.search().unwrap_or_default())
    };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Search,
    NewSession,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShortcutKeys {
    pub meta: bool,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

pub fn shortcut(code: &str, keys: ShortcutKeys, handled: bool) -> Option<Shortcut> {
    if handled || keys != (ShortcutKeys { meta: true, ..ShortcutKeys::default() }) {
        return None;
    }
    match code {
        "KeyK" => Some(Shortcut::Search),
        "KeyN" => Some(Shortcut::NewSession),
        _ => None,
    }
}

#[derive(Clone, PartialEq)]
pub enum FocusTarget {
    Search(SessionSearchStart),
    Select(Selection),
}

pub fn focus_target(focus: &NavFocus) -> Option<FocusTarget> {
    let read = |key: &str| focus.get(key).cloned();
    if let Some(query) = read("search") {
        return Some(FocusTarget::Search(SessionSearchStart { query: Some(query), directory: read("directory"), directory_label: read("directoryLabel") }));
    }
    if let Some(id) = read("sessionID") {
        return Some(FocusTarget::Select(Selection::Live { id }));
    }
    let session_id = read("pastSessionID")?;
    let hit = SessionSearchHit {
        title: read("title").unwrap_or_else(|| session_id.clone()),
        directory_label: read("directoryLabel").unwrap_or_default(),
        modified_at: jskit::Num(jskit::num::parse(focus.get("modifiedAt").map_or("0", String::as_str))),
        cwd: read("cwd"),
        agent: focus.get("agent").and_then(|agent| AgentKind::parse(agent)),
        session_id,
        snippet: None,
    };
    Some(FocusTarget::Select(Selection::Past { hit, archived: false }))
}

#[component]
pub fn SessionsProvider(list_visible: bool, children: Element) -> Element {
    let core = use_core();
    let intents = use_intent();
    let live = use_topic::<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
    let actions = use_session_actions();
    let search_open = use_signal(|| false);
    let search_start = use_signal(|| None::<SessionSearchStart>);
    let list_shown = use_signal(|| false);
    use_composer_injections_for_live_sessions();

    let front = use_window_front();
    let watching = list_visible && front();
    use_layout((watching, intents), move || {
        let watch = move |on: bool| {
            drop(intents.core().intent(SessionsRegistryWatch::NAME, SessionsRegistryWatchArgs { viewer: RegistryViewer::Session, on }, None));
        };
        watching.then(|| {
            watch(true);
            move || watch(false)
        })
    });

    use_listener(Target::Window, "keydown", false, move |event| {
        let Some(key) = event.dyn_ref::<web_sys::KeyboardEvent>() else { return };
        let keys = ShortcutKeys { meta: key.meta_key(), shift: key.shift_key(), ctrl: key.ctrl_key(), alt: key.alt_key() };
        match shortcut(&key.code(), keys, event.default_prevented()) {
            Some(Shortcut::Search) => {
                event.prevent_default();
                put(search_open, true);
            }
            Some(Shortcut::NewSession) => {
                event.prevent_default();
                actions.show(None);
            }
            None => {}
        }
    });

    use_layout(core, move || {
        if FIXTURE.with(|requested| *requested)
            && let Some(client) = core.daemon_client()
        {
            after(0, move || dev_fixture::install(&client));
        }
    });

    let focused = live.read().as_ref().and_then(|live| live.focused_session_id.clone());
    use_layout(focused.clone(), move || {
        if let Some(id) = focused {
            actions.set_selection(Some(Selection::Live { id }));
        }
    });

    let pending = use_nav_focus("session");
    use_layout(pending.focus.clone(), move || {
        let Some(focus) = &pending.focus else { return };
        match focus_target(focus) {
            Some(FocusTarget::Search(start)) => {
                put(search_start, Some(start));
                put(search_open, true);
            }
            Some(FocusTarget::Select(selection)) => actions.set_selection(Some(selection)),
            None => {}
        }
        pending.consume();
    });

    let open_search = use_callback(move |()| {
        put(search_start, None);
        put(search_open, true);
    });
    use_context_provider(|| SessionsValue { actions, open_search, list_shown });

    let confirmation = actions.confirmation();
    let (title, message, confirm_label, danger) = match &confirmation {
        Some(asked) => (asked.title.clone(), Some(asked.message.clone()), asked.confirm_label.clone(), asked.danger),
        None => (String::new(), None, String::new(), false),
    };

    rsx! {
        {children}
        ConfirmDialog {
            open: actions.confirming(),
            title,
            message: message.map(|message| rsx! { "{message}" }),
            confirm_label,
            danger,
            on_confirm: move |()| {
                if let Some(asked) = &confirmation {
                    asked.confirm.call();
                }
            },
            on_close: move |()| actions.dismiss_confirmation(),
        }
        SessionSearchPalette {
            open: search_open(),
            start: search_start(),
            on_close: move |()| put(search_open, false),
            on_pick: move |hit| actions.show(Some(Selection::Past { hit, archived: false })),
        }
    }
}
