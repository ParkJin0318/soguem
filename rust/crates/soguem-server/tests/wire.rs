#[path = "support/daemon.rs"]
mod daemon;
#[path = "support/place.rs"]
mod place;

use std::cell::RefCell;
use std::rc::Rc;

use daemon::Client;
use feature_remote::{RegisteredServe, RemoteOptions, TailscaleClient, install};
use futures::future::join_all;
use httpkit::{Response, handler};
use indexmap::IndexMap;
use jskit::rt::{self, LocalFuture, boxed, ready};
use jskit::{Error, Result, Value, err, re};
use place::{Place, write};
use serde::Deserialize;
use serde_json::json;
use server_data::LocalStore;
use server_host::{AppHost, AppHostInit, AppModule, HostServer, IntentHandler, StreamSession};
use shared_protocol::{CliCall, REMOTE_INTENTS, RemoteServe, RemoteTailscale};
use soguem_server::server::{DaemonServer, DaemonServerOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const QUIET_MS: u64 = 400;

#[derive(Deserialize)]
struct Exchange {
    request: String,
    answer: String,
    closed: bool,
}

#[derive(Deserialize)]
struct Wire {
    files: IndexMap<String, String>,
    daemon: Vec<Exchange>,
    remote: Vec<Exchange>,
    pairing: Vec<Exchange>,
}

struct Tailnet;

impl TailscaleClient for Tailnet {
    fn status(&self) -> LocalFuture<RemoteTailscale> {
        ready(RemoteTailscale {
            installed: true,
            logged_in: true,
            https_enabled: true,
            dns_name: Some("mac.tail1234.ts.net".into()),
            login_name: Some("me@example.com".into()),
            ..RemoteTailscale::default()
        })
    }

    fn serve_status(&self, _port: i64) -> LocalFuture<RemoteServe> {
        ready(RemoteServe { configured: true, funnel: false, url: Some("https://mac.tail1234.ts.net".into()) })
    }

    fn register_serve(&self, _port: i64) -> LocalFuture<RegisteredServe> {
        ready(RegisteredServe { ok: true, output: String::new(), serve: RemoteServe::default() })
    }
}

struct Quiet;

impl StreamSession for Quiet {}

fn intent(run: impl Fn(Option<Value>, CliCall) -> Result<Value> + 'static) -> IntentHandler {
    Rc::new(move |args, call| ready(run(args, call.unwrap())))
}

async fn ask(screen: &Client, name: &str) -> Value {
    let before = screen.of("reply").len();
    screen.send(json!({ "type": "intent", "id": name, "name": name, "args": {} }));
    screen.wait_kind("reply", before + 1).await;
    screen.of("reply").pop().unwrap()["value"].clone()
}

async fn exchange(port: u16, text: &str) -> (Vec<u8>, bool) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let mut out = Vec::new();
    if stream.write_all(text.as_bytes()).await.is_err() {
        return (out, true);
    }
    let mut part = [0; 65_536];
    loop {
        match rt::within(QUIET_MS, stream.read(&mut part)).await {
            None => return (out, false),
            Some(Ok(0) | Err(_)) => return (out, true),
            Some(Ok(size)) => out.extend_from_slice(&part[..size]),
        }
    }
}

struct Ports {
    daemon: u16,
    remote: u16,
    name: String,
    code: String,
    cookie: RefCell<String>,
}

impl Ports {
    fn fill(&self, text: &str, port: u16) -> String {
        text.replace("{port}", &port.to_string()).replace("{name}", &self.name).replace("{code}", &self.code).replace("{cookie}", &self.cookie.borrow())
    }

