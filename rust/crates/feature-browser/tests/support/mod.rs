#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::sync::Once;

use agent_drivers::testing::until_within;
use agent_drivers::{ToolContent, ToolResult};
use feature_browser::{
    BrowserCenter, BrowserCenterInit, BrowserDomains, BrowserEnvelope, BrowserParts, BrowserRunning, BrowserStreamSocket, BrowserTimeouts, BrowserUnavailable,
    HOST_SESSION, SocketEnd, SocketText, browser_mcp_server,
};
use indexmap::IndexMap;
use jskit::rt::{self, LocalFuture, ready};
use jskit::{Result, json};
use serde_json::{Value, json as value};
use server_host::StreamPeer;
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_protocol::{BrowserSessionValue, browser_session_topic};

pub const SESSION: &str = "SESSION-AAAA-0001";
pub const OTHER: &str = "SESSION-BBBB-0002";

const PATIENCE_MS: u64 = 30_000;

pub async fn until(met: impl Fn() -> bool) {
    until_within(met, PATIENCE_MS).await.unwrap();
}

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

pub fn run<T>(work: impl Future<Output = T>) -> T {
    korean();
    rt::run(work)
}

pub fn ok(data: Value) -> BrowserEnvelope {
    BrowserEnvelope { success: true, data: Some(data), ..BrowserEnvelope::default() }
}

pub fn failed(error: &str, code: Option<&str>) -> BrowserEnvelope {
    BrowserEnvelope { success: false, error: Some(error.to_owned()), code: code.map(str::to_owned), ..BrowserEnvelope::default() }
}

pub fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|part| (*part).to_owned()).collect()
}

