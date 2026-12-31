use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use indexmap::IndexMap;
use jskit::{Error, Value};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use super::host::CoreTransport;
use super::{BrowserSockets, Listeners, Payload, Reply, Subscription};
pub use crate::shell::DaemonEndpoint;

#[derive(Clone, Debug, PartialEq)]
pub enum ClientEndpoint {
    Daemon(DaemonEndpoint),
    Url(String),
}

impl From<DaemonEndpoint> for ClientEndpoint {
    fn from(endpoint: DaemonEndpoint) -> Self {
        ClientEndpoint::Daemon(endpoint)
    }
}

fn is_component_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte)
}

fn is_form_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"-_.*".contains(&byte)
}

fn encode(text: &str, keeps: fn(u8) -> bool, space: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b' ' => out.push_str(space),
            _ if keeps(byte) => out.push(byte.into()),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn encode_uri_component(text: &str) -> String {
    encode(text, is_component_byte, "%20")
}

fn encode_form(text: &str) -> String {
    encode(text, is_form_byte, "+")
}

impl ClientEndpoint {
    pub fn socket_url(&self) -> String {
        match self {
            ClientEndpoint::Url(url) => url.clone(),
            ClientEndpoint::Daemon(DaemonEndpoint { port, token }) => format!("ws://127.0.0.1:{port}/?token={}", encode_uri_component(token)),
        }
    }
}

jskit::string_enum! {
    pub enum ConnectionStatus { Idle = "idle", Connecting = "connecting", Open = "open", Down = "down" }
}

const RECONNECT_DELAYS: [u32; 5] = [200, 500, 1000, 2000, 5000];
const STREAM_PATH: &str = "/stream/";

pub trait ClientSocket {
    fn is_open(&self) -> bool;
    fn send(&self, text: &str);
    fn close(&self);
}

pub struct SocketEvents {
    pub open: Box<dyn Fn()>,
    pub message: Box<dyn Fn(&str)>,
    pub close: Box<dyn Fn()>,
}

pub trait SocketPlatform {
    fn open(&self, url: &str, events: SocketEvents) -> Rc<dyn ClientSocket>;
    fn after(&self, ms: u32, run: Box<dyn FnOnce()>) -> Subscription;
    fn uuid(&self) -> String;
}

#[derive(Clone, Debug)]
pub enum Incoming {
    State { topic: String, rev: i64, value: Payload },
    Event { topic: String, value: Payload },
    Reply { id: String, result: Result<Payload, String> },
}

#[derive(Deserialize)]
struct Wire<'a> {
    #[serde(borrow)]
    r#type: std::borrow::Cow<'a, str>,
    #[serde(default)]
    topic: String,
    #[serde(default)]
    rev: f64,
    #[serde(default)]
    id: String,
    #[serde(default)]
    ok: bool,
    #[serde(default)]
    error: String,
    #[serde(borrow, default)]
    value: Option<&'a RawValue>,
}

impl Incoming {
    pub fn parse(text: &str) -> Option<Self> {
        let wire: Wire<'_> = serde_json::from_str(text).ok()?;
        let value = wire.value.map_or_else(Payload::null, |raw| Payload::Text(raw.get().into()));
        match &*wire.r#type {
            "state" => Some(Incoming::State { topic: wire.topic, rev: wire.rev as i64, value }),
            "event" => Some(Incoming::Event { topic: wire.topic, value }),
            "reply" => Some(Incoming::Reply { id: wire.id, result: if wire.ok { Ok(value) } else { Err(wire.error) } }),
            _ => None,
        }
    }
}

#[derive(Serialize)]
struct IntentText<'a> {
    r#type: &'static str,
    id: &'a str,
    name: &'a str,
    args: &'a Value,
}

struct Outstanding {
    text: String,
    reply: Reply,
}

struct Known {
    rev: i64,
    value: Payload,
}

type Gate = Box<dyn Fn(&Incoming) -> bool>;
type IntentAnswer = Rc<dyn Fn(&str, &Value) -> Option<Reply>>;
type StreamAnswer = Rc<dyn Fn(&str, &[(&str, &str)]) -> Option<web_sys::WebSocket>>;

