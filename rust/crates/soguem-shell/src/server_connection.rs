use std::cell::{Cell, RefCell};
use std::io;
use std::path::Path;
use std::process::Stdio;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::lines::Utf8Stream;
use jskit::rt::{self, Deferred};
use jskit::{Error, LineBuffer, Result, bail, time};
use serde::{Deserialize, Serialize};
use shared_protocol::{ControlMessage, ControlRequest, DaemonEndpoint, control_socket_path, parse_control_line};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

const CONNECT_TIMEOUT_MS: i64 = 30_000;
const RETRY_MS: u64 = 300;
const QUIT_WAIT_MS: u64 = 5_000;
const RECONNECT_MS: u64 = 1000;
const RECONNECT_AFTER_CLOSE_MS: u64 = 300;
const RECONNECT_LIMIT_MS: u64 = 10_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerDownInfo {
    pub code: Option<i64>,
    pub signal: Option<String>,
    pub restarting: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnsureCommand {
    pub command: String,
    pub args: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerLaunch {
    pub home: String,
    pub ensure: EnsureCommand,
    pub helper: Option<String>,
    pub bundle: String,
    pub fresh: bool,
    pub bundle_build: Option<String>,
}

pub struct ServerConnectionOptions {
    pub launch: ServerLaunch,
    pub on_up: Rc<dyn Fn(DaemonEndpoint)>,
    pub on_down: Rc<dyn Fn(ServerDownInfo)>,
}

#[derive(Clone)]
struct Welcome {
    endpoint: DaemonEndpoint,
    build: Option<String>,
}

#[derive(Clone)]
enum Greeting {
    Welcome(Welcome),
    Refused(String),
}

enum Outgoing {
    Line(String),
    End,
}

struct ControlSocket {
    outgoing: UnboundedSender<Outgoing>,
    destroyed: Cell<bool>,
    closing: Deferred<()>,
}

impl ControlSocket {
    fn new(writer: OwnedWriteHalf) -> Rc<Self> {
        let (outgoing, queue) = unbounded_channel();
        rt::spawn(write_lines(writer, queue));
        Rc::new(ControlSocket { outgoing, destroyed: Cell::new(false), closing: Deferred::new() })
    }

    fn send(&self, request: &ControlRequest) {
        if self.destroyed.get() {
            return;
        }
        let _ = self.outgoing.send(Outgoing::Line(format!("{}\n", jskit::json::stringify(request))));
    }

    fn end(&self) {
        let _ = self.outgoing.send(Outgoing::End);
    }

    fn destroy(&self) {
        self.destroyed.set(true);
        self.closing.resolve(());
    }
}

async fn write_lines(mut writer: OwnedWriteHalf, mut queue: UnboundedReceiver<Outgoing>) {
    while let Some(Outgoing::Line(line)) = queue.recv().await {
        if writer.write_all(line.as_bytes()).await.is_err() {
            return;
        }
    }
    let _ = writer.shutdown().await;
}

struct Helper {
    stdin: RefCell<Option<UnboundedSender<String>>>,
}

impl Helper {
    fn write(&self, data: String) {
        if let Some(stdin) = &*self.stdin.borrow() {
            let _ = stdin.send(data);
        }
    }

    fn end(&self) {
        self.stdin.borrow_mut().take();
    }
}

async fn feed_helper(mut stdin: ChildStdin, mut queue: UnboundedReceiver<String>) {
    while let Some(data) = queue.recv().await {
        if stdin.write_all(data.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            return;
        }
    }
}

fn system_error(call: &str, path: &str, error: &io::Error) -> Error {
    let code = match error.raw_os_error() {
        Some(2) => "ENOENT",
        Some(13) => "EACCES",
        Some(61) => "ECONNREFUSED",
        Some(20) => "ENOTDIR",
        Some(38) => "ENOTSOCK",
        _ => return Error::msg(format!("{call} {path}: {error}")),
    };
    Error::msg(format!("{call} {code} {path}"))
}

pub struct ServerConnection {
    options: ServerConnectionOptions,
    socket: RefCell<Option<Rc<ControlSocket>>>,
    endpoint: RefCell<Option<Deferred<Result<DaemonEndpoint>>>>,
    helpers: RefCell<IndexMap<String, Rc<Helper>>>,
    quitting: Cell<bool>,
    ensured_once: Cell<bool>,
    requirement: RefCell<Option<Deferred<Option<String>>>>,
    quit_ready: RefCell<Option<Deferred<()>>>,
    reconnect_delay: Cell<u64>,
}

impl ServerConnection {
    pub fn new(options: ServerConnectionOptions) -> Rc<Self> {
        Rc::new(ServerConnection {
            options,
            socket: RefCell::new(None),
            endpoint: RefCell::new(None),
            helpers: RefCell::new(IndexMap::new()),
            quitting: Cell::new(false),
            ensured_once: Cell::new(false),
            requirement: RefCell::new(None),
            quit_ready: RefCell::new(None),
            reconnect_delay: Cell::new(RECONNECT_MS),
        })
    }

    pub async fn ensure(self: &Rc<Self>) -> Result<DaemonEndpoint> {
        let endpoint = self.shared_endpoint();
        endpoint.wait().await
    }

    fn shared_endpoint(self: &Rc<Self>) -> Deferred<Result<DaemonEndpoint>> {
        if let Some(endpoint) = &*self.endpoint.borrow() {
            return endpoint.clone();
        }
        let endpoint = Deferred::new();
        *self.endpoint.borrow_mut() = Some(endpoint.clone());
        let this = self.clone();
        let settled = endpoint.clone();
        rt::spawn(async move {
            let outcome = rt::caught(this.attach()).await.flatten();
            match &outcome {
                Ok(value) => {
                    this.reconnect_delay.set(RECONNECT_MS);
                    (this.options.on_up)(value.clone());
                }
                Err(error) => {
                    *this.endpoint.borrow_mut() = None;
                    (this.options.on_down)(ServerDownInfo {
                        code: None,
                        signal: None,
                        restarting: !this.quitting.get(),
                        reason: Some(shared_base::error_message(error)),
                    });
                    this.schedule_reconnect();
                }
            }
            settled.resolve(outcome);
        });
        endpoint
    }

    pub async fn shutdown(&self, relaunch: bool) {
        self.quitting.set(true);
        let socket = self.socket.borrow().clone();
        if let Some(socket) = socket.as_ref().filter(|socket| !socket.destroyed.get()) {
            let ready = Deferred::new();
            *self.quit_ready.borrow_mut() = Some(ready.clone());
            socket.send(&ControlRequest::Quitting { relaunch: Some(relaunch) });
            rt::within(QUIT_WAIT_MS, ready.wait()).await;
        }
        self.end_helpers();
        if let Some(socket) = socket {
            socket.end();
            rt::tick().await;
        }
    }

    fn end_helpers(&self) {
        for helper in self.helpers.borrow().values() {
            helper.end();
        }
    }

    fn schedule_reconnect(self: &Rc<Self>) {
        if self.quitting.get() {
            return;
        }
        let delay = self.reconnect_delay.get();
        self.reconnect_delay.set((delay * 2).min(RECONNECT_LIMIT_MS));
        let this = self.clone();
        rt::set_timeout(delay, move || {
            if !this.quitting.get() {
                this.shared_endpoint();
            }
        });
    }

    async fn attach(self: &Rc<Self>) -> Result<DaemonEndpoint> {
        let temporary = std::env::temp_dir().to_string_lossy().into_owned();
        let path = control_socket_path(&self.options.launch.home, &temporary);
        if self.options.launch.fresh && !self.ensured_once.get() {
            self.run_ensure(true).await?;
        }
        let deadline = time::now_ms() + CONNECT_TIMEOUT_MS;
        let mut ensured = self.ensured_once.get();
        let mut refused_once = false;
        loop {
            match self.hello(&path).await {
                Ok(Greeting::Welcome(welcome)) => {
                    self.follow_build(welcome.build.as_deref()).await;
                    return Ok(welcome.endpoint);
                }
                Ok(Greeting::Refused(reason)) => {
                    if refused_once {
                        bail!("{reason}");
                    }
                    refused_once = true;
                    self.run_ensure(false).await?;
                }
                Err(_) if !ensured => {
                    ensured = true;
                    self.run_ensure(false).await?;
                }
                Err(error) => {
                    if time::now_ms() > deadline {
                        bail!("서버에 붙지 못했습니다: {}", error.message());
                    }
                    rt::sleep(RETRY_MS).await;
                }
            }
        }
    }

    async fn follow_build(&self, running: Option<&str>) {
        let wanted = self.options.launch.bundle_build.as_deref();
        if wanted.is_none() || running == wanted {
            return;
        }
        let _ = self.run_ensure(false).await;
        self.send(&ControlRequest::Restart);
    }

    async fn hello(self: &Rc<Self>, path: &str) -> Result<Greeting> {
        let stream = UnixStream::connect(path).await.map_err(|error| system_error("connect", path, &error))?;
        let (reader, writer) = stream.into_split();
        let socket = ControlSocket::new(writer);
        socket.send(&ControlRequest::Hello);
        let greeting = Deferred::new();
        rt::spawn(self.clone().read_messages(reader, socket, greeting.clone()));
        greeting.wait().await
    }

    async fn read_messages(self: Rc<Self>, mut reader: OwnedReadHalf, socket: Rc<ControlSocket>, greeting: Deferred<Result<Greeting>>) {
        let mut lines = LineBuffer::new();
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let read = tokio::select! {
                read = reader.read(&mut chunk) => read,
                _ = socket.closing.wait() => break,
            };
            match read {
                Ok(0) => break,
                Ok(count) => {
                    for line in lines.push(&chunk[..count]) {
                        if let Some(message) = parse_control_line::<ControlMessage>(&line) {
                            self.accept(message, &socket, &greeting);
                        }
                    }
                }
                Err(error) => {
                    greeting.resolve(Err(Error::from(error)));
                    break;
                }
            }
        }
        socket.destroy();
        greeting.resolve(Err(Error::msg("서버가 답하기 전에 끊었습니다")));
        self.closed(&socket);
    }

    fn accept(self: &Rc<Self>, message: ControlMessage, socket: &Rc<ControlSocket>, greeting: &Deferred<Result<Greeting>>) {
        if greeting.settled() {
            self.receive(message);
            return;
        }
        match message {
            ControlMessage::Welcome { port, token, build, .. } => {
                *self.socket.borrow_mut() = Some(socket.clone());
                greeting.resolve(Ok(Greeting::Welcome(Welcome { endpoint: DaemonEndpoint { port, token }, build })));
            }
            ControlMessage::Refused { reason } => {
                greeting.resolve(Ok(Greeting::Refused(reason)));
                socket.destroy();
            }
            other => self.receive(other),
        }
    }

    fn closed(self: &Rc<Self>, socket: &Rc<ControlSocket>) {
        let current = self.socket.borrow().as_ref().is_some_and(|current| Rc::ptr_eq(current, socket));
        if !current {
            return;
        }
        *self.socket.borrow_mut() = None;
        *self.endpoint.borrow_mut() = None;
        self.end_helpers();
        self.helpers.borrow_mut().clear();
        self.settle_quit();
        if self.quitting.get() {
            return;
        }
        (self.options.on_down)(ServerDownInfo { code: None, signal: None, restarting: true, reason: None });
        self.reconnect_delay.set(RECONNECT_AFTER_CLOSE_MS);
        self.schedule_reconnect();
    }

    fn settle_quit(&self) {
        let ready = self.quit_ready.borrow().clone();
        if let Some(ready) = ready {
            ready.resolve(());
        }
    }

    fn send(&self, request: &ControlRequest) {
        if let Some(socket) = &*self.socket.borrow() {
            socket.send(request);
        }
    }

    fn receive(self: &Rc<Self>, message: ControlMessage) {
        match message {
            ControlMessage::QuitReady => self.settle_quit(),
            ControlMessage::HelperSpawn { id, args } => self.spawn_helper(id, args),
            ControlMessage::HelperStdin { id, data } => {
                if let Some(helper) = self.helper(&id) {
                    helper.write(data);
                }
            }
            ControlMessage::HelperClose { id } => {
                if let Some(helper) = self.helper(&id) {
                    helper.end();
                }
            }
            _ => {}
        }
    }

    fn helper(&self, id: &str) -> Option<Rc<Helper>> {
        self.helpers.borrow().get(id).cloned()
    }

    fn spawn_helper(self: &Rc<Self>, id: String, args: Vec<String>) {
        let Some(program) = self.options.launch.helper.as_deref().filter(|helper| Path::new(helper).exists()) else {
            let error = "이 앱에 녹음 헬퍼(meeting-audio)가 없습니다".to_owned();
            self.send(&ControlRequest::HelperExit { id, code: -1, error: Some(error) });
            return;
        };
        let spawned = Command::new(program).args(&args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::inherit()).spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                let error = system_error("spawn", program, &error).message();
                self.send(&ControlRequest::HelperExit { id, code: -1, error: Some(error) });
                return;
            }
        };
        let (stdin, queue) = unbounded_channel();
        if let Some(pipe) = child.stdin.take() {
            rt::spawn(feed_helper(pipe, queue));
        }
        self.helpers.borrow_mut().insert(id.clone(), Rc::new(Helper { stdin: RefCell::new(Some(stdin)) }));
        rt::spawn(self.clone().follow_helper(id, child));
    }

    async fn follow_helper(self: Rc<Self>, id: String, mut child: Child) {
        if let Some(mut stdout) = child.stdout.take() {
            let mut decoder = Utf8Stream::default();
            let mut chunk = vec![0u8; 64 * 1024];
            while let Ok(count) = stdout.read(&mut chunk).await {
                let data = if count == 0 { decoder.finish() } else { decoder.push(&chunk[..count]) };
                if !data.is_empty() {
                    self.send(&ControlRequest::HelperStdout { id: id.clone(), data });
                }
                if count == 0 {
                    break;
                }
            }
        }
        let code = child.wait().await.ok().and_then(|status| status.code()).map_or(-1, i64::from);
        if self.helpers.borrow_mut().shift_remove(&id).is_none() {
            return;
        }
        self.send(&ControlRequest::HelperExit { id, code, error: None });
    }

    async fn own_requirement(&self) -> Option<String> {
        let requirement = self.requirement.borrow_mut().get_or_insert_with(|| rt::start(designated_requirement(self.options.launch.bundle.clone()))).clone();
        requirement.wait().await
    }

    async fn run_ensure(&self, fresh: bool) -> Result<()> {
        self.ensured_once.set(true);
        let outcome = self.ensure_service(fresh).await;
        if outcome.is_err() {
            self.ensured_once.set(false);
        }
        outcome
    }

    async fn ensure_service(&self, fresh: bool) -> Result<()> {
        let requirement = self.own_requirement().await;
        let launch = &self.options.launch;
        let mut command = Command::new(&launch.ensure.command);
        command.args(&launch.ensure.args);
        if let Some(requirement) = &requirement {
            command.args(["--client-requirement", requirement]);
        }
        if fresh {
            command.arg("--fresh");
        }
        let output = command.env("SOGUEM_HOME", &launch.home).stdin(Stdio::null()).output().await;
        let text = output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned()).unwrap_or_default();
        let last = jskit::text::trim(&text).split('\n').next_back().unwrap_or_default();
        let result = parse_control_line::<serde_json::Map<String, serde_json::Value>>(last);
        match result.as_ref().and_then(|result| result.get("error")) {
            Some(error) => bail!("{}", jskit::json::display(error)),
            None => Ok(()),
        }
    }
}

async fn designated_requirement(bundle: String) -> Option<String> {
    let output = Command::new("/usr/bin/codesign").args(["-d", "-r-", &bundle]).stdin(Stdio::null()).output().await.ok()?;
    parse_requirement(&format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr)))
}

pub fn parse_requirement(text: &str) -> Option<String> {
    let line = text.split('\n').find(|line| line.contains("designated =>"))?;
    let (_, requirement) = line.rsplit_once("designated =>")?;
    Some(jskit::text::trim(requirement).to_owned()).filter(|requirement| !requirement.is_empty())
}
