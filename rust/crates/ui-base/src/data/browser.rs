use std::rc::Rc;

use gloo_timers::callback::Timeout;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BinaryType, MessageEvent, WebSocket};

use super::daemon_client::{ClientSocket, SocketEvents, SocketPlatform};
use super::listeners::Subscription;
use crate::shell::js_message;

pub struct BrowserSockets;

struct BrowserSocket {
    socket: WebSocket,
    _open: Closure<dyn Fn()>,
    _message: Closure<dyn Fn(MessageEvent)>,
    _close: Closure<dyn Fn()>,
}

impl ClientSocket for BrowserSocket {
    fn is_open(&self) -> bool {
        self.socket.ready_state() == WebSocket::OPEN
    }

    fn send(&self, text: &str) {
        if let Err(error) = self.socket.send_with_str(text) {
            web_sys::console::error_1(&error);
        }
    }

    fn close(&self) {
        let _ = self.socket.close();
    }
}

impl Drop for BrowserSocket {
    fn drop(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
    }
}

struct RefusedSocket;

impl ClientSocket for RefusedSocket {
    fn is_open(&self) -> bool {
        false
    }

    fn send(&self, _text: &str) {}

    fn close(&self) {}
}

fn connect(url: &str) -> Option<WebSocket> {
    WebSocket::new(url).inspect_err(|error| web_sys::console::error_1(&js_message(error).into())).ok()
}

pub(super) fn open_stream(url: &str) -> Option<WebSocket> {
    let socket = connect(url)?;
    socket.set_binary_type(BinaryType::Arraybuffer);
    Some(socket)
}

impl SocketPlatform for BrowserSockets {
    fn open(&self, url: &str, events: SocketEvents) -> Rc<dyn ClientSocket> {
        let Some(socket) = connect(url) else { return Rc::new(RefusedSocket) };
        let SocketEvents { open, message, close } = events;
        let open = Closure::<dyn Fn()>::new(open);
        let message = Closure::<dyn Fn(MessageEvent)>::new(move |event: MessageEvent| {
            if let Some(text) = event.data().as_string() {
                message(&text);
            }
        });
        let close = Closure::<dyn Fn()>::new(close);
        socket.set_onopen(Some(open.as_ref().unchecked_ref()));
        socket.set_onmessage(Some(message.as_ref().unchecked_ref()));
        socket.set_onclose(Some(close.as_ref().unchecked_ref()));
        Rc::new(BrowserSocket { socket, _open: open, _message: message, _close: close })
    }

    fn after(&self, ms: u32, run: Box<dyn FnOnce()>) -> Subscription {
        let timer = Timeout::new(ms, run);
        Subscription::new(move || drop(timer))
    }

    fn uuid(&self) -> String {
        shared_base::new_id().to_lowercase()
    }
}
