use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use indexmap::IndexMap;

use crate::effect::{Cleanup, IntoCleanup};
use crate::scope::ScopeHandle;

#[must_use]
#[derive(Default)]
pub struct Subscription(Option<Cleanup>);

impl Subscription {
    pub fn new(stop: impl FnOnce() + 'static) -> Self {
        Subscription(Some(Box::new(stop)))
    }

    pub fn stop(self) {
        drop(self);
    }

    pub fn keep(mut self) {
        std::mem::forget(self.0.take());
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}

impl IntoCleanup for Subscription {
    fn into_cleanup(self) -> Option<Cleanup> {
        Some(Box::new(move || self.stop()))
    }
}

type Handler<T> = Rc<dyn Fn(&T)>;

pub struct Listeners<T: ?Sized> {
    next: Cell<u64>,
    entries: RefCell<IndexMap<u64, Handler<T>>>,
}

impl<T: ?Sized> Default for Listeners<T> {
    fn default() -> Self {
        Listeners { next: Cell::new(0), entries: RefCell::default() }
    }
}

impl<T: ?Sized + 'static> Listeners<T> {
    pub fn add(self: &Rc<Self>, listener: impl Fn(&T) + 'static) -> Subscription {
        let id = self.next.replace(self.next.get() + 1);
        self.entries.borrow_mut().insert(id, Rc::new(listener));
        let list = Rc::downgrade(self);
        Subscription::new(move || {
            let removed = list.upgrade().and_then(|list| list.entries.borrow_mut().shift_remove(&id));
            drop(removed);
        })
    }

    pub fn emit(&self, value: &T) {
        let ids: Vec<u64> = self.entries.borrow().keys().copied().collect();
        for id in ids {
            let listener = self.entries.borrow().get(&id).cloned();
            if let Some(listener) = listener {
                listener(value);
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.borrow().is_empty()
    }
}

pub type Notify = Rc<dyn Fn()>;

pub fn use_external_store<T: PartialEq + 'static>(subscribe: impl FnOnce(Notify) -> Subscription, read: impl Fn() -> T + 'static) -> ReadSignal<T> {
    let (value, _held) = use_hook(|| {
        let signal = Signal::new(read());
        let scope = ScopeHandle::current();
        let held = subscribe(Rc::new(move || {
            scope.run(|| {
                let next = read();
                if *signal.peek() != next {
                    let mut signal = signal;
                    signal.set(next);
                }
            });
        }));
        (ReadSignal::new(signal), Rc::new(held))
    });
    value
}
