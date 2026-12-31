mod support;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

use agent_drivers::testing::list_tools;
use feature_browser::{
    BrowserCenter, BrowserCenterInit, BrowserCli, BrowserCliInit, BrowserDomains, BrowserEnvelope, BrowserExtension, BrowserParts, BrowserRunOptions,
    BrowserRunning, BrowserTimeouts, BrowserUnavailable, browser_archive, browser_home, browser_mcp_server, browser_profile, browser_setup_command,
    browser_setup_note, browser_socket_directory, browser_tool_directory, is_browser_setup, process_arch, upstream,
};
use indexmap::IndexMap;
use jskit::rt::{LocalFuture, ready};
use jskit::{Result, err, json, re};
use serde_json::{Value, json as value};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use server_session::{SessionExtension, SessionExtensionContext};
use shared_protocol::parse_browser_input;
use support::{SESSION, korean, run, strings};

static GOLDEN: LazyLock<Value> = LazyLock::new(|| {
    let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/browser.json")).unwrap();
    json::parse(&raw.replace("<59992>", &"가".repeat(59_992))).unwrap()
});

type Log = Rc<RefCell<Vec<Value>>>;

fn golden(name: &str) -> &'static Value {
    &GOLDEN[name]
}

fn rows(name: &str) -> &'static [Value] {
    golden(name).as_array().unwrap()
}

fn envelope(raw: &Value) -> BrowserEnvelope {
    let written = |name: &str| raw.get(name).and_then(Value::as_str).map(str::to_owned);
    BrowserEnvelope {
        success: raw["success"] == true,
        data: raw.get("data").filter(|data| !data.is_null()).cloned(),
        error: written("error"),
        code: written("code"),
    }
}

struct Scripted {
    replies: Value,
    nofile: bool,
    used: RefCell<IndexMap<String, usize>>,
    log: Log,
}

impl Scripted {
    fn reply(&self, key: &str) -> Option<BrowserEnvelope> {
        let list = self.replies.get(key)?.as_array()?;
        let mut used = self.used.borrow_mut();
        let at = used.entry(key.to_owned()).or_insert(0);
        let reply = &list[(*at).min(list.len() - 1)];
        *at += 1;
        Some(envelope(reply))
    }

    fn answer(&self, args: &[String]) -> Result<BrowserEnvelope> {
        let mut rest = args;
        let mut host = false;
        while rest[0].starts_with("--") {
            if rest[0] == "--session" {
                host = rest[1] == "host";
            }
            rest = &rest[if rest[0] == "--pin-tab" { 1 } else { 2 }..];
        }
        let word = |at: usize| rest.get(at).map_or("undefined", String::as_str);
        let key = format!("{}{}", if host { "host " } else { "" }, rest[0]);
        let shoot = || {
            if word(0) == "screenshot" && !self.nofile {
                std::fs::write(word(1), [137, 80, 78, 71]).unwrap();
            }
        };
        if let Some(reply) = self.reply(&format!("{key} {}", word(1))).or_else(|| self.reply(&key)) {
            if reply.error.as_deref() == Some("THROW") {
                return Err(err!("runner failed"));
            }
            if reply.success {
                shoot();
            }
            return Ok(reply);
        }
        if host && word(0) == "get" {
            return Ok(support::ok(value!({ "cdpUrl": "ws://127.0.0.1:9000/devtools/browser/one" })));
        }
        shoot();
        Ok(support::ok(match (word(0), word(1)) {
            ("tab", "new") => value!({ "targetId": "T1", "tabId": "t2", "url": rest.last() }),
            ("tab", "list") => value!({ "tabs": [
                { "targetId": "HOST", "tabId": "t1", "url": "about:blank", "title": "", "active": false },
                { "targetId": "T1", "tabId": "t2", "url": "http://localhost:3000/", "title": "Home", "active": true },
            ] }),
            (action, _) => value!({ "action": action, "lifecycle": { "state": "x" } }),
        }))
    }
}

impl BrowserRunning for Scripted {
    fn run(&self, args: Vec<String>, timeout: Option<f64>) -> LocalFuture<Result<BrowserEnvelope>> {
        self.log.borrow_mut().push(value!({ "run": args, "timeout": timeout.map(jskit::Num) }));
        ready(self.answer(&args))
    }
}

struct Made {
    center: Rc<BrowserCenter>,
    log: Log,
    root: tempfile::TempDir,
}

