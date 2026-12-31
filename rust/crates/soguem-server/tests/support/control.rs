#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use jskit::rt::{self, LocalFuture, ready};
use jskit::{LineBuffer, Result, json};
use server_host::ClientRegistry;
use shared_protocol::{ControlMessage, ControlRequest, DaemonEndpoint, parse_control_line};
use soguem_server::control::{ControlServer, ControlServerOptions};
use soguem_server::peer::PeerVerifying;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::sync::Mutex;

struct Verdict(Option<String>);

impl PeerVerifying for Verdict {
    fn verify(&self, _pid: i64) -> LocalFuture<Result<Option<String>>> {
        ready(Ok(self.0.clone()))
    }
}

type Quitting = Rc<dyn Fn() -> LocalFuture<Result<()>>>;

pub struct Serving {
    pub path: String,
    pub clients: Rc<ClientRegistry>,
    server: ControlServer,
    _dir: TempDir,
}

impl Drop for Serving {
    fn drop(&mut self) {
        self.server.close();
    }
}

pub fn serve_with(refuse: Option<&str>, quitting: Quitting) -> Serving {
    let dir = tempfile::Builder::new().prefix("inv-control-").tempdir().unwrap();
    let path = dir.path().join("server.sock").to_string_lossy().into_owned();
    let clients = ClientRegistry::new();
    let server = ControlServer::new(ControlServerOptions {
        path: path.clone(),
        verifier: Rc::new(Verdict(refuse.map(str::to_owned))),
        clients: clients.clone(),
        endpoint: Rc::new(|| DaemonEndpoint { port: 4321, token: "secret".to_owned() }),
        build: Some("abc".to_owned()),
        quitting: Rc::new(move |_, _| quitting()),
        restart: Rc::new(|| None),
        pid_of: Rc::new(|_| Some(777)),
    });
    server.listen().unwrap();
    Serving { path, clients, server, _dir: dir }
}

pub fn serve() -> Serving {
    serve_with(None, Rc::new(|| ready(Ok(()))))
}

pub struct App {
    socket: Mutex<UnixStream>,
    lines: RefCell<LineBuffer>,
    received: RefCell<Vec<ControlMessage>>,
}

impl App {
    pub async fn open(path: &str) -> App {
        App { socket: Mutex::new(UnixStream::connect(path).await.unwrap()), lines: RefCell::new(LineBuffer::new()), received: RefCell::default() }
    }

    pub async fn send(&self, request: ControlRequest) {
        self.send_line(&format!("{}\n", json::stringify(&request))).await;
    }

    pub async fn send_line(&self, line: &str) {
        self.socket.lock().await.write_all(line.as_bytes()).await.unwrap();
    }

    async fn read(&self) {
        let mut chunk = [0; 4096];
        let mut socket = self.socket.lock().await;
        let count = tokio::time::timeout(Duration::from_millis(10), socket.read(&mut chunk)).await.ok().map(|count| count.unwrap());
        match count {
            Some(0) => rt::sleep(10).await,
            Some(count) => {
                let lines = self.lines.borrow_mut().push(&chunk[..count]);
                self.received.borrow_mut().extend(lines.iter().filter_map(|line| parse_control_line::<ControlMessage>(line)));
            }
            None => {}
        }
    }

    pub async fn events(&self, count: usize) -> Vec<String> {
        for _ in 0..100 {
            if self.received.borrow().len() >= count {
                break;
            }
            self.read().await;
        }
        self.received.borrow().iter().map(|message| json::to_value(message)["event"].as_str().unwrap_or_default().to_owned()).collect()
    }

    pub async fn next(&self, event: &str) -> ControlMessage {
        for _ in 0..100 {
            let found = self.received.borrow().iter().position(|message| json::to_value(message)["event"] == event);
            if let Some(index) = found {
                return self.received.borrow_mut().remove(index);
            }
            self.read().await;
        }
        panic!("{event} 가 오지 않았습니다");
    }
}
