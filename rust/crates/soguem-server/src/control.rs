use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use httpkit::{BodySender, BodyStream, body_channel};
use indexmap::IndexMap;
use jskit::rt::{self, Deferred, LocalFuture, Task};
use jskit::{LineBuffer, Result, json};
use server_data::sys::{dirname, exists, mkdir_all, system_error, unlink};
use server_host::{AttachedClient, ClientRegistry, HelperProcess};
use shared_base::{error_message, now, t};
use shared_protocol::{ControlMessage, ControlRequest, DaemonEndpoint, parse_control_line};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use crate::peer::PeerVerifying;

pub type PidOf = Rc<dyn Fn(&UnixStream) -> Option<i64>>;

#[derive(Clone)]
pub struct ControlServerOptions {
    pub path: String,
    pub verifier: Rc<dyn PeerVerifying>,
    pub clients: Rc<ClientRegistry>,
    pub endpoint: Rc<dyn Fn() -> DaemonEndpoint>,
    pub build: Option<String>,
    pub quitting: Rc<dyn Fn(Rc<dyn AttachedClient>, bool) -> LocalFuture<Result<()>>>,
    pub restart: Rc<dyn Fn() -> Option<String>>,
    pub pid_of: PidOf,
}

pub struct ControlServer {
    options: Rc<ControlServerOptions>,
    started_at: String,
    accepting: RefCell<Option<Task>>,
}

impl ControlServer {
    pub fn new(options: ControlServerOptions) -> Self {
        ControlServer { options: Rc::new(options), started_at: now(), accepting: RefCell::new(None) }
    }

    pub fn listen(&self) -> Result<()> {
        let path = &self.options.path;
        mkdir_all(&dirname(path))?;
        if exists(path) {
            unlink(path)?;
        }
        let named = |call: &'static str| move |error: std::io::Error| system_error(&error, call, &format!("'{path}'"));
        let listener = UnixListener::bind(path).map_err(named("listen"))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(named("chmod"))?;
        let (options, started_at) = (self.options.clone(), self.started_at.clone());
        let accepting = rt::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((socket, _)) => Link::accept(socket, options.clone(), started_at.clone()),
                    Err(_) => rt::sleep(10).await,
                }
            }
        });
        *self.accepting.borrow_mut() = Some(accepting);
        Ok(())
    }

    pub fn close(&self) {
        if let Some(accepting) = self.accepting.take() {
            accepting.cancel();
        }
        let _ = unlink(&self.options.path);
    }
}

struct PendingHelper {
    stdout: BodySender,
    exited: Deferred<i64>,
}

impl PendingHelper {
    fn end(&self, code: i64) {
        self.stdout.close();
        self.exited.resolve(code);
    }
}

struct Link {
    options: Rc<ControlServerOptions>,
    started_at: String,
    pid: Option<i64>,
    outgoing: UnboundedSender<Option<String>>,
    helpers: RefCell<IndexMap<String, PendingHelper>>,
    client: RefCell<Option<Rc<dyn AttachedClient>>>,
    verifying: Cell<bool>,
    destroyed: Cell<bool>,
}

struct RemoteClient {
    pid: i64,
    link: Rc<Link>,
}

struct RemoteHelper {
    id: String,
    link: Rc<Link>,
    stdout: RefCell<Option<BodyStream>>,
    exited: Deferred<i64>,
}

impl AttachedClient for RemoteClient {
    fn pid(&self) -> i64 {
        self.pid
    }

    fn spawn_helper(&self, args: &[String]) -> Result<Rc<dyn HelperProcess>> {
        let id = uuid::Uuid::new_v4().to_string();
        let (sender, stdout) = body_channel();
        let exited = Deferred::new();
        self.link.helpers.borrow_mut().insert(id.clone(), PendingHelper { stdout: sender, exited: exited.clone() });
        self.link.send(&ControlMessage::HelperSpawn { id: id.clone(), args: args.to_vec() });
        Ok(Rc::new(RemoteHelper { id, link: self.link.clone(), stdout: RefCell::new(Some(stdout)), exited }))
    }
}

impl HelperProcess for RemoteHelper {
    fn stdout(&self) -> BodyStream {
        self.stdout.take().unwrap_or_else(|| Box::pin(futures::stream::empty()))
    }

    fn exited(&self) -> Deferred<i64> {
        self.exited.clone()
    }

    fn write(&self, data: &str) {
        self.link.send(&ControlMessage::HelperStdin { id: self.id.clone(), data: data.to_owned() });
    }

    fn close(&self) {
        self.link.send(&ControlMessage::HelperClose { id: self.id.clone() });
    }
}

