use std::cell::RefCell;
use std::rc::Rc;

use httpkit::{
    Address, FetchRequest, HeaderMap, Message, Response, Server, SocketHandler, SocketOptions, WebSocket, bind, connect_socket, fetch, handler, header,
};
use jskit::rt::{Deferred, run, within};
use xtask::dev::{Options, fingerprint, forward, mime, options, page_file, sendable_code, with_reload};

struct Echo;

impl SocketHandler for Echo {
    fn open(&self, socket: &Rc<WebSocket>) {
        socket.send_text("hello");
    }

    fn message(&self, socket: &Rc<WebSocket>, message: Message) {
        match message {
            Message::Text(text) if text == "bye" => socket.close(4001, "done"),
            Message::Text(text) => {
                socket.send_text(format!("echo {text}"));
            }
            Message::Binary(bytes) => {
                socket.send(bytes);
            }
        }
    }
}

#[derive(Default)]
struct Seen {
    messages: RefCell<Vec<Message>>,
    closed: Deferred<(u16, String)>,
}

impl SocketHandler for Seen {
    fn message(&self, _socket: &Rc<WebSocket>, message: Message) {
        self.messages.borrow_mut().push(message);
    }

    fn close(&self, _socket: &Rc<WebSocket>, code: u16, reason: &str) {
        self.closed.resolve((code, reason.to_owned()));
    }
}

fn api() -> Server {
    let serve = handler(|request| async move {
        if request.wants_upgrade() {
            if request.header("cookie") != Some("token=1") {
                return Response::text(401, "no");
            }
            return request.upgrade(Rc::new(Echo), SocketOptions::default()).unwrap();
        }
        let about = format!(
            "{} {}?{} {} {}",
            request.method,
            request.path(),
            request.url.query().unwrap_or_default(),
            request.header("x-test").unwrap_or_default(),
            request.text().await.unwrap()
        );
        Response::text(201, about).with(header::SET_COOKIE, "token=1")
    });
    bind(Address::loopback(0), serve).unwrap()
}

fn front(port: u16) -> Server {
    let serve =
        handler(
            move |request| async move { forward(&request, &format!("127.0.0.1:{port}")).await.unwrap_or_else(|error| Response::text(502, error.message())) },
        );
    bind(Address::loopback(0), serve).unwrap()
}

#[test]
fn api_요청을_그대로_넘긴다() {
    run(async {
        let api = api();
        let front = front(api.port());
        let answer =
            fetch(FetchRequest::post(format!("http://127.0.0.1:{}/api/a%20b?x=1", front.port())).header("x-test", "ga na").body("본문")).await.unwrap();
        assert_eq!(answer.status, 201);
        assert_eq!(answer.header("set-cookie"), Some("token=1"));
        assert_eq!(answer.text().await.unwrap(), "POST /api/a%20b?x=1 ga na 본문");
    });
}

#[test]
fn 소켓을_양쪽으로_잇고_닫는_까닭도_넘긴다() {
    run(async {
        let api = api();
        let front = front(api.port());
        let seen = Rc::new(Seen::default());
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, "token=1".parse().unwrap());
        let url = format!("ws://127.0.0.1:{}/api/stream", front.port());
        let socket = connect_socket(&url, seen.clone(), SocketOptions { headers, ..SocketOptions::default() }).await.unwrap();
        socket.send_text("one");
        socket.send(vec![1_u8, 2]);
        socket.send_text("bye");
        assert_eq!(within(5_000, seen.closed.wait()).await, Some((4001, "done".to_owned())));
        assert_eq!(*seen.messages.borrow(), [Message::Text("hello".into()), Message::Text("echo one".into()), Message::Binary(vec![1_u8, 2].into())]);
    });
}

#[test]
fn 서버가_거절한_소켓은_열리지_않는다() {
    run(async {
        let api = api();
        let front = front(api.port());
        let url = format!("ws://127.0.0.1:{}/api/stream", front.port());
        assert!(connect_socket(&url, Rc::new(Seen::default()), SocketOptions::default()).await.is_err());
    });
}

#[test]
fn 보낼_수_없는_닫기_코드를_바꾼다() {
    assert_eq!([1000, 1005, 1006, 4001].map(sendable_code), [1000, 1000, 1011, 4001]);
}

#[test]
fn 주소를_파일로_바꾸고_폴더_밖은_주지_않는다() {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path();
    std::fs::create_dir(root.join("assets")).unwrap();
    std::fs::write(root.join("assets/가 나.css"), "").unwrap();
    assert_eq!(page_file(root, "/"), Some(root.join("index.html")));
    assert_eq!(page_file(root, "/sessions/1"), Some(root.join("index.html")));
    assert_eq!(page_file(root, "/assets/%EA%B0%80%20%EB%82%98.css"), Some(root.join("assets/가 나.css")));
    for path in ["/assets/none.css", "/../x", "/%2e%2e/x", "/%2fetc/passwd", "/%zz"] {
        assert_eq!(page_file(root, path), None, "{path}");
    }
}

#[test]
fn wasm_은_제_종류로_보낸다() {
    assert_eq!(mime("a/b.wasm".as_ref()), "application/wasm");
    assert_eq!(mime("a/manifest.webmanifest".as_ref()), "application/manifest+json");
}

#[test]
fn 새로_부르는_스크립트를_머리에_넣는다() {
    assert_eq!(with_reload("<head></head>"), "<head>  <script type=\"module\" src=\"/__dev/reload.js\"></script>\n  </head>");
}

#[test]
fn 개발_옵션을_읽는다() {
    let read = |args: &[&str]| options(args.iter().map(|arg| (*arg).to_owned()).collect());
    assert_eq!(read(&[]).unwrap(), Options { page: "ui", port: 5173, api: None });
    assert_eq!(read(&["pwa"]).unwrap(), Options { page: "pwa", port: 5174, api: Some("127.0.0.1:47615".into()) });
    let chosen = Options { page: "pwa", port: 6000, api: Some("127.0.0.1:1".into()) };
    assert_eq!(read(&["pwa", "--port", "6000", "--api", "127.0.0.1:1"]).unwrap(), chosen);
    assert!(read(&["--port", "x"]).is_err());
    assert!(read(&["site"]).is_err());
    assert!(read(&["ui", "--api", "127.0.0.1:1"]).is_err());
}

#[test]
fn 파일이_바뀌면_지문이_바뀐다() {
    let folder = tempfile::tempdir().unwrap();
    let places = [folder.path().to_path_buf()];
    std::fs::write(folder.path().join("a.rs"), "1").unwrap();
    let before = fingerprint(&places);
    assert_eq!(fingerprint(&places), before);
    std::fs::write(folder.path().join("a.rs"), "12").unwrap();
    let changed = fingerprint(&places);
    assert_ne!(changed, before);
    std::fs::write(folder.path().join("b.rs"), "").unwrap();
    assert_ne!(fingerprint(&places), changed);
}
