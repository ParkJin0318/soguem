#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::sync::Once;

use agent_drivers::testing::until_within;
use agent_drivers::{JsonObject, ToolContent, ToolResult};
use feature_desktop::{DesktopCenter, DesktopCenterInit, DesktopEnvelope, DesktopError, DesktopRunning, DesktopUnavailable, ExecutableOf, desktop_mcp_server};
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, LocalFuture, ready};
use jskit::{Result, time};
use serde_json::{Value, json as value};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_protocol::{DesktopSessionValue, desktop_session_topic};

pub const SESSION: &str = "SESSION-AAAA-0001";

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

pub fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|part| (*part).to_owned()).collect()
}

pub fn lines(rows: &[&[&str]]) -> Vec<Vec<String>> {
    rows.iter().map(|row| strings(row)).collect()
}

pub fn object(value: Value) -> JsonObject {
    let Value::Object(object) = value else { panic!("객체가 아닙니다: {value}") };
    object
}

pub fn ok(command: &str, data: Value) -> DesktopEnvelope {
    DesktopEnvelope::Ok { command: command.to_owned(), data: Some(data) }
}

pub fn failure(command: &str, error: Value) -> DesktopEnvelope {
    DesktopEnvelope::Failed { command: command.to_owned(), error: DesktopError(object(error)) }
}

pub fn failed(command: &str, code: &str, message: &str, details: Option<Value>) -> DesktopEnvelope {
    let mut error = object(value!({ "code": code, "message": message }));
    error.extend(details.map(|details| ("details".to_owned(), details)));
    error.insert("disposition".to_owned(), value!({ "delivery": "not_delivered", "retry": "safe" }));
    failure(command, Value::Object(error))
}

pub fn slack() -> Value {
    value!({ "name": "Slack", "pid": 100, "bundle_id": "com.tinyspeck.slackmacgap", "presentation": "foreground" })
}

pub fn app(name: &str, pid: i64) -> Value {
    value!({ "name": name, "pid": pid, "presentation": "foreground" })
}

pub type Reply = Rc<dyn Fn(&[String]) -> DesktopEnvelope>;

#[derive(Default)]
pub struct FakeDesktop {
    pub calls: RefCell<Vec<Vec<String>>>,
    pub apps: RefCell<Vec<Value>>,
    pub missing: Cell<bool>,
    pub denied: Cell<bool>,
    pub sessions: Cell<usize>,
    pub leftover: RefCell<Vec<String>>,
    pub replies: RefCell<IndexMap<String, Reply>>,
    pub launchable: RefCell<IndexMap<String, Value>>,
}

fn inner(args: &[String]) -> &[String] {
    if args[0] == "--session" { &args[2..] } else { args }
}

impl FakeDesktop {
    pub fn reply(&self, name: &str, reply: impl Fn(&[String]) -> DesktopEnvelope + 'static) {
        self.replies.borrow_mut().insert(name.to_owned(), Rc::new(reply));
    }

    pub fn of(&self, command: &str) -> Vec<Vec<String>> {
        self.calls.borrow().iter().map(|args| inner(args).to_vec()).filter(|args| args[0] == command).collect()
    }

    pub fn last(&self) -> Vec<String> {
        self.calls.borrow().last().unwrap().clone()
    }

    fn answer(&self, rest: &[String]) -> DesktopEnvelope {
        let command = rest[0].as_str();
        let custom = self.replies.borrow().get(command).cloned();
        if let Some(custom) = custom {
            return custom(rest);
        }
        let option = |name: &str| rest.iter().find_map(|arg| arg.strip_prefix(&format!("--{name}="))).map(str::to_owned);
        let positional = rest.iter().position(|arg| arg == "--").map_or(&[][..], |at| &rest[at + 1..]);
        match command {
            "status" => {
                let state = if self.denied.get() { "denied" } else { "granted" };
                ok("status", value!({ "version": "1.3.1", "permissions": { "accessibility": { "state": state } } }))
            }
            "list-apps" => ok("list-apps", value!({ "apps": *self.apps.borrow() })),
            "launch" => {
                let Some(app) = self.launchable.borrow().get(&positional[0]).cloned() else {
                    return failed("launch", "APP_NOT_FOUND", &format!("Application '{}' was not found", positional[0]), None);
                };
                self.apps.borrow_mut().push(app.clone());
                ok("launch", value!({ "app": app["name"], "pid": app["pid"] }))
            }
            "session" => match rest[1].as_str() {
                "start" => {
                    self.sessions.set(self.sessions.get() + 1);
                    ok("session", value!({ "session_id": format!("run-{}", self.sessions.get()) }))
                }
                "list" => {
                    let sessions: Vec<Value> = self.leftover.borrow().iter().map(|id| value!({ "session_id": id, "ended_at": null })).collect();
                    ok("session", value!({ "sessions": sessions }))
                }
                _ => ok("session", value!({})),
            },
            "list-windows" => ok("list-windows", value!([{ "id": "w-1", "title": format!("{} 창", option("app").unwrap()) }])),
            "snapshot" => ok(
                "snapshot",
                value!({
                    "app": option("app"), "snapshot_id": "s1", "ref_count": 2,
                    "tree": { "role": "window", "name": "문서", "children": [
                        { "role": "textfield", "name": "제목", "ref_id": "@s1:e1" },
                        { "role": "button", "name": "저장", "ref_id": "@s1:e2", "children": [] },
                    ] },
                }),
            ),
            action => ok(action, value!({ "action": action, "disposition": { "delivery": "delivered_unverified", "retry": "unsafe" } })),
        }
    }
}

