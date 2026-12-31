use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;

use super::sections::SectionID;
use crate::data::{Listeners, Subscription, use_external_store};
use crate::element::window;

pub type NavFocus = IndexMap<String, String>;

pub fn nav_focus<const N: usize>(entries: [(&str, &str); N]) -> NavFocus {
    entries.into_iter().map(|(key, value)| (key.to_owned(), value.to_owned())).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NavOptions {
    pub beside: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavRequest {
    pub section: SectionID,
    pub beside: bool,
}

thread_local! {
    static PENDING: RefCell<IndexMap<SectionID, NavFocus>> = RefCell::default();
    static CHANGES: Rc<Listeners<()>> = Rc::default();
    static REQUESTS: Rc<Listeners<NavRequest>> = Rc::default();
}

fn notify() {
    CHANGES.with(Rc::clone).emit(&());
}

fn put(receiver: &str, focus: NavFocus) {
    PENDING.with_borrow_mut(|pending| pending.insert(receiver.to_owned(), focus));
}

pub fn navigate(section: &str, focus: Option<NavFocus>, options: NavOptions) {
    if let Some(focus) = focus {
        put(section, focus);
    }
    REQUESTS.with(Rc::clone).emit(&NavRequest { section: section.to_owned(), beside: options.beside });
    let hash = format!("#/{section}");
    let location = window().location();
    if location.hash().is_ok_and(|current| current != hash) {
        let _ = location.set_hash(&hash);
    }
    notify();
}

pub fn hand_off(receiver: &str, focus: NavFocus) {
    put(receiver, focus);
    notify();
}

pub fn on_navigate(listener: impl Fn(&NavRequest) + 'static) -> Subscription {
    REQUESTS.with(Rc::clone).add(listener)
}

#[derive(Clone, PartialEq)]
pub struct PendingFocus {
    section: SectionID,
    pub focus: Option<NavFocus>,
}

impl PendingFocus {
    pub fn get(&self, key: &str) -> Option<&str> {
        self.focus.as_ref()?.get(key).map(String::as_str)
    }

    pub fn consume(&self) {
        let taken = PENDING.with_borrow_mut(|pending| pending.shift_remove(&self.section));
        if taken.is_some() {
            notify();
        }
    }
}

pub fn use_nav_focus(section: &str) -> PendingFocus {
    let changes = use_external_store(|changed| CHANGES.with(Rc::clone).add(move |()| changed()), || PENDING.with_borrow(IndexMap::clone));
    let focus = changes.read().get(section).cloned();
    PendingFocus { section: section.to_owned(), focus }
}

pub fn open_external(url: &str) {
    let _ = window().open_with_url_and_target_and_features(url, "_blank", "noopener");
}