pub fn command(args: &[String]) -> (String, Vec<String>) {
    let mut rest = args.to_vec();
    let mut session = "default".to_owned();
    loop {
        match rest.first().map(String::as_str) {
            Some("--session") => {
                session = rest[1].clone();
                rest.drain(..2);
            }
            Some("--cdp" | "--profile" | "--idle-timeout" | "--hide-scrollbars") => {
                rest.drain(..2);
            }
            Some("--pin-tab") => {
                rest.remove(0);
            }
            _ => return (session, rest),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub target_id: String,
    pub url: String,
    pub title: String,
}

impl Target {
    pub fn new(target_id: &str, url: &str, title: &str) -> Target {
        Target { target_id: target_id.to_owned(), url: url.to_owned(), title: title.to_owned() }
    }
}

pub type Reply = Rc<dyn Fn(&[String], &str) -> BrowserEnvelope>;

pub struct FakeBrowser {
    pub calls: RefCell<Vec<Vec<String>>>,
    pub missing: Cell<bool>,
    pub host_alive: Cell<bool>,
    pub host_launches: Cell<usize>,
    pub cdp: RefCell<String>,
    pub targets: RefCell<Vec<Target>>,
    pub bound: RefCell<IndexMap<String, String>>,
    pub keeps: RefCell<Vec<(String, String)>>,
    pub replies: RefCell<IndexMap<String, Reply>>,
    numbering: RefCell<IndexMap<String, IndexMap<String, String>>>,
    counter: Cell<usize>,
}

impl FakeBrowser {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            calls: RefCell::default(),
            missing: Cell::new(false),
            host_alive: Cell::new(false),
            host_launches: Cell::new(0),
            cdp: RefCell::new("ws://127.0.0.1:9000/devtools/browser/one".to_owned()),
            targets: RefCell::default(),
            bound: RefCell::default(),
            keeps: RefCell::default(),
            replies: RefCell::default(),
            numbering: RefCell::default(),
            counter: Cell::new(0),
        })
    }

    pub fn reply(&self, name: &str, reply: impl Fn(&[String], &str) -> BrowserEnvelope + 'static) {
        self.replies.borrow_mut().insert(name.to_owned(), Rc::new(reply));
    }

    pub fn of(&self, session: &str) -> Vec<Vec<String>> {
        self.calls.borrow().iter().filter(|args| args.get(1).is_some_and(|name| name == session)).map(|args| command(args).1).collect()
    }

    pub fn bound_to(&self, session: &str) -> Option<String> {
        self.bound.borrow().get(session).cloned()
    }

    pub fn kept(&self) -> Vec<(String, String)> {
        self.keeps.borrow().clone()
    }

    fn tab_id(&self, session: &str, target_id: &str) -> String {
        let mut numbering = self.numbering.borrow_mut();
        let map = numbering.entry(session.to_owned()).or_default();
        let next = format!("t{}", map.len() + 1);
        map.entry(target_id.to_owned()).or_insert(next).clone()
    }

    fn target_of(&self, session: &str, tab_id: &str) -> Option<String> {
        self.numbering.borrow().get(session)?.iter().find(|(_, id)| *id == tab_id).map(|(target_id, _)| target_id.clone())
    }

    fn tab(&self, session: &str, rest: &[String], positional: &[String]) -> BrowserEnvelope {
        match rest[1].as_str() {
            "new" => {
                self.counter.set(self.counter.get() + 1);
                let target = Target::new(&format!("T{}", self.counter.get()), positional.first().map_or("about:blank", String::as_str), "");
                self.targets.borrow_mut().push(target.clone());
                self.bound.borrow_mut().insert(session.to_owned(), target.target_id.clone());
                ok(value!({ "targetId": target.target_id, "tabId": self.tab_id(session, &target.target_id), "url": target.url }))
            }
            "keep" => {
                let target = self.target_of(session, &rest[3]).unwrap_or_else(|| "?".to_owned());
                self.keeps.borrow_mut().push((rest[2].clone(), target));
                ok(value!({ "keep": rest[2] }))
            }
            "list" => {
                let bound = self.bound_to(session);
                let tabs: Vec<Value> = self
                    .targets
                    .borrow()
                    .iter()
                    .map(|target| {
                        value!({
                            "targetId": target.target_id, "url": target.url, "title": target.title,
                            "tabId": self.tab_id(session, &target.target_id), "active": bound.as_ref() == Some(&target.target_id), "type": "page",
                        })
                    })
                    .collect();
                ok(value!({ "tabs": tabs }))
            }
            "close" => {
                let id = self.target_of(session, &rest[2]);
                self.targets.borrow_mut().retain(|target| Some(&target.target_id) != id.as_ref());
                if self.bound_to(session) == id {
                    self.bound.borrow_mut().shift_remove(session);
                }
                ok(value!({ "closed": true }))
            }
            tab => match self.target_of(session, tab) {
                None => failed(&format!("Tab not found: {tab}"), None),
                Some(id) => {
                    self.bound.borrow_mut().insert(session.to_owned(), id.clone());
                    ok(value!({ "tabId": tab, "targetId": id }))
                }
            },
        }
    }

    fn answer(&self, args: &[String]) -> BrowserEnvelope {
        let (session, rest) = command(args);
        let positional = rest.iter().position(|part| part == "--").map(|at| rest[at + 1..].to_vec()).unwrap_or_default();
        let word = |at: usize| rest.get(at).map(String::as_str).unwrap_or_default();
        if word(0) == "close" && word(1) == "--all" {
            return ok(value!({ "closed": 0 }));
        }
        if session == HOST_SESSION {
            if word(0) == "open" {
                self.host_launches.set(self.host_launches.get() + 1);
                self.host_alive.set(true);
                self.targets.replace(vec![Target::new("HOST", "about:blank", "")]);
                return ok(value!({ "targetId": "HOST", "url": "about:blank" }));
            }
            if word(0) == "get" && word(1) == "cdp-url" {
                return ok(value!({ "cdpUrl": *self.cdp.borrow() }));
            }
        }
        if word(0) == "close" {
            self.bound.borrow_mut().shift_remove(&session);
            return ok(value!({ "closed": true }));
        }
        if !self.host_alive.get() {
            return failed("CDP connection failed: CDP WebSocket connect failed: IO error: Connection refused (os error 61)", None);
        }
        let custom = self.replies.borrow().get(word(0)).cloned();
        if let Some(custom) = custom {
            return custom(&rest, &session);
        }
        if word(0) == "tab" {
            return self.tab(&session, &rest, &positional);
        }
        let bound = self.bound_to(&session);
        let mut targets = self.targets.borrow_mut();
        let Some(current) = targets.iter_mut().find(|target| Some(&target.target_id) == bound.as_ref()) else {
            return failed("tab_gone: bound tab is gone (target X, last url about:blank).", Some("tab_gone"));
        };
        match word(0) {
            "open" => {
                current.url = positional[0].clone();
                current.title = "Page".to_owned();
                ok(value!({ "targetId": current.target_id, "title": "Page", "url": current.url }))
            }
            "snapshot" => ok(value!({ "origin": current.url, "snapshot": "- button \"Save\" [ref=e1]", "refs": {} })),
            "stream" => ok(value!({ "enabled": true, "port": 7001, "connected": true })),
            action => ok(value!({ "action": action })),
        }
    }
}

impl BrowserRunning for FakeBrowser {
    fn run(&self, args: Vec<String>, _timeout: Option<f64>) -> LocalFuture<Result<BrowserEnvelope>> {
        if self.missing.get() {
            return ready(Err(BrowserUnavailable::new().into()));
        }
        self.calls.borrow_mut().push(args.clone());
        ready(Ok(self.answer(&args)))
    }
}

pub struct FakeSocket {
    pub url: String,
    pub sent: RefCell<Vec<Value>>,
    pub closed: Cell<bool>,
    onmessage: RefCell<Option<SocketText>>,
    onclose: RefCell<Option<SocketEnd>>,
}

impl FakeSocket {
    pub fn new(url: &str) -> Rc<Self> {
        Rc::new(Self { url: url.to_owned(), sent: RefCell::default(), closed: Cell::new(false), onmessage: RefCell::default(), onclose: RefCell::default() })
    }