    fn clean(&self, bytes: &[u8]) -> String {
        let text = String::from_utf8_lossy(bytes).into_owned();
        let text = re!(r"soguem_remote=[\w-]{20,}").replace_all(&text, "soguem_remote=*").into_owned();
        let text = re!(r#""publicKey":"[^"]+""#).replace_all(&text, "\"publicKey\":\"*\"").into_owned();
        let text = re!(r#""code":"\d{6}","expiresAt":"[^"]+""#).replace_all(&text, r#""code":"*","expiresAt":"*""#).into_owned();
        let text = re!(r"(?im)^date: .*\r\n").replace_all(&text, "").into_owned();
        text.replace(&format!(":{}", self.remote), ":{port}").replace(&format!(":{}", self.daemon), ":{port}")
    }

    async fn send(&self, port: u16, sent: &Exchange) -> (String, bool) {
        let (bytes, closed) = exchange(port, &self.fill(&sent.request, port)).await;
        let text = String::from_utf8_lossy(&bytes);
        if let Ok(Some(found)) = re!(r"(?i)set-cookie: ([^;]+);").captures(&text) {
            *self.cookie.borrow_mut() = found[1].to_owned();
        }
        (self.clean(&bytes), closed)
    }
}

/// 요청의 첫 줄과 Rust 의 첫 줄. 브라우저와 우리 클라이언트는 보내지 않는 요청들이다.
const APART: [(&str, &str); 11] = [
    ("GET / HTTP/1.0", "HTTP/1.0 401 Unauthorized"),
    ("GET / HTTP/2.0", "HTTP/1.1 400 Bad Request"),
    ("get / HTTP/1.1", "HTTP/1.1 401 Unauthorized"),
    ("FOO / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n", "HTTP/1.1 401 Unauthorized|HTTP/1.1 405 Method Not Allowed"),
    ("POST /cli/echo HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer cli\r\nTransfer-Encoding: chunked\r\n\r\nzz", "HTTP/1.1 400 Bad Request"),
    ("GET / HTTP/1.1\nHost: 127.0.0.1:{port}\n\n", "HTTP/1.1 401 Unauthorized"),
    ("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX: aaaa", "HTTP/1.1 401 Unauthorized"),
    ("GET /aaaa", "HTTP/1.1 401 Unauthorized"),
    ("GET / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-0: 1", "HTTP/1.1 431 Request Header Fields Too Large"),
    ("POST /cli/echo HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer cli\r\nContent-Length: 2\r\nTransfer-Encoding: chunked", "HTTP/1.1 200 OK"),
    ("GET / HTTP/1.1\r\nHost: [::1\r\n", "HTTP/1.1 400 Bad Request"),
];

fn joined(body: &str) -> String {
    let mut rest = body.as_bytes();
    let mut whole = Vec::new();
    while let Some(end) = rest.windows(2).position(|two| two == b"\r\n") {
        let size = usize::from_str_radix(str::from_utf8(&rest[..end]).unwrap(), 16).unwrap();
        whole.extend_from_slice(&rest[end + 2..end + 2 + size]);
        rest = &rest[end + 4 + size..];
    }
    String::from_utf8(whole).unwrap()
}

fn plain(answer: &str) -> String {
    let (head, body) = answer.split_once("\r\n\r\n").unwrap_or((answer, ""));
    let mut lines = head.split("\r\n");
    let status = lines.next().unwrap_or_default();
    let mut headers: Vec<String> = lines.filter_map(|line| line.split_once(": ")).map(|(name, value)| format!("{}: {value}", name.to_lowercase())).collect();
    if headers.iter().any(|line| line == "connection: close") {
        headers.retain(|line| line != "content-length: 0");
    }
    let mut body = body.replace("Content-Length: ", "content-length: ").replace("Content-Type: ", "content-type: ");
    if let Some(chunked) = headers.iter().position(|line| line == "transfer-encoding: chunked") {
        body = joined(&body);
        headers[chunked] = format!("content-length: {}", body.len());
    }
    headers.sort();
    format!("{status}\n{}\n\n{body}", headers.join("\n"))
}

fn meant(sent: &Exchange) -> String {
    let answer = plain(&sent.answer)
        .replace("frame-ancestors 'none'", "frame-ancestors 'none'; script-src 'self' 'wasm-unsafe-eval'")
        .replace("413 Request Entity Too Large", "413 Payload Too Large");
    re!("content-disposition: [^\n]+\n").replace(&answer, "").into_owned()
}

fn compare(kind: &str, sent: &Exchange, (answer, closed): &(String, bool), differences: &mut Vec<String>) {
    if let Some((_, status)) = APART.iter().find(|(start, _)| sent.request.starts_with(start)) {
        if !status.split('|').any(|status| answer.starts_with(status)) {
            differences.push(format!("[{kind}] {:?}\n  {status} 가 아니다: {answer:?}", sent.request));
        }
        return;
    }
    let (mut expected, mut actual) = (meant(sent), plain(answer));
    if sent.request.starts_with("HEAD ") {
        expected = expected.replace("content-length: 0\n", "");
        if !expected.contains("content-type: ") {
            actual = actual.replace("\ncontent-type: text/plain;charset=utf-8", "");
        }
    }
    if sent.request.contains("\r\nConnection: close\r\n") {
        actual = actual.replace("connection: close\n", "");
    }
    if expected != actual || sent.closed != *closed {
        let request: String = sent.request.chars().take(300).collect();
        let short = |text: String| text.chars().take(700).collect::<String>();
        differences.push(format!("[{kind}] {request:?}\n  골든 {:?} {:?}\n  결과 {closed:?} {:?}", sent.closed, short(expected), short(actual)));
    }
}

#[test]
fn 이상한_요청에도_골든과_같은_답을_보낸다() {
    let wire: Wire = serde_json::from_str(include_str!("golden/wire.json")).unwrap();
    rt::run(async {
        let root = Place::new("soguem-door-");
        for (name, text) in &wire.files {
            write(&root.at(name), text);
        }
        let store = LocalStore::temporary().unwrap();
        let server = DaemonServer::new(DaemonServerOptions { cli_token: Some("cli".into()), ..DaemonServerOptions::new("secret") }).unwrap();
        server.register_intent("cli:echo", intent(|args, _| Ok(args.unwrap_or(Value::Null)))).unwrap();
        server.register_intent("cli:nothing", intent(|_, _| Ok(Value::Null))).unwrap();
        server.register_intent("cli:fail", intent(|_, _| Err(err!("망가졌습니다")))).unwrap();
        server.register_intent("cli:coded", intent(|_, _| Err(err!("없습니다")))).unwrap();
        server.register_intent("cli:call", intent(|_, call| Ok(json!({ "cwd": call.cwd })))).unwrap();
        let logs = |_, call: CliCall| {
            call.log("하나");
            call.log("둘");
            Ok(json!(3))
        };
        server.register_intent("cli:logs", intent(logs)).unwrap();
        let media = handler(|request| async move {
            let url = re!(r":\d+").replace(request.url.as_str(), "").into_owned();
            Response::text(201, format!("{} {url}", request.method)).with("X-Route", "media")
        });
        server.register_route("/media/", media).unwrap();
        let echo = |params: IndexMap<String, String>, peer: Rc<dyn server_host::StreamPeer>| {
            boxed(async move {
                peer.send_text(&json!(params).to_string());
                Ok(Rc::new(Quiet) as Rc<dyn StreamSession>)
            })
        };
        server.register_stream("echo", Rc::new(echo)).unwrap();
        server.publish("plain", &json!({ "a": 1 }));
        let host = AppHost::new(AppHostInit::new(server.clone(), store.clone(), |_| Err(Error::msg("쓰지 않는다")))).unwrap();
        let options = RemoteOptions { tailscale: Some(Rc::new(Tailnet)), pwa_root: Some(root.path.clone()), port: Some(0), ..RemoteOptions::default() };
        let module = install(&host, options).unwrap();
        module.clone().bootstrapped().await.unwrap();
        let screen = Client::screen(server.port()).await;
        let remote = ask(&screen, REMOTE_INTENTS.refresh).await["port"].as_u64().unwrap() as u16;
        let code = ask(&screen, REMOTE_INTENTS.pair_start).await["code"].as_str().unwrap().to_owned();
        let name = root.path.rsplit('/').next().unwrap().to_owned();
        let ports = Ports { daemon: server.port(), remote, name, code, cookie: RefCell::default() };

        let mut differences = Vec::new();
        for (kind, port, list) in [("daemon", ports.daemon, &wire.daemon), ("remote", remote, &wire.remote)] {
            for some in list.chunks(32) {
                let answers = join_all(some.iter().map(|sent| ports.send(port, sent))).await;
                some.iter().zip(&answers).for_each(|(sent, answer)| compare(kind, sent, answer, &mut differences));
            }
        }
        for sent in &wire.pairing {
            let answer = ports.send(remote, sent).await;
            compare("pairing", sent, &answer, &mut differences);
        }
        screen.close();
        module.shutdown().await.unwrap();
        server.stop();
        store.close();
        assert!(differences.is_empty(), "{}\n{}", differences.len(), differences.join("\n"));
    });
}
