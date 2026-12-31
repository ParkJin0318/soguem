use std::cell::Cell;

use dioxus::prelude::*;

thread_local! {
    static NEXT: Cell<u32> = const { Cell::new(0) };
}

pub fn next_id() -> String {
    let next = NEXT.get() + 1;
    NEXT.set(next);
    format!("sg-{next}")
}

pub fn use_id() -> String {
    use_hook(next_id)
}