impl Link {
    fn accept(socket: UnixStream, options: Rc<ControlServerOptions>, started_at: String) {
        let pid = (options.pid_of)(&socket);
        let (reader, writer) = socket.into_split();
        let (outgoing, queue) = unbounded_channel();
        rt::spawn(write_lines(writer, queue));
        let link = Rc::new(Link {
            options,
            started_at,
            pid,
            outgoing,
            helpers: RefCell::default(),
            client: RefCell::new(None),
            verifying: Cell::new(false),
            destroyed: Cell::new(false),
        });
        rt::spawn(link.follow(reader));
    }

    async fn follow(self: Rc<Self>, mut reader: OwnedReadHalf) {
        let mut lines = LineBuffer::new();
        let mut chunk = vec![0; 64 * 1024];
        while let Ok(count @ 1..) = reader.read(&mut chunk).await {
            for line in lines.push(&chunk[..count]) {
                if let Some(request) = parse_control_line(&line) {
                    let _ = rt::attempt(|| self.handle(request));
                }
            }
        }
        self.closed();
    }

    fn send(&self, message: &ControlMessage) {
        if !self.destroyed.get() {
            let _ = self.outgoing.send(Some(format!("{}\n", json::stringify(message))));
        }
    }

    fn end(&self) {
        let _ = self.outgoing.send(None);
    }

    fn closed(&self) {
        self.destroyed.set(true);
        self.end();
        if let Some(client) = self.client.take() {
            self.options.clients.detach(&client);
        }
        let helpers = self.helpers.take();
        for helper in helpers.values() {
            helper.end(-1);
        }
    }

    fn welcome(&self) {
        let DaemonEndpoint { port, token } = (self.options.endpoint)();
        self.send(&ControlMessage::Welcome { port, token, pid: i64::from(std::process::id()), build: self.options.build.clone() });
    }

    fn refuse(&self, reason: String) {
        self.send(&ControlMessage::Refused { reason });
        self.end();
    }

    async fn hello(self: &Rc<Self>) {
        let Some(pid) = self.pid else { return self.refuse(t!("Couldn't read the peer's pid")) };
        match self.options.verifier.verify(pid).await {
            Ok(None) => {}
            Ok(Some(reason)) => return self.refuse(reason),
            Err(error) => return self.refuse(error_message(error)),
        }
        if self.destroyed.get() {
            return;
        }
        let client: Rc<dyn AttachedClient> = Rc::new(RemoteClient { pid, link: self.clone() });
        *self.client.borrow_mut() = Some(client.clone());
        self.options.clients.attach(client);
        self.welcome();
    }

    fn handle(self: &Rc<Self>, request: ControlRequest) {
        match request {
            ControlRequest::Hello => {
                if self.verifying.replace(true) {
                    return;
                }
                let attached = self.client.borrow().is_some();
                if attached {
                    self.welcome();
                }
                let link = self.clone();
                rt::spawn(async move {
                    if !attached && rt::caught(link.hello()).await.is_err() {
                        link.end();
                    }
                    link.verifying.set(false);
                });
            }
            ControlRequest::Ping => self.send(&ControlMessage::Pong {
                pid: i64::from(std::process::id()),
                build: self.options.build.clone(),
                attended: self.options.clients.attended() as i64,
                started_at: self.started_at.clone(),
            }),
            ControlRequest::Quitting { relaunch } => {
                let Some(client) = self.client.borrow().clone() else { return };
                let (link, quitting) = (self.clone(), rt::attempt(|| (self.options.quitting)(client, relaunch == Some(true))));
                rt::spawn(async move {
                    if let Ok(quitting) = quitting {
                        let _ = rt::caught(quitting).await;
                    }
                    link.send(&ControlMessage::QuitReady);
                });
            }
            ControlRequest::Restart => {
                if self.client.borrow().is_none() {
                    return;
                }
                let reason = (self.options.restart)();
                self.send(&ControlMessage::Restart { accepted: reason.is_none(), reason });
            }
            ControlRequest::HelperStdout { id, data } => {
                if let Some(helper) = self.helpers.borrow().get(&id) {
                    helper.stdout.send(data);
                }
            }
            ControlRequest::HelperExit { id, code, .. } => {
                let helper = self.helpers.borrow_mut().shift_remove(&id);
                if let Some(helper) = helper {
                    helper.end(code);
                }
            }
        }
    }
}

async fn write_lines(mut writer: OwnedWriteHalf, mut queue: UnboundedReceiver<Option<String>>) {
    while let Some(Some(line)) = queue.recv().await {
        if writer.write_all(line.as_bytes()).await.is_err() {
            return;
        }
    }
    let _ = writer.shutdown().await;
}
