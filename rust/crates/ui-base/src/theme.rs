use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use web_sys::MediaQueryList;

use crate::data::{Listeners, Subscription, use_external_store};
use crate::element::{ElementExt, document_element};
use crate::listener::{Listener, ListenerOptions, listen};
use crate::{shell, storage};

jskit::string_enum! {
    pub enum ThemeMode { System = "system", Light = "light", Dark = "dark" }
    pub enum Skin { Daylight = "daylight", Midnight = "midnight" }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Theme {
    pub mode: ThemeMode,
}

const STORAGE_KEY: &str = "soguem.theme";
const DARK_QUERY: &str = "(prefers-color-scheme: dark)";

struct State {
    mode: Cell<ThemeMode>,
    forced: Cell<Option<ThemeMode>>,
    listeners: Rc<Listeners<()>>,
    system: OnceCell<Option<(MediaQueryList, Listener)>>,
}

thread_local! {
    static STATE: State = State {
        mode: Cell::new(ThemeMode::System),
        forced: Cell::new(None),
        listeners: Rc::default(),
        system: OnceCell::new(),
    };
}

fn system_dark() -> bool {
    STATE.with(|state| {
        let watched = state.system.get_or_init(|| {
            let query = web_sys::window()?.match_media(DARK_QUERY).ok().flatten()?;
            let listener = listen(&query, "change", ListenerOptions::default(), |_| paint());
            Some((query, listener))
        });
        watched.as_ref().is_some_and(|(query, _)| query.matches())
    })
}

pub fn skin_for(mode: ThemeMode, dark: bool) -> Skin {
    match mode {
        ThemeMode::Dark => Skin::Midnight,
        ThemeMode::Light => Skin::Daylight,
        ThemeMode::System if dark => Skin::Midnight,
        ThemeMode::System => Skin::Daylight,
    }
}

pub fn theme_skin() -> Skin {
    let mode = STATE.with(|state| state.forced.get().unwrap_or(state.mode.get()));
    skin_for(mode, system_dark())
}

pub fn on_theme_skin(listener: impl Fn() + 'static) -> Subscription {
    STATE.with(|state| state.listeners.clone()).add(move |()| listener())
}

pub fn use_theme_skin() -> ReadSignal<Skin> {
    use_external_store(|changed| on_theme_skin(move || changed()), theme_skin)
}

fn paint() {
    let skin = theme_skin();
    let root = document_element();
    if root.get_attribute("data-skin").as_deref() == Some(skin.as_str()) {
        return;
    }
    let _ = root.set_attribute("data-skin", skin.as_str());
    root.set_style("color-scheme", if skin == Skin::Midnight { "dark" } else { "light" });
    STATE.with(|state| state.listeners.clone()).emit(&());
}

pub fn apply_theme(theme: Theme) {
    STATE.with(|state| state.mode.set(theme.mode));
    paint();
    if let Some(bridge) = shell::bridge() {
        bridge.set_theme_mode(theme.mode.as_str());
    }
}

pub fn apply_stored_theme() {
    let stored = storage::get(STORAGE_KEY).and_then(|raw| serde_json::from_str::<Theme>(&raw).ok());
    if let Some(stored) = stored {
        STATE.with(|state| state.mode.set(stored.mode));
    }
    paint();
}

pub fn remember_theme(theme: Theme) {
    storage::set(STORAGE_KEY, &jskit::json::stringify(&theme));
}

pub fn force_scheme(scheme: Option<&str>) {
    let Some(forced @ (ThemeMode::Light | ThemeMode::Dark)) = scheme.and_then(ThemeMode::parse) else { return };
    STATE.with(|state| state.forced.set(Some(forced)));
    paint();
}
