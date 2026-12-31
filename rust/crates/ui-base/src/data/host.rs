use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::prelude::*;
use futures::future::LocalBoxFuture;
use jskit::{Result, Value};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::daemon_client::{ConnectionStatus, DaemonClient};
use super::{Notify, Payload, Reply, Subscription, use_external_store};
use crate::effect::use_layout;
use crate::listener::use_latest;
use crate::scope::ScopeHandle;

pub trait CoreTransport {
    fn state(&self, topic: &str) -> Option<Payload>;
    fn subscribe(&self, topic: &str, listener: Rc<dyn Fn()>) -> Subscription;
    fn on_event(&self, topic: &str, listener: Rc<dyn Fn(&Payload)>) -> Subscription;
    fn status(&self) -> ConnectionStatus;
    fn on_status(&self, listener: Rc<dyn Fn()>) -> Subscription;
    fn intent(&self, name: &str, args: Value, key: Option<&str>) -> Reply;
    fn is_pending(&self, key: &str) -> bool;
    fn open_stream(&self, _name: &str, _params: &[(&str, &str)]) -> Option<web_sys::WebSocket> {
        None
    }
    fn daemon_client(&self) -> Option<DaemonClient> {
        None
    }
}

pub(super) struct CoreInner {
    pub(super) transport: Rc<dyn CoreTransport>,
    pub(super) topics: RefCell<HashMap<(TypeId, String), Rc<dyn Any>>>,
    pub(super) spare: RefCell<HashMap<TypeId, Rc<dyn Any>>>,
}

#[derive(Clone, Copy)]
pub struct Core(pub(super) &'static CoreInner);

impl PartialEq for Core {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.0, other.0)
    }
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Core({})", self.status())
    }
}

pub(crate) fn log_failure(what: &str, error: &jskit::Error) {
    #[cfg(target_arch = "wasm32")]
    web_sys::console::error_1(&format!("{what}: {error}").into());
    #[cfg(not(target_arch = "wasm32"))]
    eprintln!("{what}: {error}");
}

impl Core {
    pub fn new(transport: impl CoreTransport + 'static) -> Self {
        Core(Box::leak(Box::new(CoreInner { transport: Rc::new(transport), topics: RefCell::default(), spare: RefCell::default() })))
    }

