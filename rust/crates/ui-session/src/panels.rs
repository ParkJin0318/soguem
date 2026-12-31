use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use jskit::re;
use jskit::regex::RegexExt;
use ui_base::prelude::*;
use ui_kit::ui::{Item, ItemAlign, ItemDensity};
use ui_kit::{Button, ButtonVariant, IconButton, Size};
use wasm_bindgen::JsValue;

use crate::keyed_store::use_keyed_store;

#[derive(Props, Clone, PartialEq)]
pub struct SessionPanelProps {
    pub session_id: String,
    pub is_running: bool,
    pub active: bool,
}

#[derive(Props, Clone, PartialEq)]
pub struct PanelBadgeProps {
    pub session_id: String,
}

#[derive(Props, Clone, PartialEq)]
pub struct PanelWatchProps {
    pub session_id: String,
    pub open: EventHandler<()>,
}

#[derive(Props, Clone, PartialEq)]
pub struct PanelDockProps {
    pub session_id: String,
    pub is_running: bool,
    pub open_panel: EventHandler<()>,
}

#[derive(Clone)]
pub struct SessionPanelSpec {
    pub id: String,
    pub label: String,
    pub icon: LucideIcon,
    pub render: fn(SessionPanelProps) -> Element,
    pub badge: Option<fn(PanelBadgeProps) -> Element>,
    pub watch: Option<fn(PanelWatchProps) -> Element>,
    pub use_available: Option<fn(&str) -> bool>,
    pub dock: Option<fn(PanelDockProps) -> Element>,
}

impl SessionPanelSpec {
    pub fn new(id: impl Into<String>, label: impl Into<String>, icon: LucideIcon, render: fn(SessionPanelProps) -> Element) -> Self {
        SessionPanelSpec { id: id.into(), label: label.into(), icon, render, badge: None, watch: None, use_available: None, dock: None }
    }
}

impl PartialEq for SessionPanelSpec {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.label == other.label
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct SessionPanelsContext(Signal<Rc<Vec<SessionPanelSpec>>>);

pub fn use_session_panels_provider(panels: impl Into<Rc<Vec<SessionPanelSpec>>>) {
    let panels = panels.into();
    let initial = panels.clone();
    let SessionPanelsContext(mut held) = use_context_provider(|| SessionPanelsContext(Signal::new(initial)));
    if *held.peek() != panels {
        held.set(panels);
    }
}

fn use_session_panels() -> Rc<Vec<SessionPanelSpec>> {
    use_hook(try_consume_context::<SessionPanelsContext>).map(|SessionPanelsContext(panels)| panels()).unwrap_or_default()
}

pub struct PerSession<T> {
    states: RefCell<HashMap<String, T>>,
    make: fn(&str) -> T,
}

impl<T: Clone> PerSession<T> {
    pub fn new(make: fn(&str) -> T) -> Self {
        PerSession { states: RefCell::default(), make }
    }

    pub fn get(&self, session_id: &str) -> T {
        let known = self.states.borrow().get(session_id).cloned();
        known.unwrap_or_else(|| {
            let state = (self.make)(session_id);
            self.states.borrow_mut().insert(session_id.to_owned(), state.clone());
            state
        })
    }
}

#[derive(Default)]
struct PanelSlot {
    open_id: RefCell<Option<String>>,
    listeners: Rc<Listeners<()>>,
    closers: RefCell<HashMap<String, Rc<dyn Fn()>>>,
}

impl PanelSlot {
    fn get(&self) -> Option<String> {
        self.open_id.borrow().clone()
    }

    fn is_open(&self, id: &str) -> bool {
        self.open_id.borrow().as_deref() == Some(id)
    }

    fn close(&self, id: &str) {
        let closer = self.closers.borrow().get(id).cloned();
        if let Some(close) = closer {
            close();
        }
    }

    fn claim(&self, id: &str) {
        if self.is_open(id) {
            return;
        }
        if let Some(previous) = self.open_id.replace(Some(id.to_owned())) {
            self.close(&previous);
        }
        self.listeners.emit(&());
    }

    fn release(&self, id: &str) {
        if !self.is_open(id) {
            return;
        }
        self.open_id.take();
        self.listeners.emit(&());
    }

    fn close_open(&self) {
        if let Some(id) = self.get() {
            self.close(&id);
            self.release(&id);
        }
    }
}

thread_local! {
    static PANEL_SLOTS: PerSession<Rc<PanelSlot>> = PerSession::new(|_| Rc::default());
}

fn panel_slot(session_id: &str) -> Rc<PanelSlot> {
    PANEL_SLOTS.with(|slots| slots.get(session_id))
}

pub trait PanelSnapshot: Clone + PartialEq + 'static {
    fn is_open(&self) -> bool;
    fn set_open(&mut self, open: bool);
}

