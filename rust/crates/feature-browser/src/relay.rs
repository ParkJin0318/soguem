use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use base64::Engine;
use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use httpkit::{Bytes, Message, SocketHandler, SocketOptions, WebSocket, connect_socket};
use jskit::rt::{self, Timer};
use jskit::{Map, Value, json, num};
use server_host::StreamPeer;
use shared_base::error_message;
use shared_protocol::{BrowserInput, BrowserNotice, browser_frame};

use crate::center::{BrowserCenter, SessionState};

const FRAME_BACKLOG: usize = 4_000_000;
const RECONNECT_MS: u64 = 1_000;
const LARGEST_MESSAGE: usize = 128 * 1024 * 1024;

const LENIENT: GeneralPurpose =
    GeneralPurpose::new(&STANDARD, GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true));

pub type SocketText = Rc<dyn Fn(&str)>;
pub type SocketEnd = Rc<dyn Fn()>;

pub trait BrowserStreamSocket {
    fn set_onmessage(&self, handler: Option<SocketText>);
    fn set_onclose(&self, handler: Option<SocketEnd>);
    fn send(&self, text: &str);
    fn close(&self);
}

pub type BrowserConnect = Rc<dyn Fn(&str) -> Rc<dyn BrowserStreamSocket>>;

#[derive(Default)]
struct StreamSocket {
    onmessage: RefCell<Option<SocketText>>,
    onclose: RefCell<Option<SocketEnd>>,
    wire: RefCell<Option<Rc<WebSocket>>>,
    closed: Cell<bool>,
}

impl StreamSocket {
    fn ended(&self) {
        self.wire.replace(None);
        let handler = self.onclose.borrow().clone();
        if let Some(handler) = handler {
            handler();
        }
    }
}

impl BrowserStreamSocket for StreamSocket {
    fn set_onmessage(&self, handler: Option<SocketText>) {
        self.onmessage.replace(handler);
    }

    fn set_onclose(&self, handler: Option<SocketEnd>) {
        self.onclose.replace(handler);
    }

    fn send(&self, text: &str) {
        if let Some(wire) = &*self.wire.borrow() {
            wire.send_text(text);
        }
    }

    fn close(&self) {
        self.closed.set(true);
        let wire = self.wire.take();
        if let Some(wire) = wire {
            wire.close(1000, "");
        }
    }
}

struct StreamEvents(Rc<StreamSocket>);

impl SocketHandler for StreamEvents {
    fn message(&self, _socket: &Rc<WebSocket>, message: Message) {
        let handler = self.0.onmessage.borrow().clone();
        if let (Message::Text(text), Some(handler)) = (message, handler) {
            handler(&text);
        }
    }

    fn close(&self, _socket: &Rc<WebSocket>, _code: u16, _reason: &str) {
        self.0.ended();
    }
}

pub fn default_connect(url: &str) -> Rc<dyn BrowserStreamSocket> {
    let socket = Rc::new(StreamSocket::default());
    let (opened, url) = (socket.clone(), url.to_owned());
    rt::spawn(async move {
        let options = SocketOptions { max_message: LARGEST_MESSAGE, ..SocketOptions::default() };
        match connect_socket(&url, Rc::new(StreamEvents(opened.clone())), options).await {
            Ok(wire) if opened.closed.get() => wire.close(1000, ""),
            Ok(wire) => {
                opened.wire.replace(Some(wire));
            }
            Err(_) => opened.ended(),
        }
    });
    socket
}

pub(crate) struct Relay {
    me: Weak<Relay>,
    center: Weak<BrowserCenter>,
    state: Weak<SessionState>,
    connect: BrowserConnect,
    viewers: RefCell<Vec<Rc<dyn StreamPeer>>>,
    socket: RefCell<Option<Rc<dyn BrowserStreamSocket>>>,
    connecting: Cell<bool>,
    stopped: Cell<bool>,
    timer: RefCell<Option<Timer>>,
}

