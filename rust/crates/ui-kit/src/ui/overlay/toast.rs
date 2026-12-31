use std::cell::RefCell;
use std::rc::Rc;

use ui_base::prelude::*;
use ui_base::{Listeners, use_external_store, use_theme_skin};
use web_sys::HtmlElement;

use super::trigger::mounted_html;
use crate::icons::{CircleAlert, X};
use crate::ui::button::{ButtonSize, IconButton};
use crate::ui::hooks::emit;
use crate::ui::layer::{Rule, use_layer, use_node_ref};
use crate::ui::layout::{px, styled};

jskit::string_enum! {
    pub enum ToastType { Info = "info", Error = "error" }
    pub enum ToastCollision { Overwrite = "overwrite", Ignore = "ignore" }
    pub enum ToastHide { Auto = "auto", Manual = "manual" }
}

#[derive(Clone, PartialEq)]
pub struct ToastOptions {
    pub body: Element,
    pub r#type: ToastType,
    pub is_auto_hide: Option<bool>,
    pub auto_hide_duration: i64,
    pub end_content: Option<Element>,
    pub unique_id: Option<String>,
    pub collision_behavior: ToastCollision,
    pub on_hide: Option<EventHandler<ToastHide>>,
}

impl ToastOptions {
    pub fn new(body: impl Into<String>) -> Self {
        let body = body.into();
        ToastOptions {
            body: rsx! { "{body}" },
            r#type: ToastType::Info,
            is_auto_hide: None,
            auto_hide_duration: 5000,
            end_content: None,
            unique_id: None,
            collision_behavior: ToastCollision::Overwrite,
            on_hide: None,
        }
    }
}

#[derive(Clone)]
struct ToastEntry {
    id: String,
    options: ToastOptions,
    serial: u64,
}

impl PartialEq for ToastEntry {
    fn eq(&self, other: &Self) -> bool {
        self.serial == other.serial && self.id == other.id
    }
}

#[derive(Default)]
struct ToastStore {
    list: Vec<ToastEntry>,
    serial: u64,
    listeners: Rc<Listeners<()>>,
}