pub struct PanelState<S> {
    session_id: String,
    panel_id: &'static str,
    snapshot: RefCell<S>,
    listeners: Rc<Listeners<()>>,
}

impl<S: PanelSnapshot> PanelState<S> {
    pub fn new(session_id: &str, panel_id: &'static str, initial: S) -> Rc<Self> {
        let state = Rc::new(PanelState { session_id: session_id.to_owned(), panel_id, snapshot: RefCell::new(initial), listeners: Rc::default() });
        let closed = Rc::downgrade(&state);
        let close: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(state) = closed.upgrade().filter(|state| state.snapshot.borrow().is_open()) {
                state.snapshot.borrow_mut().set_open(false);
                state.listeners.emit(&());
            }
        });
        panel_slot(session_id).closers.borrow_mut().insert(panel_id.to_owned(), close);
        state
    }

    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Subscription {
        self.listeners.add(move |()| listener())
    }

    pub fn get(&self) -> S {
        self.snapshot.borrow().clone()
    }

    pub fn set(&self, patch: impl FnOnce(&mut S)) {
        let open = {
            let mut snapshot = self.snapshot.borrow_mut();
            patch(&mut snapshot);
            snapshot.is_open()
        };
        let slot = panel_slot(&self.session_id);
        if open {
            slot.claim(self.panel_id)
        } else {
            slot.release(self.panel_id)
        }
        self.listeners.emit(&());
    }

    pub fn toggle(&self) {
        self.set(|snapshot| snapshot.set_open(!snapshot.is_open()));
    }

    pub fn show(&self) {
        self.set(|snapshot| snapshot.set_open(true));
    }

    pub fn close(&self) {
        self.set(|snapshot| snapshot.set_open(false));
    }
}

pub fn use_panel_state<S: PanelSnapshot>(state: &Rc<PanelState<S>>) -> S {
    let (watched, read) = (state.clone(), state.clone());
    use_keyed_store(Rc::as_ptr(state) as usize, move |changed| watched.subscribe(move || changed()), move || read.get())
}

pub fn use_open_panel(session_id: &str) -> Option<String> {
    let (watched, read) = (panel_slot(session_id), panel_slot(session_id));
    use_keyed_store(session_id.to_owned(), move |changed| watched.listeners.add(move |()| changed()), move || read.get())
}

pub fn close_open_session_panel(session_id: &str) {
    panel_slot(session_id).close_open();
}

pub fn close_session_panel(session_id: &str, id: &str) {
    panel_slot(session_id).release(id);
}

#[component]
pub fn SessionPanelToggles(session_id: String) -> Element {
    let panels = use_session_panels();
    let open = use_open_panel(&session_id);
    rsx! {
        for panel in panels.iter().cloned() {
            PanelToggle { key: "{panel.id}", session_id: session_id.clone(), open: open.as_ref() == Some(&panel.id), panel }
        }
    }
}

#[component]
#[allow(non_snake_case)]
fn PanelToggle(session_id: String, panel: SessionPanelSpec, open: bool) -> Element {
    let slot = panel_slot(&session_id);
    let id = panel.id.clone();
    let claim = use_callback(move |()| slot.claim(&id));
    let slot = panel_slot(&session_id);
    let id = panel.id.clone();
    let toggle = use_callback(move |()| if open { slot.release(&id) } else { claim.call(()) });
    let available = panel.use_available.is_none_or(|use_available| use_available(&session_id));
    let badge = panel.badge.map(|Badge| rsx! { Badge { session_id: session_id.clone() } });
    let Icon = panel.icon;
    rsx! {
        if let Some(Watch) = panel.watch {
            Watch { session_id: session_id.clone(), open: claim }
        }
        if available {
            PanelToggleButton { label: panel.label.clone(), pressed: open, icon: rsx! { Icon { size: 16.0 } }, on_toggle: toggle, extra: badge }
        }
    }
}

#[component]
pub fn PanelToggleButton(label: String, pressed: bool, icon: Element, on_toggle: EventHandler<()>, extra: Option<Element>) -> Element {
    let in_sentence = match re!("^[A-Z][a-z]").test(&label) {
        true => format!("{}{}", label[..1].to_ascii_lowercase(), &label[1..]),
        false => label.clone(),
    };
    let title = if pressed {
        t!("Close {inSentence}", inSentence = in_sentence, label = &label)
    } else {
        t!("Open {inSentence}", inSentence = in_sentence, label = &label)
    };
    match extra {
        None => rsx! { IconButton { label: title, aria_pressed: pressed, on_click: move |_| on_toggle.call(()), {icon} } },
        Some(extra) => rsx! {
            Button {
                variant: ButtonVariant::Ghost, size: Size::Sm, aria_label: label, title, aria_pressed: pressed, on_click: move |_| on_toggle.call(()),
                {icon}
                {extra}
            }
        },
    }
}

