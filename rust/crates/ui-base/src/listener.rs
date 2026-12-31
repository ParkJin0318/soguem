use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use dioxus::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{AddEventListenerOptions, Event, EventTarget};

use crate::effect::{Cleanup, use_cleanup_slot};
use crate::element::{ElementRef, document, window};
use crate::scope::ScopeHandle;

#[derive(Clone, Copy, PartialEq)]
pub enum Target {
    Window,
    Document,
    Element(ElementRef),
}

impl Target {
    fn read(self) -> Option<EventTarget> {
        match self {
            Target::Window => Some(window().into()),
            Target::Document => Some(document().into()),
            Target::Element(element) => element.read().map(Into::into),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ListenerOptions {
    pub capture: bool,
    pub passive: Option<bool>,
}

#[must_use]
pub struct Listener {
    target: EventTarget,
    event: &'static str,
    capture: bool,
    closure: Closure<dyn Fn(Event)>,
}

impl Listener {
    pub fn detach(self) {
        drop(self);
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let _ = self.target.remove_event_listener_with_callback_and_bool(self.event, self.closure.as_ref().unchecked_ref(), self.capture);
    }
}

pub fn listen(target: &EventTarget, event: &'static str, options: ListenerOptions, handler: impl Fn(Event) + 'static) -> Listener {
    let scope = ScopeHandle::current();
    let closure = Closure::<dyn Fn(Event)>::new(move |event: Event| scope.run(|| handler(event)));
    let init = AddEventListenerOptions::new();
    init.set_capture(options.capture);
    if let Some(passive) = options.passive {
        init.set_passive(passive);
    }
    let _ = target.add_event_listener_with_callback_and_add_event_listener_options(event, closure.as_ref().unchecked_ref(), &init);
    Listener { target: target.clone(), event, capture: options.capture, closure }
}

pub(crate) struct Latest<T> {
    handler: RefCell<Box<dyn FnMut(T)>>,
    waiting: RefCell<VecDeque<T>>,
}

impl<T: 'static> Latest<T> {
    fn set(&self, handler: impl FnMut(T) + 'static) {
        *self.handler.borrow_mut() = Box::new(handler);
    }

    pub(crate) fn call(&self, value: T) {
        let Ok(mut handler) = self.handler.try_borrow_mut() else {
            self.waiting.borrow_mut().push_back(value);
            return;
        };
        handler(value);
        loop {
            let next = self.waiting.borrow_mut().pop_front();
            let Some(next) = next else { return };
            handler(next);
        }
    }
}

pub(crate) fn use_latest<T: 'static>(handler: impl FnMut(T) + 'static) -> Rc<Latest<T>> {
    let latest = use_hook(|| Rc::new(Latest { handler: RefCell::new(Box::new(|_| {})), waiting: RefCell::default() }));
    latest.set(handler);
    latest
}

pub(crate) fn use_attached<D: PartialEq + Clone + 'static>(target: Target, deps: D, attach: impl Fn(EventTarget, D) -> Option<Cleanup> + 'static) {
    let slot = use_cleanup_slot();
    use_effect(use_reactive(&(target, deps), move |(target, deps)| {
        let node = target.read();
        slot.replace(|| attach(node?, deps));
    }));
}

pub fn use_listener(target: Target, event: &'static str, capture: bool, handler: impl FnMut(Event) + 'static) {
    use_listener_with(target, event, ListenerOptions { capture, passive: None }, handler);
}

pub fn use_listener_with(target: Target, event: &'static str, options: ListenerOptions, handler: impl FnMut(Event) + 'static) {
    use_listener_when(true, target, event, options, handler);
}

pub fn use_listener_when(active: bool, target: Target, event: &'static str, options: ListenerOptions, handler: impl FnMut(Event) + 'static) {
    let latest = use_latest(handler);
    use_attached(target, (active, event, options), move |node, (active, event, options)| {
        if !active {
            return None;
        }
        let latest = latest.clone();
        let listener = listen(&node, event, options, move |event| latest.call(event));
        Some(Box::new(move || listener.detach()))
    });
}
