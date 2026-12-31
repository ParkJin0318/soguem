use std::cell::RefCell;
use std::collections::HashMap;

use dioxus::prelude::*;
use gloo_timers::callback::{Interval, Timeout};
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;

use crate::element::window;
use crate::listener::use_latest;
use crate::scope::ScopeHandle;

#[derive(Clone, Copy, PartialEq)]
pub struct Timer(CopyValue<Option<Timeout>>);

impl Timer {
    pub fn set(&self, ms: u32, f: impl FnOnce() + 'static) {
        let scope = ScopeHandle::current();
        let mut slot = self.0;
        slot.set(Some(Timeout::new(ms, move || scope.run(f))));
    }

    pub fn clear(&self) {
        let mut slot = self.0;
        slot.set(None);
    }
}

pub fn use_timer() -> Timer {
    use_hook(|| Timer(CopyValue::new(None)))
}

pub fn use_interval(ms: Option<u32>, tick: impl FnMut() + 'static) {
    let mut tick = tick;
    let latest = use_latest(move |()| tick());
    crate::effect::use_layout(ms, move || {
        let interval = ms.map(|ms| {
            let scope = ScopeHandle::current();
            Interval::new(ms, move || scope.run(|| latest.call(())))
        });
        move || drop(interval)
    });
}

pub fn after(ms: u32, f: impl FnOnce() + 'static) {
    Timeout::new(ms, ScopeHandle::current().once(f)).forget();
}

pub async fn sleep(ms: u32) {
    gloo_timers::future::TimeoutFuture::new(ms).await;
}

pub fn interval_ticks(ms: u32) -> gloo_timers::future::IntervalStream {
    gloo_timers::future::IntervalStream::new(ms)
}

thread_local! {
    static FRAMES: RefCell<HashMap<i32, Closure<dyn FnMut(f64)>>> = RefCell::default();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame(i32);

impl Frame {
    pub fn cancel(self) {
        let _ = window().cancel_animation_frame(self.0);
        let dropped = FRAMES.with_borrow_mut(|frames| frames.remove(&self.0));
        drop(dropped);
    }
}

pub fn frame(f: impl FnOnce() + 'static) -> Frame {
    frame_at(move |_| f())
}

pub fn frame_at(f: impl FnOnce(f64) + 'static) -> Frame {
    use std::cell::Cell;
    use std::rc::Rc;
    let id = Rc::new(Cell::new(0));
    let at = Rc::new(Cell::new(0.0));
    let run = ScopeHandle::current().once({
        let at = at.clone();
        move || f(at.get())
    });
    let own = id.clone();
    let closure = Closure::once(move |time: f64| {
        let done = FRAMES.with_borrow_mut(|frames| frames.remove(&own.get()));
        at.set(time);
        run();
        drop(done);
    });
    let handle = window().request_animation_frame(closure.as_ref().unchecked_ref()).unwrap_or_default();
    id.set(handle);
    FRAMES.with_borrow_mut(|frames| frames.insert(handle, closure));
    Frame(handle)
}