impl Made {
    fn plain(&self) -> Value {
        let root = self.root.path().to_string_lossy();
        let text = json::stringify(&*self.log.borrow()).replace(&*root, "<root>");
        json::parse(&re!(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").replace_all(&text, "<uuid>")).unwrap()
    }
}

fn make(replies: Value, nofile: bool, parts: BrowserParts) -> Made {
    make_patient(replies, nofile, parts, 30_000)
}

fn make_patient(replies: Value, nofile: bool, parts: BrowserParts, pick_ms: u64) -> Made {
    let root = tempfile::Builder::new().prefix("golden-browser-").tempdir().unwrap();
    let at = |name: &str| root.path().join(name).to_string_lossy().into_owned();
    let log = Log::default();
    let (publishing, emitting) = (log.clone(), log.clone());
    let center = BrowserCenter::new(BrowserCenterInit {
        cli: Rc::new(Scripted { replies, nofile, used: RefCell::default(), log: log.clone() }),
        publish: Rc::new(move |topic, value| publishing.borrow_mut().push(value!({ "publish": topic, "value": value }))),
        emit: Rc::new(move |topic, value| emitting.borrow_mut().push(value!({ "emit": topic, "value": value }))),
        readiness: Rc::new(move || parts),
        profile: at("profile"),
        shots: at("shots"),
        socket_directory: at("sockets"),
        domains: BrowserDomains { load: Rc::new(|| Ok(Vec::new())), save: Rc::new(|_| Ok(())) },
        connect: None,
        timeouts: BrowserTimeouts { pick_ms: Some(pick_ms), poll_ms: Some(1), viewport_ms: Some(1) },
    })
    .unwrap();
    Made { center, log, root }
}

const READY: BrowserParts = BrowserParts { binary: true, chrome: true };

fn extension(center: &Rc<BrowserCenter>, verify: bool) -> Rc<BrowserExtension> {
    BrowserExtension::new(center.clone(), Rc::new(move |_| verify)).unwrap()
}

#[test]
fn 도구_목록이_원본과_같다() {
    run(async {
        let made = make(value!({}), false, READY);
        let server = browser_mcp_server(SESSION, &made.center);
        assert_eq!(value!({ "name": server.name, "version": server.version, "instructions": server.instructions }), *golden("server"));
        let listed = list_tools(Some(&server)).unwrap();
        for (ours, theirs) in listed.iter().zip(rows("tools")) {
            assert_eq!(json::stringify(ours), json::stringify(theirs));
        }
        assert_eq!(listed.len(), rows("tools").len());
    });
}

#[test]
fn 도구마다_명령_줄과_알림과_답이_원본과_같다() {
    run(async {
        for case in rows("calls") {
            let made = make(case.get("replies").cloned().unwrap_or(value!({})), case.get("nofile").is_some(), READY);
            let server = browser_mcp_server(SESSION, &made.center);
            for step in case["steps"].as_array().unwrap() {
                let tool = server.tools.iter().find(|tool| step[0] == tool.name.as_str()).unwrap();
                let result = tool.call(step[1].clone()).await.unwrap();
                made.log.borrow_mut().push(value!({ "result": result }));
            }
            let (ours, theirs) = (made.plain(), &case["log"]);
            for (at, (ours, theirs)) in ours.as_array().unwrap().iter().zip(theirs.as_array().unwrap()).enumerate() {
                assert_eq!(json::stringify(ours), json::stringify(theirs), "{} 의 {at}", case["steps"]);
            }
            assert_eq!(ours.as_array().unwrap().len(), theirs.as_array().unwrap().len(), "{}", case["steps"]);
        }
    });
}

#[test]
fn 요소_고르기의_스크립트와_답이_원본과_같다() {
    run(async {
        for case in rows("picks") {
            let made = make(case["replies"].clone(), false, READY);
            let picked = match made.center.pick(SESSION).await {
                Ok(picked) => value!({ "picked": picked }),
                Err(error) => value!({ "error": error.to_string() }),
            };
            assert_eq!(picked, case["picked"], "{}", case["replies"]);
            assert_eq!(made.plain(), case["log"], "{}", case["replies"]);
        }
        let slow = make_patient(value!({ "eval": [{ "success": true, "data": { "result": { "state": "picking" } } }] }), false, READY, 1_000);
        assert_eq!(slow.center.pick(SESSION).await.unwrap(), None);
        let mut scripts: Vec<Value> = Vec::new();
        for entry in slow.log.borrow().iter() {
            let Some(args) = entry["run"].as_array().filter(|args| args.len() > 6 && args[5] == "eval") else { continue };
            if !scripts.contains(&args[6]) {
                scripts.push(args[6].clone());
            }
        }
        assert_eq!(value!({ "timedOut": null, "evals": scripts }), *golden("evals"));
    });
}

#[derive(Default)]
struct Runner {
    seen: RefCell<Vec<Value>>,
    result: ProcessResult,
}

impl ProcessRunning for Runner {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.seen.borrow_mut().push(value!({ "executable": executable, "args": args, "options": {
            "currentDirectory": options.current_directory, "environment": options.environment, "timeout": options.timeout.map(jskit::Num),
        } }));
        ready(Ok(self.result.clone()))
    }
}

#[test]
fn agent_browser_를_부르는_꼴과_읽는_꼴이_원본과_같다() {
    run(async {
        for case in rows("runs") {
            let written = |name: &str| case.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
            let present = |name: &str, path: &str| if case.get(name).is_some() { None } else { Some(path.to_owned()) };
            let result = ProcessResult {
                exit_code: case.get("exitCode").and_then(Value::as_i64).unwrap_or(0),
                stdout: written("stdout"),
                stderr: written("stderr"),
                stdout_bytes: None,
            };
            let runner = Rc::new(Runner { result, ..Runner::default() });
            let (binary, chrome) = (present("binary", "/bin/agent-browser"), present("chrome", "/bin/chrome"));
            let cli = BrowserCli::new(BrowserCliInit {
                binary: Rc::new(move || binary.clone()),
                chrome: Rc::new(move || chrome.clone()),
                home: "/home".to_owned(),
                cwd: "/cwd".to_owned(),
                socket_directory: "/sockets".to_owned(),
                runner: runner.clone(),
            });
            let args: Vec<String> = serde_json::from_value(case["args"].clone()).unwrap();
            let outcome = match cli.run(args, case.get("timeout").and_then(Value::as_f64)).await {
                Ok(reply) => value!({ "reply": reply_of(&reply) }),
                Err(error) => value!({ "error": error.to_string(), "unavailable": error.is::<BrowserUnavailable>() }),
            };
            assert_eq!(outcome, case["outcome"], "{}", case["args"]);
            assert_eq!(json::stringify(&*runner.seen.borrow()), json::stringify(&case["seen"]), "{}", case["args"]);
        }
    });
}

fn reply_of(reply: &BrowserEnvelope) -> Value {
    let mut raw = value!({ "success": reply.success });
    for (name, part) in [("data", reply.data.clone()), ("error", reply.error.clone().map(Value::from)), ("code", reply.code.clone().map(Value::from))] {
        if let Some(part) = part {
            raw[name] = part;
        }
    }
    raw
}

#[test]
fn 패널의_입력을_옮기는_꼴이_원본과_같다() {
    for case in rows("inputs") {
        let message = match parse_browser_input(case["text"].as_str().unwrap()) {
            None => Value::from("INVALID"),
            Some(input) => upstream(&input).unwrap_or(Value::Null),
        };
        assert_eq!(json::stringify(&message), json::stringify(&case["message"]), "{}", case["text"]);
    }
}

#[test]
fn 준비_상태와_설치와_자리가_원본과_같다() {
    run(async {
        for case in rows("statuses") {
            let ready = &case["ready"];
            let made = make(value!({}), false, BrowserParts { binary: ready["binary"] == true, chrome: ready["chrome"] == true });
            assert_eq!(json::to_value(made.center.status()), case["status"], "{ready}");
        }
        let broken = make(value!({ "host open": [{ "success": false, "error": "Chrome crashed" }] }), false, READY);
        assert!(broken.center.run(SESSION, strings(&["snapshot"]), BrowserRunOptions::default()).await.is_err());
        assert_eq!(json::to_value(broken.center.status()), *golden("failure"));
    });
    let setup = golden("setup");
    for id in setup["ids"].as_array().unwrap() {
        assert_eq!(Value::from(is_browser_setup(id[0].as_str().unwrap())), id[1], "{id}");
    }
    assert_eq!(browser_setup_note(), setup["note"].as_str().unwrap());
    for archive in setup["archives"].as_array().unwrap() {
        let ours = browser_archive(archive[0].as_str().unwrap()).map(|archive| value!({ "url": archive.url, "sha256": archive.sha256 }));
        assert_eq!(value!(ours), archive[1], "{archive}");
    }
    let paths = golden("paths");
    let data = paths["data"].as_str().unwrap();
    assert_eq!(browser_tool_directory(data), paths["tool"].as_str().unwrap());
    assert_eq!(browser_home(data), paths["home"].as_str().unwrap());
    assert_eq!(browser_profile(data), paths["profile"].as_str().unwrap());
    assert!(browser_socket_directory(data).ends_with(paths["socketTag"].as_str().unwrap()));
    if process_arch() == "arm64" {
        let command = browser_setup_command(data).unwrap();
        let ours = value!({ "executable": command.executable, "args": command.args, "environment": command.environment });
        assert_eq!(json::stringify(&ours), json::stringify(&setup["command"]));
    }
}

#[test]
fn 세션에_얹는_말이_원본과_같다() {
    korean();
    let made = make(value!({}), false, READY);
    let context = SessionExtensionContext { session_id: Some(SESSION.to_owned()), cwd: Some("/repo".to_owned()), ..SessionExtensionContext::default() };
    let prompt = |verify: bool| extension(&made.center, verify).contribute(&context).system_prompt.unwrap();
    let prompts = golden("prompts");
    assert_eq!(prompt(true), prompts["on"].as_str().unwrap());
    assert_eq!(prompt(false), prompts["off"].as_str().unwrap());
    let nobody = extension(&made.center, true).contribute(&SessionExtensionContext { session_id: None, ..context });
    assert_eq!(prompts["noSession"], value!([]));
    assert!(nobody.system_prompt.is_none() && nobody.mcp_servers.is_empty() && nobody.gates.is_empty());
}