    pub fn state<T: DeserializeOwned + 'static>(&self, topic: impl AsRef<str>) -> Option<T> {
        let topic = topic.as_ref();
        let payload = self.0.transport.state(topic)?;
        payload.parse().inspect_err(|error| log_failure(topic, error)).ok()
    }

    pub fn payload(&self, topic: impl AsRef<str>) -> Option<Payload> {
        self.0.transport.state(topic.as_ref())
    }

    pub fn subscribe(&self, topic: impl AsRef<str>, listener: impl Fn() + 'static) -> Subscription {
        self.0.transport.subscribe(topic.as_ref(), Rc::new(listener))
    }

    pub fn on_event<T: DeserializeOwned + 'static>(&self, topic: impl AsRef<str>, listener: impl Fn(T) + 'static) -> Subscription {
        let name = topic.as_ref().to_owned();
        self.0.transport.on_event(
            topic.as_ref(),
            Rc::new(move |payload| match payload.parse::<T>() {
                Ok(value) => listener(value),
                Err(error) => log_failure(&name, &error),
            }),
        )
    }

    pub fn status(&self) -> ConnectionStatus {
        self.0.transport.status()
    }

    pub fn on_status(&self, listener: impl Fn() + 'static) -> Subscription {
        self.0.transport.on_status(Rc::new(listener))
    }

    pub fn intent(&self, name: impl AsRef<str>, args: impl Serialize, key: Option<&str>) -> Reply {
        self.0.transport.intent(name.as_ref(), jskit::json::to_value(args), key)
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.0.transport.is_pending(key)
    }

    pub fn open_stream(&self, name: impl AsRef<str>, params: &[(&str, &str)]) -> Option<web_sys::WebSocket> {
        self.0.transport.open_stream(name.as_ref(), params)
    }

    pub fn daemon_client(&self) -> Option<DaemonClient> {
        self.0.transport.daemon_client()
    }

    pub fn intents(&self) -> Intents {
        Intents(*self)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct UIHost {
    pub core: Core,
    pub show_meeting: Callback<String>,
}

#[component]
pub fn UIHostProvider(host: UIHost, children: Element) -> Element {
    let mut shared = use_context_provider(|| Signal::new(host));
    if *shared.peek() != host {
        shared.set(host);
    }
    children
}

pub fn use_ui_host() -> UIHost {
    let shared = use_hook(try_consume_context::<Signal<UIHost>>);
    shared.map(|shared| shared()).expect("UIHostProvider 밖에서 화면을 그렸습니다")
}

pub fn use_core() -> Core {
    let shared = use_hook(try_consume_context::<Signal<UIHost>>);
    shared.map(|shared| shared().core).expect("UIHostProvider 밖에서 데몬을 읽었습니다")
}

pub fn use_connection_status() -> ReadSignal<ConnectionStatus> {
    let core = use_core();
    use_external_store(|changed: Notify| core.on_status(move || changed()), move || core.status())
}

#[derive(Clone, Copy, PartialEq)]
pub struct Intents(Core);

impl Intents {
    pub fn core(&self) -> Core {
        self.0
    }

    pub fn send(&self, name: impl AsRef<str>, args: impl Serialize) {
        self.watch(name.as_ref(), args, None);
    }

    pub fn send_keyed(&self, name: impl AsRef<str>, args: impl Serialize, key: &str) {
        self.watch(name.as_ref(), args, Some(key));
    }

    fn watch(&self, name: &str, args: impl Serialize, key: Option<&str>) {
        let label = name.to_owned();
        self.0.intent(name, args, key).on_settle(move |result| {
            if let Err(error) = result {
                log_failure(&label, error);
            }
        });
    }

    pub fn call<R: DeserializeOwned + 'static>(&self, name: impl AsRef<str>, args: impl Serialize) -> LocalBoxFuture<'static, Result<R>> {
        Box::pin(parsed(self.0.intent(name, args, None)))
    }

    pub fn call_keyed<R: DeserializeOwned + 'static>(&self, name: impl AsRef<str>, args: impl Serialize, key: &str) -> LocalBoxFuture<'static, Result<R>> {
        Box::pin(parsed(self.0.intent(name, args, Some(key))))
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.0.is_pending(key)
    }
}

async fn parsed<R: DeserializeOwned + 'static>(reply: Reply) -> Result<R> {
    reply.await?.parse()
}

pub fn use_intent() -> Intents {
    Intents(use_core())
}

#[derive(Clone, PartialEq)]
pub struct KeyedIntent {
    intents: Intents,
    name: String,
    key: String,
    pub pending: bool,
}

impl KeyedIntent {
    pub fn run<R: DeserializeOwned + 'static>(&self, args: impl Serialize) -> LocalBoxFuture<'static, Result<R>> {
        self.intents.call_keyed(&self.name, args, &self.key)
    }

    pub fn send(&self, args: impl Serialize) {
        self.intents.send_keyed(&self.name, args, &self.key);
    }
}

pub fn use_pending(key: impl Into<String>) -> bool {
    let core = use_core();
    let key: String = key.into();
    let changes = use_signal(|| 0u32);
    let _changes = changes();
    let pending = core.is_pending(&key);
    use_layout((core, key.clone()), move || {
        let scope = ScopeHandle::current();
        let last = Cell::new(pending);
        core.on_status(move || {
            let now = core.is_pending(&key);
            if last.replace(now) != now {
                scope.run(|| {
                    let mut changes = changes;
                    changes += 1;
                });
            }
        })
    });
    pending
}

pub fn use_keyed_intent(name: impl Into<String>, key: impl Into<String>) -> KeyedIntent {
    let (name, key) = (name.into(), key.into());
    let intents = use_intent();
    let pending = use_pending(key.clone());
    KeyedIntent { intents, name, key, pending }
}

pub fn use_core_event<T: DeserializeOwned + 'static>(topic: impl AsRef<str>, handler: impl FnMut(T) + 'static) {
    let core = use_core();
    let latest = use_latest(handler);
    let topic = topic.as_ref().to_owned();
    use_layout((core, topic.clone()), move || {
        let scope = ScopeHandle::current();
        core.on_event(topic, move |value: T| scope.run(|| latest.call(value)))
    });
}