    pub fn push(&self, message: Value) {
        let handler = self.onmessage.borrow().clone();
        if let Some(handler) = handler {
            handler(&json::stringify(&message));
        }
    }
}

impl BrowserStreamSocket for FakeSocket {
    fn set_onmessage(&self, handler: Option<SocketText>) {
        self.onmessage.replace(handler);
    }

    fn set_onclose(&self, handler: Option<SocketEnd>) {
        self.onclose.replace(handler);
    }

    fn send(&self, text: &str) {
        self.sent.borrow_mut().push(json::parse(text).unwrap());
    }

    fn close(&self) {
        self.closed.set(true);
    }
}

#[derive(Default)]
pub struct FakePeer {
    pub frames: RefCell<Vec<Vec<u8>>>,
    pub texts: RefCell<Vec<String>>,
    pub backlog: Cell<usize>,
}

impl StreamPeer for FakePeer {
    fn send(&self, data: httpkit::Bytes) {
        self.frames.borrow_mut().push(data.to_vec());
    }

    fn send_text(&self, text: &str) {
        self.texts.borrow_mut().push(text.to_owned());
    }

    fn buffered(&self) -> usize {
        self.backlog.get()
    }

    fn close(&self, _reason: Option<&str>) {}
}

pub struct Answered {
    pub text: String,
    pub is_error: bool,
    pub content: Vec<ToolContent>,
}

impl From<ToolResult> for Answered {
    fn from(result: ToolResult) -> Self {
        let text = result.content.iter().map(|part| if let ToolContent::Text { text } = part { text.as_str() } else { "" }).collect();
        Self { text, is_error: result.failed(), content: result.content }
    }
}

pub async fn call_tool(center: &Rc<BrowserCenter>, session: &str, name: &str, args: Value) -> Answered {
    let server = browser_mcp_server(session, center);
    let tool = server.tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("도구가 없습니다: {name}"));
    tool.call(args).await.unwrap().into()
}

pub struct Harness {
    pub cli: Rc<FakeBrowser>,
    pub center: Rc<BrowserCenter>,
    pub published: Rc<RefCell<Vec<(String, Value)>>>,
    pub emitted: Rc<RefCell<Vec<String>>>,
    pub sockets: Rc<RefCell<Vec<Rc<FakeSocket>>>>,
    pub saved: Rc<RefCell<Vec<String>>>,
    pub folder: tempfile::TempDir,
}

impl Harness {
    pub async fn call(&self, name: &str, args: Value) -> Answered {
        call_tool(&self.center, SESSION, name, args).await
    }

    pub fn session(&self) -> Option<BrowserSessionValue> {
        let topic = browser_session_topic(SESSION);
        let published = self.published.borrow();
        published.iter().rev().find(|(name, _)| *name == topic).map(|(_, value)| serde_json::from_value(value.clone()).unwrap())
    }

    pub fn urls(&self, session: &str) -> Vec<String> {
        self.center.tabs(session).into_iter().map(|tab| tab.url).collect()
    }

    pub fn target_ids(&self, session: &str) -> Vec<String> {
        self.center.tabs(session).into_iter().map(|tab| tab.target_id).collect()
    }
}

pub fn make() -> Harness {
    make_with(BrowserParts { binary: true, chrome: true })
}

pub fn make_with(ready: BrowserParts) -> Harness {
    let cli = FakeBrowser::new();
    let published: Rc<RefCell<Vec<(String, Value)>>> = Rc::default();
    let emitted: Rc<RefCell<Vec<String>>> = Rc::default();
    let sockets: Rc<RefCell<Vec<Rc<FakeSocket>>>> = Rc::default();
    let saved: Rc<RefCell<Vec<String>>> = Rc::default();
    let folder = tempfile::Builder::new().prefix("browser-center-").tempdir().unwrap();
    let at = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
    let (publishing, emitting, connecting, loading, saving) = (published.clone(), emitted.clone(), sockets.clone(), saved.clone(), saved.clone());
    let center = BrowserCenter::new(BrowserCenterInit {
        cli: cli.clone(),
        publish: Rc::new(move |topic, value| publishing.borrow_mut().push((topic.to_owned(), value.clone()))),
        emit: Rc::new(move |topic, _| emitting.borrow_mut().push(topic.to_owned())),
        readiness: Rc::new(move || ready),
        profile: at("profile"),
        shots: at("shots"),
        socket_directory: at("sockets"),
        domains: BrowserDomains {
            load: Rc::new(move || Ok(loading.borrow().clone())),
            save: Rc::new(move |hosts| {
                saving.replace(hosts.to_vec());
                Ok(())
            }),
        },
        connect: Some(Rc::new(move |url| {
            let socket = FakeSocket::new(url);
            connecting.borrow_mut().push(socket.clone());
            socket
        })),
        timeouts: BrowserTimeouts { pick_ms: None, poll_ms: Some(1), viewport_ms: Some(1) },
    })
    .unwrap();
    Harness { cli, center, published, emitted, sockets, saved, folder }
}
