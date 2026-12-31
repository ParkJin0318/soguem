use dioxus::prelude::*;

use crate::effect::use_layout;
use crate::timer::use_interval;

pub fn use_now(interval_ms: u32) -> Signal<i64> {
    use_now_while(true, interval_ms)
}

pub fn use_now_while(active: bool, interval_ms: u32) -> Signal<i64> {
    let mut now = use_signal(jskit::time::now_ms);
    use_layout((active, interval_ms), move || {
        if active {
            now.set(jskit::time::now_ms());
        }
    });
    use_interval(active.then_some(interval_ms), move || now.set(jskit::time::now_ms()));
    now
}
