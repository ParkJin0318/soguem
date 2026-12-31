use dioxus::prelude::*;
use js_sys::Array;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{MutationObserver, MutationObserverInit};

use crate::data::{Notify, Subscription, use_external_store};
use crate::element::document_element;

fn subscribe(changed: Notify) -> Subscription {
    let closure = Closure::<dyn Fn()>::new(move || changed());
    let Ok(observer) = MutationObserver::new(closure.as_ref().unchecked_ref()) else { return Subscription::default() };
    let watched = MutationObserverInit::new();
    watched.set_attributes(true);
    watched.set_attribute_filter(&Array::of1(&"data-window-idle".into()));
    let _ = observer.observe_with_options(&document_element(), &watched);
    Subscription::new(move || {
        observer.disconnect();
        drop(closure);
    })
}

pub fn use_window_front() -> ReadSignal<bool> {
    use_external_store(subscribe, || !document_element().has_attribute("data-window-idle"))
}