impl Relay {
    pub(crate) fn new(center: Weak<BrowserCenter>, state: Weak<SessionState>, connect: BrowserConnect) -> Rc<Self> {
        Rc::new_cyclic(|me| Self {
            me: me.clone(),
            center,
            state,
            connect,
            viewers: RefCell::default(),
            socket: RefCell::default(),
            connecting: Cell::new(false),
            stopped: Cell::new(false),
            timer: RefCell::default(),
        })
    }

    pub(crate) fn add(&self, peer: Rc<dyn StreamPeer>) {
        self.stopped.set(false);
        {
            let mut viewers = self.viewers.borrow_mut();
            if !viewers.iter().any(|viewer| Rc::ptr_eq(viewer, &peer)) {
                viewers.push(peer);
            }
        }
        self.start();
    }

    pub(crate) fn remove(&self, peer: &Rc<dyn StreamPeer>) {
        self.viewers.borrow_mut().retain(|viewer| !Rc::ptr_eq(viewer, peer));
        if self.viewers.borrow().is_empty() {
            self.stop();
        }
    }

    pub(crate) fn stop(&self) {
        self.stopped.set(true);
        if let Some(timer) = self.timer.take() {
            timer.clear();
        }
        if let Some(socket) = self.socket.take() {
            socket.set_onclose(None);
            socket.set_onmessage(None);
            socket.close();
        }
    }

    pub(crate) fn reconnect(&self) {
        if let Some(socket) = self.socket.take() {
            socket.set_onclose(None);
            socket.close();
        }
        if self.watched() {
            self.later();
        }
    }

    pub(crate) fn forward(&self, input: &BrowserInput) {
        let socket = self.socket.borrow().clone();
        if let Some((socket, message)) = socket.zip(upstream(input)) {
            socket.send(&json::stringify(&message));
        }
    }

    fn watched(&self) -> bool {
        !self.viewers.borrow().is_empty() && !self.stopped.get()
    }

    fn start(&self) {
        let me = self.me.clone();
        rt::spawn(async move {
            if let Some(me) = me.upgrade() {
                me.ensure().await;
            }
        });
    }

    fn later(&self) {
        if self.timer.borrow().is_some() {
            return;
        }
        let me = self.me.clone();
        let timer = rt::set_timeout(RECONNECT_MS, move || {
            if let Some(me) = me.upgrade() {
                me.timer.replace(None);
                me.start();
            }
        });
        self.timer.replace(Some(timer));
    }

    fn target(&self) -> Option<(Rc<BrowserCenter>, Rc<SessionState>)> {
        self.center.upgrade().zip(self.state.upgrade()).filter(|(_, state)| !self.stopped.get() && !state.disposed())
    }

    async fn ensure(&self) {
        if self.socket.borrow().is_some() || self.connecting.get() {
            return;
        }
        let Some((center, state)) = self.target() else { return };
        self.connecting.set(true);
        let port = rt::caught(center.stream_port(&state)).await.flatten();
        self.connecting.set(false);
        let port = port.unwrap_or_else(|error| {
            self.notify(&BrowserNotice::Error { message: error_message(error) });
            None
        });
        let Some(port) = port.filter(|_| self.target().is_some()) else {
            if !self.stopped.get() {
                self.later();
            }
            return;
        };
        let socket = (self.connect)(&format!("ws://127.0.0.1:{}/?maxFps=30", num::to_string(port)));
        self.socket.replace(Some(socket.clone()));
        let me = self.me.clone();
        socket.set_onmessage(Some(Rc::new(move |data| {
            if let Some(me) = me.upgrade() {
                me.receive(data);
            }
        })));
        let (me, own) = (self.me.clone(), Rc::downgrade(&socket));
        socket.set_onclose(Some(Rc::new(move || {
            if let Some((me, own)) = me.upgrade().zip(own.upgrade()) {
                me.closed(&own);
            }
        })));
    }