#[component]
pub fn PanelRow(
    label: Element,
    description: Option<Element>,
    start_content: Option<Element>,
    end_content: Option<Element>,
    #[props(default = ItemAlign::Center)] align: ItemAlign,
    label_lines: Option<i64>,
    description_lines: Option<i64>,
    #[props(default)] is_selected: bool,
    #[props(default = "button")] role: &'static str,
    title: Option<String>,
    class: Option<String>,
    style: Option<String>,
    on_activate: Option<EventHandler<()>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let row = use_element();
    let click = use_callback(move |_: MouseEvent| on_activate.iter().for_each(|activate| activate.call(())));
    let press = use_callback(move |event: KeyboardEvent| {
        let on_row =
            event.native().and_then(|event| event.target()).zip(row.element()).is_some_and(|(target, row)| JsValue::from(target) == JsValue::from(row));
        let Some(activate) = on_activate.filter(|_| on_row) else { return };
        if event.key() == Key::Enter || event.key() == Key::Character(" ".to_owned()) {
            event.prevent_default();
            activate.call(());
        }
    });
    let mut attributes = attributes;
    let text = |name: &'static str, value: &str| Attribute::new(name, value.to_owned(), None, false);
    attributes.extend(title.map(|title| text("title", &title)));
    attributes.extend(on_activate.map(|_| text("tabindex", "0")));
    rsx! {
        Item {
            r#as: "div",
            density: ItemDensity::Compact,
            class: classes!("ss-panel-item", class),
            label,
            description,
            start_content,
            end_content,
            align,
            label_lines,
            description_lines,
            is_selected,
            style,
            reference: row,
            role: on_activate.map(|_| role.to_owned()),
            on_click: on_activate.map(|_| click),
            on_key_down: on_activate.map(|_| press),
            attributes,
        }
    }
}

#[component]
#[allow(non_snake_case)]
pub fn SessionExtensionDocks(session_id: String, is_running: bool) -> Element {
    let panels = use_session_panels();
    rsx! {
        for (id , Dock) in panels.iter().filter_map(|panel| Some((panel.id.clone(), panel.dock?))) {
            Dock {
                key: "{id}",
                session_id: session_id.clone(),
                is_running,
                open_panel: {
                    let session_id = session_id.clone();
                    move |()| panel_slot(&session_id).claim(&id)
                },
            }
        }
    }
}

#[component]
#[allow(non_snake_case)]
pub fn ExtensionPanel(session_id: String, is_running: bool, active: bool) -> Element {
    let panels = use_session_panels();
    let open = use_open_panel(&session_id);
    let Some(Panel) = panels.iter().find(|panel| Some(&panel.id) == open.as_ref()).map(|panel| panel.render) else { return VNode::empty() };
    rsx! {
        aside { class: "ss-review", Panel { session_id, is_running, active } }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Flag(bool);

    impl PanelSnapshot for Flag {
        fn is_open(&self) -> bool {
            self.0
        }

        fn set_open(&mut self, open: bool) {
            self.0 = open;
        }
    }

    #[test]
    fn 세션마다_패널은_하나만_열린다() {
        let (first, second) = (PanelState::new("하나", "first", Flag::default()), PanelState::new("하나", "second", Flag::default()));
        let other = PanelState::new("둘", "first", Flag::default());
        let calls = Rc::new(Cell::new(0));
        let counted = calls.clone();
        let _held = first.subscribe(move || counted.set(counted.get() + 1));
        first.show();
        other.show();
        second.toggle();
        assert_eq!((first.get(), second.get(), other.get(), calls.get()), (Flag(false), Flag(true), Flag(true), 2));
        assert_eq!(panel_slot("하나").get().as_deref(), Some("second"));
        close_open_session_panel("하나");
        assert_eq!((second.get(), panel_slot("하나").get()), (Flag(false), None));
        close_session_panel("둘", "second");
        assert_eq!(panel_slot("둘").get().as_deref(), Some("first"));
    }

    #[test]
    fn 세션별_상태는_한_번만_만든다() {
        let states = PerSession::new(|id| Rc::new(id.to_owned()));
        assert!(Rc::ptr_eq(&states.get("a"), &states.get("a")));
        assert_eq!(*states.get("b"), "b");
    }
}
