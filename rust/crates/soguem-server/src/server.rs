use std::cell::{Cell, OnceCell, RefCell, RefMut};
use std::rc::{Rc, Weak};

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use httpkit::{
    Address, BodySender, Bytes, Handler, Message, Request, Response, SendStatus, Server, SocketHandler, SocketOptions, WebSocket, bind, body_channel,
};
use indexmap::{IndexMap, IndexSet};
use jskit::regex::RegexExt;
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Result, Value, bail, json, re, text};
use percent_encoding::percent_decode_str;
use serde::Serialize;
use server_host::{HostServer, IntentHandler, RemoteListener, RemoteListenerOptions, StreamHandler, StreamPeer, StreamSession};
use shared_base::{characters, error_message, t};
use shared_protocol::{
    CLI_CALL_HEADERS, CLI_INTENT_PREFIX, CLI_PROTOCOL, CLI_PROTOCOL_HEADER, CLI_STREAM_TYPE, CliCall, CliFailure, CliStreamLine, ReplyMessage, STREAM_PATH,
    ServerMessage, parse_client_message,
};

const REPLY_CACHE_LIMIT: usize = 2000;

const REPLY_CACHE_CHARACTERS: usize = 32_000_000;

const CLI_PATH: &str = "/cli/";

const TICK_MS: u64 = 4_000;

const REMOTE_REPLY_PREFIX: &str = "remote:";

const REASON_BYTES: usize = 123;

fn decoded(text: &str) -> Option<String> {
    if re!("%(?![0-9A-Fa-f]{2})").test(text) {
        return None;
    }
    percent_decode_str(text).decode_utf8().ok().map(|text| text.into_owned())
}

fn cli_call_of(request: &Request, log: Rc<dyn Fn(&str)>) -> CliCall {
    let cwd = request.header(CLI_CALL_HEADERS.cwd).filter(|raw| !raw.is_empty()).and_then(decoded);
    CliCall { log, signal: request.signal.clone(), cwd }
}

struct RemoteFilter {
    allows_topic: Rc<dyn Fn(&str) -> bool>,
    allows_intent: Rc<dyn Fn(&str) -> bool>,
}

struct Client {
    socket: Rc<WebSocket>,
    remote: Option<Rc<RemoteFilter>>,
}

impl Client {
    fn allows_topic(&self, topic: &str) -> bool {
        self.remote.as_ref().is_none_or(|remote| (remote.allows_topic)(topic))
    }
}

struct Topic {
    rev: i64,
    json: Rc<str>,
}

enum Owing {
    Topic(String),
    Reply(String),
}

struct Owed {
    topics: IndexSet<String>,
    replies: IndexSet<String>,
}