    fn closed(&self, socket: &Rc<dyn BrowserStreamSocket>) {
        if !self.socket.borrow().as_ref().is_some_and(|current| Rc::ptr_eq(current, socket)) {
            return;
        }
        self.socket.replace(None);
        if self.watched() {
            self.later();
        }
    }

    fn receive(&self, data: &str) {
        let Some(message) = json::parse(data) else { return };
        let Some((center, state)) = self.center.upgrade().zip(self.state.upgrade()) else { return };
        let written = |name: &str| message.get(name).and_then(Value::as_str);
        match written("type") {
            Some("frame") => {
                let Some(frame) = written("data") else { return };
                let side = |name: &str| {
                    message.get("metadata").and_then(|metadata| metadata.get(name)).and_then(Value::as_f64).map_or(0, |side| num::round(side) as i64)
                };
                self.show(side("deviceWidth"), side("deviceHeight"), frame);
            }
            Some("tabs") => center.apply_tabs(&state, message.get("tabs")),
            Some("url") => {
                if let Some(url) = written("url") {
                    center.apply_url(&state, url);
                }
            }
            Some("clipboard") => {
                if let Some(text) = written("text") {
                    self.notify(&BrowserNotice::Clipboard { text: text.to_owned() });
                } else if let Some(error) = written("error") {
                    self.notify(&BrowserNotice::Error { message: error.to_owned() });
                }
            }
            _ => {}
        }
    }

    fn show(&self, width: i64, height: i64, frame: &str) {
        let mut viewers = self.viewers.borrow().clone();
        viewers.retain(|viewer| viewer.buffered() <= FRAME_BACKLOG);
        if viewers.is_empty() {
            return;
        }
        let Ok(jpeg) = LENIENT.decode(frame) else { return };
        let bytes = Bytes::from(browser_frame(width, height, &jpeg));
        for viewer in viewers {
            viewer.send(bytes.clone());
        }
    }

    fn notify(&self, notice: &BrowserNotice) {
        let text = json::stringify(notice);
        let viewers = self.viewers.borrow().clone();
        for viewer in viewers {
            viewer.send_text(&text);
        }
    }
}

pub fn upstream(input: &BrowserInput) -> Option<Value> {
    let mut message = Map::new();
    let mut put = |name: &str, value: Option<Value>| {
        if let Some(value) = value {
            message.insert(name.to_owned(), value);
        }
    };
    let text = |value: &str| Some(Value::from(value));
    match input {
        BrowserInput::Mouse { event, x, y, button, buttons, click_count, delta_x, delta_y, modifiers } => {
            put("type", text("input_mouse"));
            put("eventType", Some(json::to_value(event)));
            put("x", Some(json::to_value(x)));
            put("y", Some(json::to_value(y)));
            put("button", button.map(json::to_value));
            put("buttons", buttons.map(Value::from));
            put("clickCount", click_count.map(Value::from));
            put("deltaX", delta_x.map(json::to_value));
            put("deltaY", delta_y.map(json::to_value));
            put("modifiers", Some(modifiers.unwrap_or(0).into()));
        }
        BrowserInput::Key { event, key, code, text: typed, key_code, modifiers, commands } => {
            put("type", text("input_keyboard"));
            put("eventType", Some(json::to_value(event)));
            put("key", text(key));
            put("code", text(code));
            put("text", typed.as_deref().and_then(text));
            put("windowsVirtualKeyCode", Some((*key_code).into()));
            put("modifiers", Some(modifiers.unwrap_or(0).into()));
            put("commands", commands.as_ref().filter(|commands| !commands.is_empty()).map(json::to_value));
        }
        BrowserInput::Text { text: typed } => {
            put("type", text("input_insert_text"));
            put("text", text(typed));
        }
        BrowserInput::Copy { cut } => {
            put("type", text("input_read_clipboard"));
            put("cut", cut.filter(|cut| *cut).map(Value::from));
        }
        BrowserInput::Viewport { .. } => return None,
    }
    Some(Value::Object(message))
}
