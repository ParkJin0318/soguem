use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::future::Future;
use std::rc::Rc;

use futures::FutureExt;
use futures::channel::oneshot;
use futures::executor::LocalPool;
use futures::future::{LocalBoxFuture, Shared};
use futures::task::LocalSpawnExt;
use indexmap::IndexMap;
use serde_json::{Value, json};
use ui_base::{ClientSocket, DaemonClient, DaemonEndpoint, SocketEvents, SocketPlatform, Subscription};

type Job = Box<dyn FnOnce()>;
type Answer = Result<Value, String>;
type Handler = Rc<dyn Fn(Value) -> LocalBoxFuture<'static, Answer>>;

pub struct Handlers(IndexMap<&'static str, Handler>);

pub fn no_intents() -> Handlers {
    Handlers(IndexMap::new())
}

pub fn intent<F: Future<Output = Answer> + 'static>(name: &'static str, run: impl Fn(Value) -> F + 'static) -> Handlers {
    Handlers(IndexMap::from([(name, Rc::new(move |args| run(args).boxed_local()) as Handler)]))
}

#[derive(Default)]
struct Clock {
    now: Cell<u64>,
    next: Cell<u64>,
    jobs: RefCell<BTreeMap<(u64, u64), Job>>,
}

impl Clock {
    fn at(&self, ms: u64, job: Job) -> (u64, u64) {
        self.next.set(self.next.get() + 1);
        let key = (self.now.get() + ms, self.next.get());
        self.jobs.borrow_mut().insert(key, job);
        key
    }
}

struct Connection {
    id: u64,
    events: SocketEvents,
    open: Cell<bool>,
    server: Rc<Server>,
    world: World,
}

struct Server {
    handlers: Handlers,
    connections: RefCell<Vec<Rc<Connection>>>,
    running: RefCell<IndexMap<String, Shared<LocalBoxFuture<'static, Answer>>>>,
    states: RefCell<IndexMap<String, (i64, Value)>>,
}

#[derive(Clone)]
pub struct World {
    clock: Rc<Clock>,
    pool: Rc<RefCell<LocalPool>>,
    servers: Rc<RefCell<IndexMap<u16, Rc<Server>>>>,
    ids: Rc<Cell<u64>>,
}

struct Socket(Rc<Connection>);

impl ClientSocket for Socket {
    fn is_open(&self) -> bool {
        self.0.open.get()
    }

    fn send(&self, text: &str) {
        let (connection, text) = (self.0.clone(), text.to_owned());
        self.0.world.clock.at(1, Box::new(move || connection.arrived(&text)));
    }

    fn close(&self) {
        self.0.open.set(false);
        let connection = self.0.clone();
        self.0.world.clock.at(
            1,
            Box::new(move || {
                connection.server.connections.borrow_mut().retain(|known| known.id != connection.id);
                (connection.events.close)();
            }),
        );
    }
}

impl Connection {
    fn deliver(self: &Rc<Self>, message: Value) {
        let connection = self.clone();
        self.world.clock.at(
            1,
            Box::new(move || {
                if connection.open.get() {
                    (connection.events.message)(&message.to_string());
                }
            }),
        );
    }

    fn arrived(self: &Rc<Self>, text: &str) {
        let message: Value = serde_json::from_str(text).unwrap();
        assert_eq!(message["type"], "intent");
        let id = message["id"].as_str().unwrap().to_owned();
        let known = self.server.running.borrow().get(&id).cloned();
        let answer = known.unwrap_or_else(|| {
            let run = self.server.handlers.0[message["name"].as_str().unwrap()].clone();
            let answer = run(message["args"].clone()).shared();
            self.server.running.borrow_mut().insert(id.clone(), answer.clone());
            answer
        });
        let connection = self.clone();
        self.world.spawn(async move {
            let reply = match answer.await {
                Ok(value) => json!({ "type": "reply", "id": id, "ok": true, "value": value }),
                Err(error) => json!({ "type": "reply", "id": id, "ok": false, "error": error }),
            };
            connection.deliver(reply);
        });
    }
}

struct Network(World);

