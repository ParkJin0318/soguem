use std::cell::{Cell, RefCell};
use std::future::{Future, poll_fn};
use std::task::Poll;

use dioxus::core::{Runtime, ScopeId, queue_effect};
use dioxus::prelude::*;
use dioxus::web::Config;
use wasm_bindgen::JsCast;
use web_sys::{Event, FocusOptions, HtmlElement};

use crate::element::{active_element, document};
use crate::listener::{ListenerOptions, listen};

const ROOT_NAME: &str = "root";

thread_local! {
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static REFOCUSING: Cell<bool> = const { Cell::new(false) };
    static MOVED: RefCell<Option<HtmlElement>> = const { RefCell::new(None) };
}

fn is_commit() -> bool {
    RUNNING.get() && Runtime::try_current().is_none()
}

fn refocus() {
    let Some(moved) = MOVED.take().filter(|moved| moved.is_connected()) else { return };
    if active_element().is_some_and(|active| document().body().as_ref() != Some(&active)) {
        return;
    }
    let options = FocusOptions::new();
    options.set_prevent_scroll(true);
    unheard(|| {
        let _ = moved.focus_with_options(&options);
    });
}

pub(crate) fn unheard(f: impl FnOnce()) {
    let outer = REFOCUSING.replace(true);
    f();
    REFOCUSING.set(outer);
}

pub fn launch(root: VirtualDom) {
    let runtime = root.runtime();
    if let Some(node) = document().get_element_by_id(ROOT_NAME) {
        let direct = ["blur", "focus"].map(|name| {
            let runtime = runtime.clone();
            listen(&node, name, ListenerOptions { capture: true, passive: None }, move |event| {
                if is_commit() && event.type_() == "blur" {
                    MOVED.set(event.target().and_then(|target| target.dyn_into().ok()));
                    runtime.in_scope(ScopeId::ROOT, || queue_effect(refocus));
                    event.stop_propagation();
                } else if is_commit() || REFOCUSING.get() {
                    event.stop_propagation();
                }
            })
        });
        let bubbling = ["focusout", "focusin"].map(|name| {
            listen(&node, name, ListenerOptions::default(), move |event| {
                if is_commit() || REFOCUSING.get() {
                    event.stop_immediate_propagation();
                    let _ = Event::new(name).and_then(|event| document().dispatch_event(&event));
                }
            })
        });
        std::mem::forget((direct, bubbling));
    }
    let mut run = Box::pin(dioxus::web::run(root, Config::new().rootname(ROOT_NAME)));
    wasm_bindgen_futures::spawn_local(poll_fn(move |context| {
        RUNNING.set(true);
        let _ = run.as_mut().poll(context);
        RUNNING.set(false);
        Poll::Pending
    }));
}