struct Inner {
    platform: Box<dyn SocketPlatform>,
    status: Cell<ConnectionStatus>,
    endpoint: RefCell<Option<ClientEndpoint>>,
    socket: RefCell<Option<Rc<dyn ClientSocket>>>,
    generation: Cell<u64>,
    attempts: Cell<usize>,
    closed: Cell<bool>,
    retry: RefCell<Subscription>,
    topics: RefCell<IndexMap<String, Known>>,
    topic_listeners: RefCell<IndexMap<String, Rc<Listeners<()>>>>,
    event_listeners: RefCell<IndexMap<String, Rc<Listeners<Payload>>>>,
    status_listeners: Rc<Listeners<()>>,
    outstanding: RefCell<IndexMap<String, Outstanding>>,
    pending_keys: RefCell<IndexMap<String, Reply>>,
    gates: RefCell<Vec<Rc<Gate>>>,
    keeps_revisions: Cell<bool>,
    intent_answers: RefCell<Vec<IntentAnswer>>,
    stream_answers: RefCell<Vec<StreamAnswer>>,
}

#[derive(Clone)]
pub struct DaemonClient(Rc<Inner>);

pub type CoreClient = DaemonClient;
pub type CoreEndpoint = DaemonEndpoint;

impl Default for DaemonClient {
    fn default() -> Self {
        DaemonClient::new()
    }
}

impl DaemonClient {
    pub fn new() -> Self {
        DaemonClient::with_platform(BrowserSockets)
    }

    pub fn with_platform(platform: impl SocketPlatform + 'static) -> Self {
        DaemonClient(Rc::new(Inner {
            platform: Box::new(platform),
            status: Cell::new(ConnectionStatus::Idle),
            endpoint: RefCell::default(),
            socket: RefCell::default(),
            generation: Cell::new(0),
            attempts: Cell::new(0),
            closed: Cell::new(false),
            retry: RefCell::default(),
            topics: RefCell::default(),
            topic_listeners: RefCell::default(),
            event_listeners: RefCell::default(),
            status_listeners: Rc::default(),
            outstanding: RefCell::default(),
            pending_keys: RefCell::default(),
            gates: RefCell::default(),
            keeps_revisions: Cell::new(false),
            intent_answers: RefCell::default(),
            stream_answers: RefCell::default(),
        }))
    }

    pub fn status(&self) -> ConnectionStatus {
        self.0.status.get()
    }

    pub fn connect(&self, endpoint: impl Into<ClientEndpoint>) {
        let endpoint = endpoint.into();
        let same = self.0.endpoint.borrow().as_ref().is_some_and(|known| known.socket_url() == endpoint.socket_url());
        *self.0.endpoint.borrow_mut() = Some(endpoint);
        self.0.closed.set(false);
        if same && self.0.socket.borrow().is_some() {
            return;
        }
        self.0.stop_retry();
        self.0.open();
    }

    pub fn close(&self) {
        self.0.closed.set(true);
        self.0.stop_retry();
        self.0.replace_socket(None);
        self.0.set_status(ConnectionStatus::Idle);
    }

    pub fn drop_connection(&self) {
        let socket = self.0.socket.borrow().clone();
        if let Some(socket) = socket {
            socket.close();
        }
    }

    pub fn state(&self, topic: &str) -> Option<Payload> {
        self.0.topics.borrow().get(topic).map(|known| known.value.clone())
    }

    pub fn subscribe(&self, topic: &str, listener: impl Fn() + 'static) -> Subscription {
        let list = self.0.topic_listeners.borrow_mut().entry(topic.to_owned()).or_default().clone();
        list.add(move |()| listener())
    }

    pub fn on_event(&self, topic: &str, listener: impl Fn(&Payload) + 'static) -> Subscription {
        let list = self.0.event_listeners.borrow_mut().entry(topic.to_owned()).or_default().clone();
        list.add(listener)
    }

    pub fn on_status(&self, listener: impl Fn() + 'static) -> Subscription {
        self.0.status_listeners.add(move |()| listener())
    }

    pub fn reset_revisions(&self) {
        self.0.reset_revisions();
    }

    pub fn receive(&self, message: impl Into<Incoming>) {
        self.0.receive(message.into(), usize::MAX);
    }

    pub fn answer_intents_with(&self, answer: impl Fn(&str, &Value) -> Option<Reply> + 'static) {
        self.0.intent_answers.borrow_mut().push(Rc::new(answer));
    }