impl SocketPlatform for Network {
    fn open(&self, url: &str, events: SocketEvents) -> Rc<dyn ClientSocket> {
        let port: u16 = url.strip_prefix("ws://127.0.0.1:").and_then(|rest| rest.split('/').next()).unwrap().parse().unwrap();
        assert!(url.ends_with("/?token=t"));
        let world = self.0.clone();
        let server = world.servers.borrow()[&port].clone();
        let connection = Rc::new(Connection { id: world.id(), events, open: Cell::new(false), server, world });
        let opening = connection.clone();
        self.0.clock.at(
            1,
            Box::new(move || {
                opening.open.set(true);
                opening.server.connections.borrow_mut().push(opening.clone());
                (opening.events.open)();
                for (topic, (rev, value)) in opening.server.states.borrow().iter() {
                    opening.deliver(json!({ "type": "state", "topic": topic, "rev": rev, "value": value }));
                }
            }),
        );
        Rc::new(Socket(connection))
    }

    fn after(&self, ms: u32, run: Box<dyn FnOnce()>) -> Subscription {
        let clock = self.0.clock.clone();
        let key = clock.at(ms.into(), run);
        Subscription::new(move || {
            let cancelled = clock.jobs.borrow_mut().remove(&key);
            drop(cancelled);
        })
    }

    fn uuid(&self) -> String {
        format!("id-{}", self.0.id())
    }
}

#[derive(Clone)]
pub struct FakeServer {
    port: u16,
    server: Rc<Server>,
}

impl FakeServer {
    pub fn endpoint(&self) -> DaemonEndpoint {
        DaemonEndpoint { port: self.port, token: "t".into() }
    }

    fn broadcast(&self, message: &Value) {
        for connection in self.server.connections.borrow().iter() {
            connection.deliver(message.clone());
        }
    }

    pub fn publish(&self, topic: &str, value: Value) {
        let rev = self.server.states.borrow().get(topic).map_or(0, |(rev, _)| *rev) + 1;
        self.server.states.borrow_mut().insert(topic.to_owned(), (rev, value.clone()));
        self.broadcast(&json!({ "type": "state", "topic": topic, "rev": rev, "value": value }));
    }

    pub fn emit(&self, topic: &str, value: Value) {
        self.broadcast(&json!({ "type": "event", "topic": topic, "value": value }));
    }
}

impl World {
    pub fn new() -> Self {
        World { clock: Rc::default(), pool: Rc::default(), servers: Rc::default(), ids: Rc::default() }
    }

    fn id(&self) -> u64 {
        self.ids.set(self.ids.get() + 1);
        self.ids.get()
    }

    fn spawn(&self, task: impl Future<Output = ()> + 'static) {
        let world = self.clone();
        self.clock.at(0, Box::new(move || world.pool.borrow().spawner().spawn_local(task).unwrap()));
    }

    pub fn sleep(&self, ms: u64) -> impl Future<Output = ()> + use<> {
        let (done, slept) = oneshot::channel();
        self.clock.at(
            ms,
            Box::new(move || {
                let _ = done.send(());
            }),
        );
        slept.map(|_| ())
    }

    pub fn server(&self, handlers: Handlers) -> FakeServer {
        let port = 4000 + self.servers.borrow().len() as u16;
        let server = Rc::new(Server { handlers, connections: RefCell::default(), running: RefCell::default(), states: RefCell::default() });
        self.servers.borrow_mut().insert(port, server.clone());
        FakeServer { port, server }
    }

    pub fn client(&self) -> DaemonClient {
        DaemonClient::with_platform(Network(self.clone()))
    }

    pub fn pair(&self, handlers: Handlers) -> (FakeServer, DaemonClient) {
        let (server, client) = (self.server(handlers), self.client());
        client.connect(server.endpoint());
        (server, client)
    }

    fn step(&self, limit: u64) -> bool {
        self.pool.borrow_mut().run_until_stalled();
        let due = self.clock.jobs.borrow_mut().first_entry().filter(|entry| entry.key().0 <= limit).map(|entry| entry.remove_entry());
        let Some(((at, _), job)) = due else { return false };
        self.clock.now.set(at);
        job();
        self.pool.borrow_mut().run_until_stalled();
        true
    }

    pub fn until(&self, label: &str, done: impl Fn() -> bool) {
        let limit = self.clock.now.get() + 2000;
        while !done() {
            assert!(self.step(limit), "timeout: {label}");
        }
    }

    pub fn run_for(&self, ms: u64) {
        let limit = self.clock.now.get() + ms;
        while self.step(limit) {}
        self.clock.now.set(limit);
    }

    pub fn wait<T: 'static>(&self, task: impl Future<Output = T> + 'static) -> T {
        let result = Rc::new(RefCell::new(None));
        let slot = result.clone();
        self.spawn(async move {
            let value = task.await;
            slot.replace(Some(value));
        });
        self.until("future", || result.borrow().is_some());
        result.take().unwrap()
    }
}
