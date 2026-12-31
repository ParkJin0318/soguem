use std::any::TypeId;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::prelude::*;
use serde::de::DeserializeOwned;

use super::host::{Core, use_core};
use super::listeners::Subscription;
use crate::scope::ScopeHandle;

struct Slot<T: 'static> {
    value: Signal<Option<T>>,
    reader: ReadSignal<Option<T>>,
}

impl<T: 'static> Clone for Slot<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Slot<T> {}

type Spare<T> = RefCell<Vec<Slot<T>>>;

struct Entry<T: 'static> {
    slot: Slot<T>,
    users: Cell<usize>,
    _changes: Subscription,
}

struct Lease<T: 'static> {
    core: Core,
    topic: String,
    entry: Rc<Entry<T>>,
}

impl<T: DeserializeOwned + 'static> Lease<T> {
    fn take(core: Core, topic: &str) -> Self {
        let key = (TypeId::of::<T>(), topic.to_owned());
        let known = core.0.topics.borrow().get(&key).cloned();
        let entry = known.and_then(|entry| entry.downcast::<Entry<T>>().ok()).unwrap_or_else(|| {
            let entry = Rc::new(open(core, topic));
            core.0.topics.borrow_mut().insert(key, entry.clone());
            entry
        });
        entry.users.set(entry.users.get() + 1);
        Lease { core, topic: topic.to_owned(), entry }
    }
}

fn open<T: DeserializeOwned + 'static>(core: Core, topic: &str) -> Entry<T> {
    let value = core.state::<T>(topic);
    let spare = core.0.spare.borrow().get(&TypeId::of::<T>()).cloned();
    let spare = spare.and_then(|spare| spare.downcast::<Spare<T>>().ok()).and_then(|spare| spare.borrow_mut().pop());
    let root = ScopeHandle::root();
    let slot = match spare {
        Some(mut slot) => {
            slot.value.set(value);
            slot
        }
        None => root.run(|| {
            let value = Signal::new(value);
            Slot { value, reader: ReadSignal::new(value) }
        }),
    };
    let (signal, name) = (slot.value, topic.to_owned());
    let changes = core.subscribe(topic, move || {
        let next = core.state::<T>(&name);
        root.run(|| {
            let mut signal = signal;
            signal.set(next);
        });
    });
    Entry { slot, users: Cell::new(0), _changes: changes }
}

impl<T: 'static> Drop for Lease<T> {
    fn drop(&mut self) {
        self.entry.users.set(self.entry.users.get() - 1);
        if self.entry.users.get() > 0 {
            return;
        }
        let kind = TypeId::of::<T>();
        let closed = self.core.0.topics.borrow_mut().remove(&(kind, std::mem::take(&mut self.topic)));
        drop(closed);
        let mut slot = self.entry.slot;
        slot.value.set(None);
        let spare = self.core.0.spare.borrow_mut().entry(kind).or_insert_with(|| Rc::new(Spare::<T>::default())).clone();
        if let Ok(spare) = spare.downcast::<Spare<T>>() {
            spare.borrow_mut().push(slot);
        }
    }
}

pub fn use_topic<T: DeserializeOwned + 'static>(topic: impl AsRef<str>) -> ReadSignal<Option<T>> {
    let core = use_core();
    let topic = topic.as_ref();
    let held = use_hook(|| Rc::new(RefCell::new(None::<Lease<T>>)));
    let kept = held.borrow().as_ref().filter(|lease| lease.core == core && lease.topic == topic).map(|lease| lease.entry.slot.reader);
    kept.unwrap_or_else(|| {
        let lease = Lease::take(core, topic);
        let reader = lease.entry.slot.reader;
        let previous = held.borrow_mut().replace(lease);
        drop(previous);
        reader
    })
}