impl DesktopRunning for FakeDesktop {
    fn run(&self, args: Vec<String>, _timeout: Option<f64>) -> LocalFuture<Result<DesktopEnvelope>> {
        if self.missing.get() {
            return ready(Err(DesktopUnavailable::new().into()));
        }
        self.calls.borrow_mut().push(args.clone());
        ready(Ok(self.answer(inner(&args))))
    }
}

#[derive(Debug, PartialEq)]
pub struct Answered {
    pub text: String,
    pub is_error: bool,
}

impl From<ToolResult> for Answered {
    fn from(result: ToolResult) -> Self {
        let text = result.content.iter().map(|part| if let ToolContent::Text { text } = part { text.as_str() } else { "" }).collect();
        Self { text, is_error: result.failed() }
    }
}

pub async fn call_tool(center: &Rc<DesktopCenter>, session: &str, name: &str, args: Value) -> Answered {
    let server = desktop_mcp_server(session, center);
    let tool = server.tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("도구가 없습니다: {name}"));
    tool.call(args).await.unwrap().into()
}

pub fn known(executables: &Rc<RefCell<IndexMap<i64, String>>>) -> ExecutableOf {
    let executables = executables.clone();
    Rc::new(move |pid| ready(Ok(executables.borrow().get(&pid).cloned())))
}

pub struct Harness {
    pub cli: Rc<FakeDesktop>,
    pub center: Rc<DesktopCenter>,
    pub published: Rc<RefCell<Vec<(String, Value)>>>,
    pub emitted: Rc<RefCell<Vec<String>>>,
    pub dead: Rc<RefCell<IndexSet<i64>>>,
    pub executables: Rc<RefCell<IndexMap<i64, String>>>,
}

impl Harness {
    pub async fn call(&self, name: &str, args: Value) -> Answered {
        call_tool(&self.center, SESSION, name, args).await
    }

    pub fn session(&self) -> DesktopSessionValue {
        let topic = desktop_session_topic(SESSION);
        let published = self.published.borrow();
        let (_, value) = published.iter().rev().find(|(name, _)| *name == topic).unwrap();
        serde_json::from_value(value.clone()).unwrap()
    }
}

pub fn make() -> Harness {
    make_with(&[], &[])
}

pub fn make_with(executables: &[(i64, &str)], roots: &[&str]) -> Harness {
    let cli = Rc::new(FakeDesktop::default());
    let published: Rc<RefCell<Vec<(String, Value)>>> = Rc::default();
    let emitted: Rc<RefCell<Vec<String>>> = Rc::default();
    let dead: Rc<RefCell<IndexSet<i64>>> = Rc::default();
    let executables = Rc::new(RefCell::new(executables.iter().map(|(pid, path)| (*pid, (*path).to_owned())).collect()));
    let (publishing, emitting, gone) = (published.clone(), emitted.clone(), dead.clone());
    let center = DesktopCenter::new(DesktopCenterInit {
        cli: cli.clone(),
        publish: Rc::new(move |topic, value| publishing.borrow_mut().push((topic.to_owned(), value.clone()))),
        emit: Rc::new(move |topic, _| emitting.borrow_mut().push(topic.to_owned())),
        executable_of: known(&executables),
        alive: Rc::new(move |pid| !gone.borrow().contains(&pid)),
        now: Some(Rc::new(|| time::parse("2026-11-26T03:00:00Z").unwrap())),
    });
    center.track(SESSION, &strings(roots));
    Harness { cli, center, published, emitted, dead, executables }
}
