#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use httpkit::{Message, SocketHandler, SocketOptions, WebSocket, connect_socket};
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Result, Value};
use server_host::IntentHandler;
use shared_protocol::CliCall;

#[derive(Default)]
pub struct Inbox {
    pub text: RefCell<Vec<String>>,
    pub binary: RefCell<Vec<Vec<u8>>>,
    pub closed: Deferred<(u16, String)>,
}

impl SocketHandler for Inbox {
    fn message(&self, _socket: &Rc<WebSocket>, message: Message) {
        match message {
            Message::Text(text) => self.text.borrow_mut().push(text),
            Message::Binary(bytes) => self.binary.borrow_mut().push(bytes.to_vec()),
        }
    }

    fn close(&self, _socket: &Rc<WebSocket>, code: u16, reason: &str) {
        self.closed.resolve((code, reason.to_owned()));
    }
}

pub struct Client {
    pub ws: Rc<WebSocket>,
    pub inbox: Rc<Inbox>,
}

impl Client {
    pub async fn try_open(url: &str, headers: &[(&'static str, &str)]) -> Result<Client> {
        let inbox = Rc::new(Inbox::default());
        let mut options = SocketOptions::default();
        for (name, value) in headers {
            options.headers.insert(*name, httpkit::header_value(value)?);
        }
        let ws = connect_socket(url, inbox.clone(), options).await?;
        for _ in 0..5 {
            rt::tick().await;
        }
        Ok(Client { ws, inbox })
    }

    pub async fn open(url: &str) -> Client {
        Client::try_open(url, &[]).await.expect("connect failed")
    }

    pub async fn screen(port: u16) -> Client {
        Client::open(&format!("ws://127.0.0.1:{port}/?token=secret")).await
    }

    pub fn send(&self, message: Value) {
        self.ws.send_text(message.to_string());
    }

    pub fn received(&self) -> Vec<Value> {
        self.inbox.text.borrow().iter().map(|text| serde_json::from_str(text).unwrap()).collect()
    }

    pub fn of(&self, kind: &str) -> Vec<Value> {
        of_kind(&self.received(), kind)
    }

    pub async fn wait_for(&self, predicate: impl Fn(&[Value]) -> bool) {
        let deadline = jskit::time::now_ms() + 2000;
        loop {
            let received = self.received();
            if predicate(&received) {
                return;
            }
            assert!(jskit::time::now_ms() < deadline, "timeout: {received:?}");
            rt::sleep(5).await;
        }
    }

    pub async fn wait_kind(&self, kind: &str, count: usize) {
        self.wait_for(|all| of_kind(all, kind).len() >= count).await;
    }

    pub fn close(&self) {
        self.ws.close(1000, "");
    }
}

pub fn of_kind(all: &[Value], kind: &str) -> Vec<Value> {
    all.iter().filter(|message| message["type"] == kind).cloned().collect()
}

pub async fn until(predicate: impl Fn() -> bool) {
    let deadline = jskit::time::now_ms() + 2000;
    while !predicate() {
        assert!(jskit::time::now_ms() < deadline, "timeout");
        rt::sleep(10).await;
    }
}

pub fn answering<Done: Future<Output = Result<Value>> + 'static>(run: impl Fn(Option<Value>, Option<CliCall>) -> Done + 'static) -> IntentHandler {
    Rc::new(move |args, call| -> LocalFuture<Result<Value>> { Box::pin(run(args, call)) })
}

pub fn counting(calls: &Rc<Cell<i64>>, value: impl Fn(i64) -> Value + 'static) -> IntentHandler {
    let calls = calls.clone();
    answering(move |_, _| {
        calls.set(calls.get() + 1);
        let answer = value(calls.get());
        async move { Ok(answer) }
    })
}
