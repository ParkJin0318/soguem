use std::cell::RefCell;
use std::rc::Rc;

use feature_browser::{BrowserStreamSocket, default_connect};
use httpkit::{Address, Message, Response, Server, SocketHandler, SocketOptions, WebSocket, bind, handler};
use jskit::rt::{self, Deferred};

struct Peer {
    opened: Deferred<Rc<WebSocket>>,
    heard: Deferred<String>,
    closed: Deferred<u16>,
}

impl SocketHandler for Peer {
    fn open(&self, socket: &Rc<WebSocket>) {
        self.opened.resolve(socket.clone());
    }
    fn message(&self, _socket: &Rc<WebSocket>, message: Message) {
        if let Message::Text(text) = message {
            self.heard.resolve(text);
        }
    }
    fn close(&self, _socket: &Rc<WebSocket>, code: u16, _reason: &str) {
        self.closed.resolve(code);
    }
}

fn stream_server() -> (Rc<Peer>, Server) {
    let peer = Rc::new(Peer { opened: Deferred::new(), heard: Deferred::new(), closed: Deferred::new() });
    let seen = peer.clone();
    let serve = handler(move |request| {
        let options = SocketOptions { backpressure_limit: 64 * 1024 * 1024, ..SocketOptions::default() };
        let answer = request.upgrade(seen.clone(), options).unwrap_or_else(|| Response::text(426, "websocket only"));
        async move { answer }
    });
    (peer, bind(Address::loopback(0), serve).unwrap())
}

fn listen(socket: &Rc<dyn BrowserStreamSocket>) -> (Rc<RefCell<Vec<String>>>, Deferred<()>, Deferred<()>) {
    let (texts, heard, ended) = (Rc::new(RefCell::new(Vec::new())), Deferred::new(), Deferred::new());
    let (kept, first, over) = (texts.clone(), heard.clone(), ended.clone());
    socket.set_onmessage(Some(Rc::new(move |text: &str| {
        kept.borrow_mut().push(text.to_owned());
        first.resolve(());
    })));
    socket.set_onclose(Some(Rc::new(move || {
        over.resolve(());
    })));
    (texts, heard, ended)
}

#[test]
fn 화면_소켓은_받은_글을_넘기고_보내고_서버가_끊으면_알린다() {
    rt::run(async {
        let (peer, server) = stream_server();
        let socket = default_connect(&format!("ws://127.0.0.1:{}/", server.port()));
        let (texts, heard, ended) = listen(&socket);
        let there = rt::within(5_000, peer.opened.wait()).await.expect("붙어야 한다");
        there.send_text(r#"{"type":"frame"}"#);
        rt::within(5_000, heard.wait()).await.expect("받아야 한다");
        assert_eq!(*texts.borrow(), [r#"{"type":"frame"}"#]);
        socket.send(r#"{"type":"input_mouse"}"#);
        assert_eq!(rt::within(5_000, peer.heard.wait()).await.expect("가야 한다"), r#"{"type":"input_mouse"}"#);
        there.close(1000, "");
        rt::within(5_000, ended.wait()).await.expect("끊김을 알려야 한다");
        server.stop(true);
    });
}

#[test]
fn 화면_소켓은_16_mib_보다_큰_글도_받고_붙어_있다() {
    rt::run(async {
        let (peer, server) = stream_server();
        let socket = default_connect(&format!("ws://127.0.0.1:{}/", server.port()));
        let (texts, heard, ended) = listen(&socket);
        let there = rt::within(5_000, peer.opened.wait()).await.expect("붙어야 한다");
        there.send_text("x".repeat(17 * 1024 * 1024));
        rt::within(30_000, heard.wait()).await.expect("받아야 한다");
        assert_eq!(texts.borrow()[0].len(), 17 * 1024 * 1024);
        socket.send("아직 붙어 있다");
        assert_eq!(rt::within(5_000, peer.heard.wait()).await.expect("가야 한다"), "아직 붙어 있다");
        assert!(!ended.settled());
        server.stop(true);
    });
}

#[test]
fn 화면_소켓을_닫으면_서버_쪽도_닫힌다() {
    rt::run(async {
        let (peer, server) = stream_server();
        let socket = default_connect(&format!("ws://127.0.0.1:{}/", server.port()));
        rt::within(5_000, peer.opened.wait()).await.expect("붙어야 한다");
        socket.close();
        assert_eq!(rt::within(5_000, peer.closed.wait()).await.expect("닫혀야 한다"), 1000);
        server.stop(true);
    });
}

#[test]
fn 붙지_못한_화면_소켓은_끊김으로_알린다() {
    rt::run(async {
        let socket = default_connect("ws://127.0.0.1:1/");
        let (texts, _heard, ended) = listen(&socket);
        rt::within(5_000, ended.wait()).await.expect("끊김을 알려야 한다");
        assert!(texts.borrow().is_empty());
    });
}