    pub fn answer_streams_with(&self, open: impl Fn(&str, &[(&str, &str)]) -> Option<web_sys::WebSocket> + 'static) {
        self.0.stream_answers.borrow_mut().push(Rc::new(open));
    }

    pub fn intent(&self, name: &str, args: Value, key: Option<&str>) -> Reply {
        let answers = self.0.intent_answers.borrow().clone();
        if let Some(reply) = answers.iter().rev().find_map(|answer| answer(name, &args)) {
            return reply;
        }
        if let Some(key) = key
            && let Some(running) = self.0.pending_keys.borrow().get(key)
        {
            return running.clone();
        }
        let id = self.0.platform.uuid();
        let text = jskit::json::stringify(&IntentText { r#type: "intent", id: &id, name, args: &args });
        let reply = Reply::waiting();
        self.0.outstanding.borrow_mut().insert(id, Outstanding { text: text.clone(), reply: reply.clone() });
        self.0.send(&text);
        if let Some(key) = key {
            self.0.pending_keys.borrow_mut().insert(key.to_owned(), reply.clone());
            let (inner, key) = (Rc::downgrade(&self.0), key.to_owned());
            reply.on_settle(move |_| {
                if let Some(inner) = inner.upgrade() {
                    let released = inner.pending_keys.borrow_mut().shift_remove(&key);
                    drop(released);
                    inner.notify_status();
                }
            });
            self.0.notify_status();
        }
        reply
    }

    pub fn is_pending(&self, key: &str) -> bool {
        self.0.pending_keys.borrow().contains_key(key)
    }

    pub fn stream_url(&self, name: &str, params: &[(&str, &str)]) -> Option<String> {
        let endpoint = self.0.endpoint.borrow();
        let Some(ClientEndpoint::Daemon(DaemonEndpoint { port, token })) = &*endpoint else { return None };
        let given = params.iter().filter(|(key, _)| *key != "token").copied().chain([("token", token.as_str())]);
        let query: Vec<String> = given.map(|(key, value)| format!("{}={}", encode_form(key), encode_form(value))).collect();
        Some(format!("ws://127.0.0.1:{port}{STREAM_PATH}{}?{}", encode_uri_component(name), query.join("&")))
    }

    pub fn open_stream(&self, name: &str, params: &[(&str, &str)]) -> Option<web_sys::WebSocket> {
        let answers = self.0.stream_answers.borrow().clone();
        if let Some(socket) = answers.iter().rev().find_map(|open| open(name, params)) {
            return Some(socket);
        }
        super::browser::open_stream(&self.stream_url(name, params)?)
    }

    pub(crate) fn add_gate(&self, gate: impl Fn(&Incoming) -> bool + 'static) -> usize {
        let mut gates = self.0.gates.borrow_mut();
        gates.push(Rc::new(Box::new(gate)));
        gates.len() - 1
    }

    pub(crate) fn receive_below(&self, message: Incoming, gates: usize) {
        self.0.receive(message, gates);
    }

    pub(crate) fn keep_revisions(&self) {
        self.0.keeps_revisions.set(true);
    }
}

impl Inner {
    fn stop_retry(&self) {
        let timer = self.retry.take();
        timer.stop();
    }

    fn replace_socket(&self, next: Option<Rc<dyn ClientSocket>>) {
        if next.is_none() {
            self.generation.set(self.generation.get() + 1);
        }
        let previous = self.socket.replace(next);
        if let Some(previous) = previous {
            previous.close();
        }
    }

    fn reset_revisions(&self) {
        if self.keeps_revisions.get() {
            return;
        }
        for known in self.topics.borrow_mut().values_mut() {
            known.rev = 0;
        }
    }

    fn receive(&self, message: Incoming, gates: usize) {
        let gates: Vec<Rc<Gate>> = self.gates.borrow().iter().take(gates).cloned().collect();
        if gates.iter().rev().any(|gate| !gate(&message)) {
            return;
        }
        match message {
            Incoming::State { topic, rev, value } => {
                if self.topics.borrow().get(&topic).is_some_and(|known| known.rev >= rev) {
                    return;
                }
                let listeners = self.topic_listeners.borrow().get(&topic).cloned();
                let replaced = self.topics.borrow_mut().insert(topic, Known { rev, value });
                drop(replaced);
                if let Some(listeners) = listeners {
                    listeners.emit(&());
                }
            }
            Incoming::Event { topic, value } => {
                let listeners = self.event_listeners.borrow().get(&topic).cloned();
                if let Some(listeners) = listeners {
                    listeners.emit(&value);
                }
            }
            Incoming::Reply { id, result } => {
                let waiting = self.outstanding.borrow_mut().shift_remove(&id);
                if let Some(waiting) = waiting {
                    waiting.reply.settle(result.map_err(Error::msg));
                }
            }
        }
    }

    fn open(self: &Rc<Self>) {
        let url = self.endpoint.borrow().as_ref().map(ClientEndpoint::socket_url);
        let Some(url) = url.filter(|_| !self.closed.get()) else { return };
        self.set_status(ConnectionStatus::Connecting);
        let generation = self.generation.get() + 1;
        self.generation.set(generation);
        let current = move |inner: &Weak<Inner>| inner.upgrade().filter(|inner| inner.generation.get() == generation);
        let (on_open, on_message, on_close) = (Rc::downgrade(self), Rc::downgrade(self), Rc::downgrade(self));
        let socket = self.platform.open(
            &url,
            SocketEvents {
                open: Box::new(move || {
                    if let Some(inner) = current(&on_open) {
                        inner.opened();
                    }
                }),
                message: Box::new(move |text| {
                    if let Some(inner) = current(&on_message)
                        && let Some(message) = Incoming::parse(text)
                    {
                        inner.receive(message, usize::MAX);
                    }
                }),
                close: Box::new(move || {
                    if let Some(inner) = current(&on_close) {
                        inner.dropped();
                    }
                }),
            },
        );
        self.replace_socket(Some(socket));
    }

    fn opened(&self) {
        self.attempts.set(0);
        self.reset_revisions();
        self.set_status(ConnectionStatus::Open);
        let waiting: Vec<String> = self.outstanding.borrow().values().map(|waiting| waiting.text.clone()).collect();
        for text in waiting {
            self.send(&text);
        }
    }

    fn dropped(self: &Rc<Self>) {
        self.generation.set(self.generation.get() + 1);
        let gone = self.socket.take();
        drop(gone);
        if self.closed.get() {
            return;
        }
        self.set_status(ConnectionStatus::Down);
        let attempt = self.attempts.replace(self.attempts.get() + 1);
        let delay = RECONNECT_DELAYS[attempt.min(RECONNECT_DELAYS.len() - 1)];
        let inner = Rc::downgrade(self);
        let timer = self.platform.after(
            delay,
            Box::new(move || {
                if let Some(inner) = inner.upgrade() {
                    inner.open();
                }
            }),
        );
        self.retry.replace(timer).stop();
    }

    fn send(&self, text: &str) {
        let socket = self.socket.borrow().clone();
        if let Some(socket) = socket.filter(|socket| socket.is_open()) {
            socket.send(text);
        }
    }

    fn set_status(&self, status: ConnectionStatus) {
        if self.status.replace(status) != status {
            self.notify_status();
        }
    }

    fn notify_status(&self) {
        self.status_listeners.emit(&());
    }
}

impl CoreTransport for DaemonClient {
    fn state(&self, topic: &str) -> Option<Payload> {
        DaemonClient::state(self, topic)
    }

    fn subscribe(&self, topic: &str, listener: Rc<dyn Fn()>) -> Subscription {
        DaemonClient::subscribe(self, topic, move || listener())
    }

    fn on_event(&self, topic: &str, listener: Rc<dyn Fn(&Payload)>) -> Subscription {
        DaemonClient::on_event(self, topic, move |value| listener(value))
    }

    fn status(&self) -> ConnectionStatus {
        DaemonClient::status(self)
    }

    fn on_status(&self, listener: Rc<dyn Fn()>) -> Subscription {
        DaemonClient::on_status(self, move || listener())
    }

    fn intent(&self, name: &str, args: Value, key: Option<&str>) -> Reply {
        DaemonClient::intent(self, name, args, key)
    }

    fn is_pending(&self, key: &str) -> bool {
        DaemonClient::is_pending(self, key)
    }

    fn open_stream(&self, name: &str, params: &[(&str, &str)]) -> Option<web_sys::WebSocket> {
        DaemonClient::open_stream(self, name, params)
    }

    fn daemon_client(&self) -> Option<DaemonClient> {
        Some(self.clone())
    }
}