impl ToastStore {
    fn next(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    fn add(&mut self, options: ToastOptions) -> (String, bool) {
        let id = match &options.unique_id {
            Some(id) => id.clone(),
            None => format!("toast-{}", self.next()),
        };
        let at = self.list.iter().position(|toast| toast.id == id);
        if at.is_some() && options.collision_behavior == ToastCollision::Ignore {
            return (id, false);
        }
        let entry = ToastEntry { id: id.clone(), options, serial: self.next() };
        match at {
            Some(at) => self.list[at] = entry,
            None => self.list.push(entry),
        }
        (id, true)
    }

    fn remove(&mut self, id: &str) -> Option<ToastEntry> {
        let at = self.list.iter().position(|toast| toast.id == id)?;
        Some(self.list.remove(at))
    }
}

thread_local! {
    static TOASTS: RefCell<ToastStore> = RefCell::default();
}

fn publish() {
    let listeners = TOASTS.with_borrow(|toasts| toasts.listeners.clone());
    listeners.emit(&());
}

fn dismiss_toast(id: &str, reason: ToastHide) {
    let Some(entry) = TOASTS.with_borrow_mut(|toasts| toasts.remove(id)) else { return };
    publish();
    emit(entry.options.on_hide, reason);
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToastHandle {
    id: String,
}

impl ToastHandle {
    pub fn dismiss(&self) {
        dismiss_toast(&self.id, ToastHide::Manual);
    }
}

pub fn show_toast(options: ToastOptions) -> ToastHandle {
    let (id, changed) = TOASTS.with_borrow_mut(|toasts| toasts.add(options));
    if changed {
        publish();
    }
    ToastHandle { id }
}

pub fn use_toast() -> fn(ToastOptions) -> ToastHandle {
    show_toast
}

fn top_modal() -> Option<HtmlElement> {
    document().query_selector_all("dialog:modal").ok().and_then(|modals| html_list(&modals).pop())
}

#[component]
pub fn ToastLayer() -> Element {
    let list = use_external_store(
        |changed| TOASTS.with_borrow(|toasts| toasts.listeners.clone()).add(move |()| changed()),
        || TOASTS.with_borrow(|toasts| toasts.list.clone()),
    );
    let skin = use_theme_skin();
    let root = use_element();
    let host = use_node_ref();
    let mut serial = use_signal(|| 0u64);
    let newest = list.read().last().map(|toast| toast.serial);

    use_layout(newest, move || {
        newest?;
        let (root, host) = (root.get()?, host.get()?);
        let mut move_to = {
            let host = host.clone();
            move |parent: &HtmlElement| {
                if host.parent_element().as_ref() == Some(parent) {
                    return;
                }
                let _ = parent.append_child(&host);
                serial += 1;
            }
        };
        let Some(top) = top_modal() else {
            move_to(&root);
            return None;
        };
        move_to(&top);
        let back = RefCell::new(move_to);
        let closed = listen(&top, "close", ListenerOptions::default(), move |_| (back.borrow_mut())(&root));
        Some(move || closed.detach())
    });

    let list = list.read().clone();
    let skin = if skin() == Skin::Midnight { Skin::Daylight } else { Skin::Midnight };
    rsx! {
        div { onmounted: root.mount(), "data-toast-root": "", class: "contents",
            div { onmounted: move |event| host.set(mounted_html(&event)), class: "contents",
                for serial in (!list.is_empty()).then(|| serial()) {
                    ToastStack { key: "{serial}", list: list.clone(), skin }
                }
            }
        }
    }
}

fn stack_style() -> Vec<Rule> {
    [("position", "fixed".to_owned()), ("inset", "auto".to_owned()), ("inset-inline-end", px(16.0)), ("inset-block-end", px(16.0)), ("margin", "0".to_owned())]
        .map(|(name, value)| (name, Some(value)))
        .into()
}

#[component]
fn ToastStack(list: Vec<ToastEntry>, skin: Skin) -> Element {
    let layer = use_layer(!list.is_empty(), None, None);
    let style = styled(stack_style(), None);
    rsx! {
        div {
            onmounted: layer.mount(),
            "popover": "manual",
            "data-passive-layer": "",
            "data-skin": skin.as_str(),
            class: "flex w-[360px] max-w-[calc(100vw-32px)] flex-col gap-2 overflow-visible bg-transparent p-0",
            ..style,
            for entry in list {
                ToastCard { key: "{entry.id}", entry }
            }
        }
    }
}

#[component]
fn ToastCard(entry: ToastEntry) -> Element {
    let ToastEntry { id, options, serial } = entry;
    let is_error = options.r#type == ToastType::Error;
    let auto_hide = options.is_auto_hide.unwrap_or(!is_error);
    let duration = options.auto_hide_duration;
    let mut paused = use_signal(|| false);
    let timer = use_timer();
    let held = paused();
    use_layout((auto_hide, held, duration, id.clone(), serial), {
        let id = id.clone();
        move || {
            if auto_hide && !held {
                timer.set(u32::try_from(duration.max(0)).unwrap_or(u32::MAX), move || dismiss_toast(&id, ToastHide::Auto));
            }
            move || timer.clear()
        }
    });
    rsx! {
        div {
            role: if is_error { "alert" } else { "status" },
            class: "popover-surface flex items-start gap-3 py-2 ps-4 pe-2 text-body animate-pop-in motion-reduce:animate-none",
            onpointerenter: move |_| paused.set(true),
            onpointerleave: move |_| paused.set(false),
            if is_error {
                CircleAlert { size: 16, "aria-hidden": "true", class: "mt-1 shrink-0 text-danger" }
            }
            div { class: "min-w-0 flex-1 py-0.5 break-words", {options.body} }
            if let Some(end_content) = options.end_content {
                div { class: "flex shrink-0 items-center", {end_content} }
            }
            IconButton { label: t!("Close"), size: ButtonSize::Xs, icon: rsx! { X { size: 14 } }, on_click: move |_| dismiss_toast(&id, ToastHide::Manual) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(store: &ToastStore) -> Vec<(&str, u64)> {
        store.list.iter().map(|toast| (toast.id.as_str(), toast.serial)).collect()
    }

    fn named(collision_behavior: ToastCollision) -> ToastOptions {
        ToastOptions { unique_id: Some("연결".to_owned()), collision_behavior, ..ToastOptions::new("글") }
    }

    #[test]
    fn 같은_이름은_제자리에서_바뀌거나_무시된다() {
        let mut store = ToastStore::default();
        assert_eq!(store.add(named(ToastCollision::Overwrite)), ("연결".to_owned(), true));
        assert_eq!(store.add(ToastOptions::new("글")), ("toast-2".to_owned(), true));
        assert_eq!(ids(&store), [("연결", 1), ("toast-2", 3)]);
        assert_eq!(store.add(named(ToastCollision::Overwrite)), ("연결".to_owned(), true));
        assert_eq!(ids(&store), [("연결", 4), ("toast-2", 3)]);
        assert_eq!(store.add(named(ToastCollision::Ignore)), ("연결".to_owned(), false));
        assert_eq!(ids(&store), [("연결", 4), ("toast-2", 3)]);
    }

    #[test]
    fn 지운_알림은_한_번만_나온다() {
        let mut store = ToastStore::default();
        store.add(named(ToastCollision::Overwrite));
        assert!(store.remove("연결").is_some());
        assert!(store.remove("연결").is_none());
    }
}