fn state_text(topic: &str, rev: i64, json: &str) -> String {
    format!(r#"{{"type":"state","topic":{},"rev":{rev},"value":{json}}}"#, json::stringify(topic))
}

pub struct DaemonServerOptions {
    pub token: String,
    pub intents: IndexMap<String, IntentHandler>,
    pub cli_token: Option<String>,
    pub port: Option<u16>,
    pub reply_cache_characters: Option<usize>,
    pub backpressure_limit: Option<usize>,
}

impl DaemonServerOptions {
    pub fn new(token: &str) -> Self {
        DaemonServerOptions {
            token: token.to_owned(),
            intents: IndexMap::new(),
            cli_token: None,
            port: None,
            reply_cache_characters: None,
            backpressure_limit: None,
        }
    }
}

pub struct DaemonServer {
    this: Weak<DaemonServer>,
    token: String,
    cli_token: Option<String>,
    server: OnceCell<Server>,
    clients: RefCell<IndexMap<u64, Rc<Client>>>,
    stream_handlers: RefCell<IndexMap<String, StreamHandler>>,
    routes: RefCell<IndexMap<String, Handler>>,
    topics: RefCell<IndexMap<String, Topic>>,
    replies: RefCell<IndexMap<String, Deferred<Rc<str>>>>,
    reply_sizes: RefCell<IndexMap<String, usize>>,
    reply_characters: Cell<usize>,
    reply_cache_characters: usize,
    lagging: RefCell<IndexMap<u64, Owed>>,
    intents: RefCell<IndexMap<String, IntentHandler>>,
    socket_options: SocketOptions,
}

impl DaemonServer {
    pub fn new(options: DaemonServerOptions) -> Result<Rc<Self>> {
        let DaemonServerOptions { token, intents, cli_token, port, reply_cache_characters, backpressure_limit } = options;
        if token.is_empty() {
            bail!("토큰 없이 데몬 서버를 열 수 없습니다");
        }
        let mut socket_options = SocketOptions::default();
        if let Some(limit) = backpressure_limit {
            socket_options.backpressure_limit = limit;
        }
        let daemon = Rc::new_cyclic(|this| DaemonServer {
            this: this.clone(),
            token,
            cli_token: cli_token.filter(|token| !token.is_empty()),
            server: OnceCell::new(),
            clients: RefCell::default(),
            stream_handlers: RefCell::default(),
            routes: RefCell::default(),
            topics: RefCell::default(),
            replies: RefCell::default(),
            reply_sizes: RefCell::default(),
            reply_characters: Cell::new(0),
            reply_cache_characters: reply_cache_characters.unwrap_or(REPLY_CACHE_CHARACTERS),
            lagging: RefCell::default(),
            intents: RefCell::new(intents),
            socket_options,
        });
        let this = daemon.clone();
        let server = bind(Address::loopback(port.unwrap_or(0)), Rc::new(move |request| this.serve(request)))?;
        let _ = daemon.server.set(server);
        Ok(daemon)
    }

    pub fn port(&self) -> u16 {
        self.server.get().map_or(0, Server::port)
    }

    pub fn publish<T: Serialize + ?Sized>(&self, topic: &str, value: &T) {
        self.publish_json(topic, &json::stringify(value).into());
    }

    pub fn emit<T: Serialize + ?Sized>(&self, topic: &str, value: &T) {
        self.emit_json(topic, &json::stringify(value));
    }

    pub fn stop(&self) {
        if let Some(server) = self.server.get() {
            server.stop(true);
        }
        self.clients.borrow_mut().clear();
    }

    fn open_door(self: &Rc<Self>, options: RemoteListenerOptions) -> Result<Rc<dyn RemoteListener>> {
        let RemoteListenerOptions { port, socket_path, admit, allows_topic, allows_intent, serve } = options;
        let filter = Rc::new(RemoteFilter { allows_topic, allows_intent });
        let (daemon, remote) = (self.clone(), filter.clone());
        let answer: Handler = Rc::new(move |request| {
            let upgrade = request.path() == socket_path;
            if let Some(refused) = admit(&request, upgrade) {
                return rt::ready(refused);
            }
            if !upgrade {
                return serve(request);
            }
            rt::ready(daemon.upgraded(&request, Rc::new(StateSocket { daemon: daemon.clone(), remote: Some(remote.clone()) })))
        });
        let server = bind(Address::loopback(port), answer)?;
        Ok(Rc::new(RemoteDoor { daemon: self.clone(), server, filter }))
    }

    fn serve(self: &Rc<Self>, request: Request) -> LocalFuture<Response> {
        let path = request.path();
        if let Some(operation) = path.strip_prefix(CLI_PATH) {
            let (daemon, operation) = (self.clone(), operation.to_owned());
            return rt::boxed(async move { daemon.serve_cli(request, &operation).await });
        }
        let route = self.routes.borrow().iter().find(|(prefix, _)| path.starts_with(prefix.as_str())).map(|(_, route)| route.clone());
        if let Some(route) = route {
            return route(request);
        }
        if request.query("token").as_ref() != Some(&self.token) {
            return rt::ready(Response::text(401, "unauthorized"));
        }
        rt::ready(match path.strip_prefix(STREAM_PATH) {
            Some(name) => self.open_stream(&request, name),
            None => self.upgraded(&request, Rc::new(StateSocket { daemon: self.clone(), remote: None })),
        })
    }

    fn upgraded(&self, request: &Request, socket: Rc<dyn SocketHandler>) -> Response {
        request.upgrade(socket, self.socket_options.clone()).unwrap_or_else(|| Response::text(426, "websocket only"))
    }

    fn open_stream(&self, request: &Request, name: &str) -> Response {
        let Some(open) = self.stream_handlers.borrow().get(name).cloned() else { return Response::text(404, "no such stream") };
        let mut params = request.queries();
        params.shift_remove("token");
        self.upgraded(request, Rc::new(StreamSocket { open, params, events: OnceCell::new() }))
    }

    fn snapshot(&self) -> Vec<Rc<Client>> {
        self.clients.borrow().values().cloned().collect()
    }

    fn publish_json(&self, topic: &str, json: &Rc<str>) {
        {
            let mut topics = self.topics.borrow_mut();
            let rev = topics.get(topic).map_or(0, |known| known.rev) + 1;
            topics.insert(topic.to_owned(), Topic { rev, json: json.clone() });
        }
        for client in self.snapshot() {
            let owed = self.lagging.borrow().get(&client.socket.id()).is_some_and(|owed| owed.topics.contains(topic));
            if !owed {
                self.deliver_state(&client, topic);
            }
        }
    }

    fn emit_json(&self, topic: &str, json: &str) {
        self.broadcast(topic, &format!(r#"{{"type":"event","topic":{},"value":{json}}}"#, json::stringify(topic)));
    }

    fn broadcast(&self, topic: &str, text: &str) {
        for client in self.snapshot() {
            if client.allows_topic(topic) {
                self.deliver(&client, text);
            }
        }
    }

    fn sent(client: &Client, text: &str) -> bool {
        client.socket.send_text(text) == SendStatus::Sent || !client.socket.is_open()
    }

    fn owe(&self, client: &Client) -> RefMut<'_, Owed> {
        RefMut::map(self.lagging.borrow_mut(), |lagging| {
            lagging.entry(client.socket.id()).or_insert_with(|| Owed { topics: self.topics.borrow().keys().cloned().collect(), replies: IndexSet::new() })
        })
    }

    fn deliver(&self, client: &Client, text: &str) {
        if !Self::sent(client, text) {
            self.owe(client);
        }
    }

    fn deliver_reply(&self, client: &Client, text: &str, key: &str) -> bool {
        let sent = Self::sent(client, text);
        if !sent {
            self.owe(client).replies.insert(key.to_owned());
        }
        sent
    }

    fn deliver_state(&self, client: &Client, name: &str) -> bool {
        let text = self.topics.borrow().get(name).filter(|_| client.allows_topic(name)).map(|topic| state_text(name, topic.rev, &topic.json));
        let sent = text.is_none_or(|text| Self::sent(client, &text));
        if !sent {
            self.owe(client).topics.insert(name.to_owned());
        }
        sent
    }

    fn send_topics(&self, client: &Client) {
        let names: Vec<String> = self.topics.borrow().keys().cloned().collect();
        for name in names {
            self.deliver_state(client, &name);
        }
    }

    fn client(&self, socket: &WebSocket) -> Option<Rc<Client>> {
        self.clients.borrow().get(&socket.id()).cloned()
    }

    fn deliver_later(self: &Rc<Self>, socket: Rc<WebSocket>, reply: Deferred<Rc<str>>, key: String) {
        let daemon = self.clone();
        rt::spawn(async move {
            let text = reply.wait().await;
            daemon.weigh_reply(&key, text::len(&text));
            if let Some(client) = daemon.client(&socket) {
                daemon.deliver_reply(&client, &text, &key);
            }
        });
    }

    fn next_owed(&self, id: u64) -> Option<Owing> {
        let mut lagging = self.lagging.borrow_mut();
        let owed = lagging.get_mut(&id)?;
        if let Some(topic) = owed.topics.shift_remove_index(0) {
            return Some(Owing::Topic(topic));
        }
        if let Some(reply) = owed.replies.shift_remove_index(0) {
            return Some(Owing::Reply(reply));
        }
        lagging.shift_remove(&id);
        None
    }

    fn catch_up(&self, socket: &Rc<WebSocket>) {
        let Some(client) = self.client(socket) else { return };
        while let Some(owing) = self.next_owed(socket.id()) {
            let sent = match owing {
                Owing::Topic(name) => self.deliver_state(&client, &name),
                Owing::Reply(key) => {
                    let reply = self.replies.borrow().get(&key).and_then(Deferred::peek);
                    reply.is_none_or(|text| self.deliver_reply(&client, &text, &key))
                }
            };
            if !sent {
                return;
            }
        }
    }

    fn receive(self: &Rc<Self>, socket: &Rc<WebSocket>, remote: Option<&RemoteFilter>, raw: &str) {
        let Some(message) = parse_client_message(raw) else { return };
        let key = if remote.is_some() { format!("{REMOTE_REPLY_PREFIX}{}", message.id) } else { message.id.clone() };
        let refused = remote.is_some_and(|remote| !(remote.allows_intent)(&message.name));
        let reply = if refused {
            let error = t!("This intent can't be called from the phone: {name}", name = message.name);
            Deferred::resolved(reply_text(message.id, Err(error)))
        } else {
            self.run(message.id, &message.name, message.args, &key)
        };
        self.deliver_later(socket.clone(), reply, key);
    }

    fn run(&self, id: String, name: &str, args: Option<Value>, key: &str) -> Deferred<Rc<str>> {
        if let Some(known) = self.replies.borrow().get(key) {
            return known.clone();
        }
        let handler = if name.starts_with(CLI_INTENT_PREFIX) { None } else { self.intents.borrow().get(name).cloned() };
        let reply = match handler {
            Some(handler) => {
                let answering = answered(&handler, args, None);
                rt::start(async move { reply_text(id, answering.await.map_err(error_message)) })
            }
            None => Deferred::resolved(reply_text(id, Err(t!("Unknown intent: {name}", name = name)))),
        };
        self.replies.borrow_mut().insert(key.to_owned(), reply.clone());
        if self.replies.borrow().len() > REPLY_CACHE_LIMIT {
            self.forget_oldest_reply();
        }
        reply
    }

    fn weigh_reply(&self, key: &str, size: usize) {
        if !self.replies.borrow().contains_key(key) || self.reply_sizes.borrow().contains_key(key) {
            return;
        }
        self.reply_sizes.borrow_mut().insert(key.to_owned(), size);
        self.reply_characters.set(self.reply_characters.get() + size);
        while self.reply_characters.get() > self.reply_cache_characters && self.replies.borrow().first().is_some_and(|(oldest, _)| oldest != key) {
            self.forget_oldest_reply();
        }
    }

    fn forget_oldest_reply(&self) {
        let Some((oldest, _)) = self.replies.borrow_mut().shift_remove_index(0) else { return };
        let size = self.reply_sizes.borrow_mut().shift_remove(&oldest).unwrap_or(0);
        self.reply_characters.set(self.reply_characters.get() - size);
    }

    async fn serve_cli(&self, request: Request, operation: &str) -> Response {
        let expected = self.cli_token.as_ref().map(|token| format!("Bearer {token}"));
        if expected.is_none() || request.header("authorization") != expected.as_deref() {
            return Response::text(401, "unauthorized");
        }
        self.answer_cli(request, operation).await.with(CLI_PROTOCOL_HEADER, &CLI_PROTOCOL.to_string())
    }

    async fn answer_cli(&self, request: Request, operation: &str) -> Response {
        if request.method != httpkit::Method::POST {
            return Response::text(405, "POST only");
        }
        let known = decoded(operation).and_then(|name| self.intents.borrow().get(&format!("{CLI_INTENT_PREFIX}{name}")).cloned());
        let Some(handler) = known else { return refusal(404, format!("알 수 없는 연산입니다: {operation}")) };
        let body = match request.text().await {
            Ok(body) => body,
            Err(error) => return refusal(400, error.message()),
        };
        let args = if body.is_empty() { None } else { json::parse(&body) };
        if args.is_none() && !body.is_empty() {
            return refusal(400, "본문이 JSON 이 아닙니다".to_owned());
        }
        if !request.header("accept").unwrap_or_default().contains(CLI_STREAM_TYPE) {
            return Response::json(200, &settled(answered(&handler, args, Some(cli_call_of(&request, Rc::new(|_| {}))))).await);
        }
        let (sender, body) = body_channel();
        let (log, tick) = (sender.clone(), sender.clone());
        let ticking = rt::set_interval(TICK_MS, move || send_line(&tick, &CliStreamLine::Tick));
        let call = cli_call_of(&request, Rc::new(move |text| send_line(&log, &CliStreamLine::Log(text.to_owned()))));
        let answering = answered(&handler, args, Some(call));
        rt::spawn(async move {
            let reply = settled(answering).await;
            ticking.clear();
            send_line(&sender, &reply);
            sender.close();
        });
        Response::stream(200, body).with("content-type", CLI_STREAM_TYPE)
    }
}

fn answered(handler: &IntentHandler, args: Option<Value>, call: Option<CliCall>) -> LocalFuture<Result<Value>> {
    match rt::attempt(|| handler(args, call)) {
        Ok(answering) => rt::boxed(async move { rt::caught(answering).await.flatten() }),
        Err(panic) => rt::ready(Err(panic)),
    }
}

fn send_line(sender: &BodySender, line: &CliStreamLine) {
    sender.send(format!("{}\n", json::stringify(line)));
}

async fn settled(answering: LocalFuture<Result<Value>>) -> CliStreamLine {
    match answering.await {
        Ok(value) => CliStreamLine::Value(value),
        Err(error) => CliStreamLine::Failure(shared_protocol::cli_failure(&error)),
    }
}

fn refusal(status: u16, error: String) -> Response {
    Response::json(status, &CliFailure { error, ..CliFailure::default() })
}

fn reply_text(id: String, outcome: std::result::Result<Value, String>) -> Rc<str> {
    json::stringify(&ServerMessage::Reply(ReplyMessage { id, outcome })).into()
}

impl HostServer for DaemonServer {
    fn publish(&self, topic: &str, json: &Rc<str>) {
        self.publish_json(topic, json);
    }

    fn emit(&self, topic: &str, json: &Rc<str>) {
        self.emit_json(topic, json);
    }

    fn register_intent(&self, name: &str, handler: IntentHandler) -> Result<()> {
        if self.intents.borrow().contains_key(name) {
            bail!("이미 등록된 의도입니다: {name}");
        }
        self.intents.borrow_mut().insert(name.to_owned(), handler);
        Ok(())
    }

    fn register_stream(&self, name: &str, handler: StreamHandler) -> Result<()> {
        if self.stream_handlers.borrow().contains_key(name) {
            bail!("이미 등록된 흐름입니다: {name}");
        }
        self.stream_handlers.borrow_mut().insert(name.to_owned(), handler);
        Ok(())
    }

    fn register_route(&self, prefix: &str, handler: Handler) -> Result<()> {
        if self.routes.borrow().contains_key(prefix) {
            bail!("이미 꽂힌 길입니다: {prefix}");
        }
        self.routes.borrow_mut().insert(prefix.to_owned(), handler);
        Ok(())
    }

    fn port(&self) -> Option<u16> {
        Some(DaemonServer::port(self))
    }

    fn open_remote(&self, options: RemoteListenerOptions) -> Result<Option<Rc<dyn RemoteListener>>> {
        self.this.upgrade().map(|daemon| daemon.open_door(options)).transpose()
    }
}

struct RemoteDoor {
    daemon: Rc<DaemonServer>,
    server: Server,
    filter: Rc<RemoteFilter>,
}

impl RemoteListener for RemoteDoor {
    fn port(&self) -> u16 {
        self.server.port()
    }

    fn stop(&self) {
        self.server.stop(true);
        self.daemon.clients.borrow_mut().retain(|_, client| !client.remote.as_ref().is_some_and(|remote| Rc::ptr_eq(remote, &self.filter)));
    }
}

struct StateSocket {
    daemon: Rc<DaemonServer>,
    remote: Option<Rc<RemoteFilter>>,
}

impl SocketHandler for StateSocket {
    fn open(&self, socket: &Rc<WebSocket>) {
        let client = Rc::new(Client { socket: socket.clone(), remote: self.remote.clone() });
        self.daemon.clients.borrow_mut().insert(socket.id(), client.clone());
        self.daemon.send_topics(&client);
    }

    fn message(&self, socket: &Rc<WebSocket>, message: Message) {
        let raw = match message {
            Message::Text(text) => text,
            Message::Binary(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        };
        self.daemon.receive(socket, self.remote.as_deref(), &raw);
    }

    fn drain(&self, socket: &Rc<WebSocket>) {
        self.daemon.catch_up(socket);
    }

    fn close(&self, socket: &Rc<WebSocket>, _code: u16, _reason: &str) {
        self.daemon.clients.borrow_mut().shift_remove(&socket.id());
        self.daemon.lagging.borrow_mut().shift_remove(&socket.id());
    }
}

enum StreamEvent {
    Message(String),
    Drain,
    Close,
}

struct StreamSocket {
    open: StreamHandler,
    params: IndexMap<String, String>,
    events: OnceCell<UnboundedSender<StreamEvent>>,
}

impl StreamSocket {
    fn pass(&self, event: StreamEvent) {
        if let Some(events) = self.events.get() {
            let _ = events.unbounded_send(event);
        }
    }
}

struct SocketPeer(Rc<WebSocket>);

impl StreamPeer for SocketPeer {
    fn send(&self, data: Bytes) {
        self.0.send(data);
    }

    fn send_text(&self, text: &str) {
        self.0.send_text(text);
    }

    fn buffered(&self) -> usize {
        self.0.buffered()
    }

    fn close(&self, reason: Option<&str>) {
        self.0.close(1000, &clip_reason(reason.unwrap_or_default()));
    }
}

impl SocketHandler for StreamSocket {
    fn open(&self, socket: &Rc<WebSocket>) {
        let (events, mut queue) = unbounded();
        let _ = self.events.set(events);
        let opening = rt::attempt(|| (self.open)(self.params.clone(), Rc::new(SocketPeer(socket.clone()))));
        let socket = socket.clone();
        rt::spawn(async move {
            let opened = match opening {
                Ok(opening) => rt::caught(opening).await.flatten(),
                Err(panic) => Err(panic),
            };
            let session: Rc<dyn StreamSession> = match opened {
                Ok(session) => session,
                Err(error) => return socket.close(1011, &clip_reason(&error_message(error))),
            };
            while let Some(event) = queue.next().await {
                let last = matches!(event, StreamEvent::Close);
                let _ = rt::attempt(|| match event {
                    StreamEvent::Message(text) => session.message(&text),
                    StreamEvent::Drain => session.drain(),
                    StreamEvent::Close => session.close(),
                });
                if last {
                    return;
                }
            }
        });
    }

    fn message(&self, _socket: &Rc<WebSocket>, message: Message) {
        if let Message::Text(text) = message {
            self.pass(StreamEvent::Message(text));
        }
    }

    fn drain(&self, _socket: &Rc<WebSocket>) {
        self.pass(StreamEvent::Drain);
    }

    fn close(&self, _socket: &Rc<WebSocket>, _code: u16, _reason: &str) {
        self.pass(StreamEvent::Close);
    }
}

fn clip_reason(reason: &str) -> String {
    let mut size = 0;
    characters(reason)
        .into_iter()
        .take_while(|part| {
            size += part.len();
            size <= REASON_BYTES
        })
        .collect()
}
