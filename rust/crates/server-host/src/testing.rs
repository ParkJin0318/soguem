use std::cell::RefCell;
use std::rc::Rc;

use httpkit::Handler;
use indexmap::IndexMap;
use jskit::rt::{LocalFuture, ready};
use jskit::{Result, Value, bail, err, json};
use serde::Serialize;
use serde::de::DeserializeOwned;
use shared_protocol::{CLI_INTENT_PREFIX, CliCall, Intent};

use crate::host::daemon::{HostServer, IntentHandler, StreamHandler};

#[derive(Clone, Debug, PartialEq)]
pub struct Sent {
    pub topic: String,
    pub value: Value,
}

#[derive(Default)]
pub struct FakeServer {
    published: RefCell<Vec<Sent>>,
    emitted: RefCell<Vec<Sent>>,
    intents: RefCell<IndexMap<String, IntentHandler>>,
    streams: RefCell<IndexMap<String, StreamHandler>>,
    routes: RefCell<IndexMap<String, Handler>>,
}

impl FakeServer {
    pub fn new() -> Rc<Self> {
        Rc::new(Self::default())
    }

    pub fn published(&self) -> Vec<Sent> {
        self.published.borrow().clone()
    }

    pub fn emitted(&self) -> Vec<Sent> {
        self.emitted.borrow().clone()
    }

    pub fn clear(&self) {
        self.published.borrow_mut().clear();
        self.emitted.borrow_mut().clear();
    }

    pub fn last(&self, topic: &str) -> Option<Value> {
        self.published.borrow().iter().rev().find(|entry| entry.topic == topic).map(|entry| entry.value.clone())
    }

    pub fn last_as<T: DeserializeOwned>(&self, topic: &str) -> Option<T> {
        self.last(topic).map(|value| serde_json::from_value(value).expect("the published value has the asked type"))
    }

    pub fn count(&self, topic: &str) -> usize {
        self.published.borrow().iter().filter(|entry| entry.topic == topic).count()
    }

    pub fn intent_names(&self) -> Vec<String> {
        self.intents.borrow().keys().cloned().collect()
    }

    pub fn stream(&self, name: &str) -> Option<StreamHandler> {
        self.streams.borrow().get(name).cloned()
    }

    pub fn route(&self, prefix: &str) -> Option<Handler> {
        self.routes.borrow().get(prefix).cloned()
    }

    pub fn call(&self, name: &str, args: Option<Value>) -> LocalFuture<Result<Value>> {
        self.call_with(name, args, None)
    }

    pub fn call_cli(&self, operation: &str, args: Option<Value>, call: Option<CliCall>) -> LocalFuture<Result<Value>> {
        self.call_with(&format!("{CLI_INTENT_PREFIX}{operation}"), args, call)
    }

    pub async fn ask<I: Intent>(&self, args: &I::Args) -> Result<I::Result> {
        Ok(serde_json::from_value(self.call(I::NAME, Some(json::to_value(args))).await?)?)
    }

    pub async fn ask_as<T: DeserializeOwned>(&self, name: &str, args: &(impl Serialize + ?Sized)) -> Result<T> {
        Ok(serde_json::from_value(self.call(name, Some(json::to_value(args))).await?)?)
    }

    fn call_with(&self, name: &str, args: Option<Value>, call: Option<CliCall>) -> LocalFuture<Result<Value>> {
        let handler = self.intents.borrow().get(name).cloned();
        match handler {
            Some(handler) => handler(args, call),
            None => ready(Err(err!("no intent {name}"))),
        }
    }
}

fn sent(topic: &str, text: &str) -> Sent {
    Sent { topic: topic.to_owned(), value: json::parse(text).expect("the host sends JSON") }
}

fn register<T>(table: &RefCell<IndexMap<String, T>>, name: &str, handler: T) -> Result<()> {
    if table.borrow().contains_key(name) {
        bail!("dup {name}");
    }
    table.borrow_mut().insert(name.to_owned(), handler);
    Ok(())
}

impl HostServer for FakeServer {
    fn publish(&self, topic: &str, json: &Rc<str>) {
        self.published.borrow_mut().push(sent(topic, json));
    }

    fn emit(&self, topic: &str, json: &Rc<str>) {
        self.emitted.borrow_mut().push(sent(topic, json));
    }

    fn register_intent(&self, name: &str, handler: IntentHandler) -> Result<()> {
        register(&self.intents, name, handler)
    }

    fn register_stream(&self, name: &str, handler: StreamHandler) -> Result<()> {
        register(&self.streams, name, handler)
    }

    fn register_route(&self, prefix: &str, handler: Handler) -> Result<()> {
        register(&self.routes, prefix, handler)
    }
}
