use dioxus::prelude::*;
use indexmap::IndexSet;
use serde::Serialize;
use serde_json::Value;

use crate::effect::use_layout;
use crate::storage;

pub fn read_stored(key: &str) -> Option<Value> {
    serde_json::from_str(&storage::get(key)?).ok()
}

pub fn write_stored(key: &str, value: &(impl Serialize + ?Sized)) {
    storage::set(key, &jskit::json::stringify(value));
}

pub fn read_stored_strings(key: &str) -> Vec<String> {
    let Some(Value::Array(entries)) = read_stored(key) else { return Vec::new() };
    entries.into_iter().filter_map(|entry| if let Value::String(text) = entry { Some(text) } else { None }).collect()
}

pub fn read_stored_flag(key: &str, fallback: bool) -> bool {
    storage::get(key).map_or(fallback, |stored| stored == "1")
}

fn write_stored_flag(key: &str, on: bool) {
    storage::set(key, if on { "1" } else { "0" });
}

#[derive(Clone, Copy, PartialEq)]
pub struct StoredFlag(Signal<bool>);

impl StoredFlag {
    pub fn get(&self) -> bool {
        *self.0.read()
    }

    pub fn toggle(&self) {
        let next = !*self.0.peek();
        self.set(next);
    }

    pub fn set(&self, on: bool) {
        let mut value = self.0;
        value.set(on);
    }
}

pub fn use_external_stored_flag(key: &str) -> StoredFlag {
    let value = use_signal(|| read_stored_flag(key, false));
    let (key, on) = (key.to_owned(), value());
    use_layout((key.clone(), on), move || write_stored_flag(&key, on));
    StoredFlag(value)
}

#[derive(Clone, Copy, PartialEq)]
pub struct StoredSet {
    key: CopyValue<String>,
    values: Signal<IndexSet<String>>,
}

impl StoredSet {
    pub fn values(&self) -> ReadableRef<'_, Signal<IndexSet<String>>> {
        self.values.read()
    }

    pub fn has(&self, member: &str) -> bool {
        self.values.read().contains(member)
    }

    fn change(&self, edit: impl FnOnce(&mut IndexSet<String>)) {
        let mut next = self.values.peek().clone();
        edit(&mut next);
        write_stored(&self.key.peek(), &next);
        let mut values = self.values;
        values.set(next);
    }

    pub fn toggle(&self, member: &str) {
        self.change(|next| {
            if !next.shift_remove(member) {
                next.insert(member.to_owned());
            }
        });
    }

    pub fn set_all<S: AsRef<str>>(&self, members: &[S], on: bool) {
        self.change(|next| {
            for member in members {
                if on {
                    next.insert(member.as_ref().to_owned());
                } else {
                    next.shift_remove(member.as_ref());
                }
            }
        });
    }
}

pub fn use_external_stored_set(key: &str) -> StoredSet {
    let values = use_signal(|| read_stored_strings(key).into_iter().collect());
    let mut known = use_hook(|| CopyValue::new(key.to_owned()));
    if *known.peek() != key {
        known.set(key.to_owned());
    }
    StoredSet { key: known, values }
}
