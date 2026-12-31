mod support;

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::sync::LazyLock;

use agent_drivers::testing::list_tools;
use feature_desktop::{
    AttachOptions, DesktopCenter, DesktopCenterInit, DesktopCli, DesktopCliInit, DesktopEnvelope, DesktopError, DesktopExtension, DesktopPermission,
    DesktopRunning, DesktopSetup, DesktopUnavailable, desktop_archive, desktop_args, desktop_binary, desktop_mcp_server, desktop_setup_command,
    desktop_setup_notes, desktop_state_root, desktop_tool_directory, is_desktop_setup, parse_envelope, permission_hint, permission_holder, process_arch,
    with_permission_hints,
};
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, LocalFuture, ready};
use jskit::{Result, err, json, time};
use serde_json::{Value, json as value};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use server_session::{SessionExtension, SessionExtensionContext};
use support::{SESSION, korean, ok, run};

static GOLDEN: LazyLock<Value> = LazyLock::new(|| {
    let raw = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/desktop.json")).unwrap();
    json::parse(&raw.replace("<70000>", &"x".repeat(70_000))).unwrap()
});

type Log = Rc<RefCell<Vec<Value>>>;

fn golden(name: &str) -> &'static Value {
    &GOLDEN[name]
}

fn rows(name: &str) -> &'static [Value] {
    golden(name).as_array().unwrap()
}

fn same(ours: &impl serde::Serialize, theirs: &Value, about: &str) {
    assert_eq!(json::stringify(ours), json::stringify(theirs), "{about}");
}

fn holderless(value: &impl serde::Serialize) -> Value {
    json::parse(&json::stringify(value).replace(&permission_holder(None), "<holder>")).unwrap()
}

fn words(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().map(|word| word.as_str().unwrap().to_owned()).collect()
}

fn numbers(value: &Value) -> Vec<i64> {
    value.as_array().into_iter().flatten().map(|number| number.as_i64().unwrap()).collect()
}

fn envelope(raw: &Value) -> DesktopEnvelope {
    let command = raw["command"].as_str().unwrap().to_owned();
    if raw["ok"] == true {
        return DesktopEnvelope::Ok { command, data: raw.get("data").cloned() };
    }
    DesktopEnvelope::Failed { command, error: DesktopError(support::object(raw["error"].clone())) }
}

struct Scripted {
    case: Value,
    apps: RefCell<Vec<Value>>,
    sessions: Cell<usize>,
    used: RefCell<IndexMap<String, usize>>,
    log: Log,
}

impl Scripted {
    fn reply(&self, key: &str) -> Option<DesktopEnvelope> {
        let list = self.case.get("replies")?.get(key)?.as_array()?;
        let mut used = self.used.borrow_mut();
        let at = used.entry(key.to_owned()).or_insert(0);
        let reply = &list[(*at).min(list.len() - 1)];
        *at += 1;
        Some(envelope(reply))
    }

    fn answer(&self, rest: &[String]) -> Result<DesktopEnvelope> {
        let command = rest[0].as_str();
        let next = rest.get(1).map_or("undefined", String::as_str);
        if let Some(reply) = self.reply(&format!("{command} {next}")).or_else(|| self.reply(command)) {
            return match reply.error().map(DesktopError::code).as_deref() {
                Some("THROW") => Err(err!("runner failed")),
                Some("MISSING") => Err(DesktopUnavailable::new().into()),
                _ => Ok(reply),
            };
        }
        let option = |name: &str| rest.iter().find_map(|arg| arg.strip_prefix(&format!("--{name}=")));
        let data = match command {
            "list-apps" => value!({ "apps": *self.apps.borrow() }),
            "launch" => {
                let name = &rest[rest.iter().position(|arg| arg == "--").unwrap() + 1];
                let Some(app) = self.case.get("launchable").and_then(|apps| apps.get(name)) else {
                    return Ok(support::failed("launch", "APP_NOT_FOUND", &format!("Application '{name}' was not found"), None));
                };
                self.apps.borrow_mut().push(app.clone());
                value!({ "app": app["name"], "pid": app["pid"] })
            }
            "session" if next == "start" => {
                self.sessions.set(self.sessions.get() + 1);
                value!({ "session_id": format!("run-{}", self.sessions.get()) })
            }
            "session" => value!({}),
            "list-windows" => value!([{ "id": "w-1", "title": format!("{} 창", option("app").unwrap()) }]),
            "snapshot" => value!({
                "app": option("app"), "snapshot_id": "s1",
                "tree": { "role": "window", "name": "문서", "children": [
                    { "role": "textfield", "name": "제목", "ref_id": "@s1:e1" },
                    { "role": "button", "name": "저장", "ref_id": "@s1:e2", "children": [] },
                ] },
            }),
            action => value!({ "action": action }),
        };
        Ok(ok(command, data))
    }
}

impl DesktopRunning for Scripted {
    fn run(&self, args: Vec<String>, timeout: Option<f64>) -> LocalFuture<Result<DesktopEnvelope>> {
        self.log.borrow_mut().push(value!({ "run": args, "timeout": timeout.map(jskit::Num) }));
        ready(self.answer(if args[0] == "--session" { &args[2..] } else { &args }))
    }
}

struct Made {
    center: Rc<DesktopCenter>,
    cli: Rc<Scripted>,
    dead: Rc<RefCell<IndexSet<i64>>>,
    log: Log,
}

fn make(case: Value) -> Made {
    let log = Log::default();
    let dead: Rc<RefCell<IndexSet<i64>>> = Rc::default();
    let apps = case.get("apps").and_then(Value::as_array).cloned().unwrap_or_default();
    let roots = words(&case["roots"]);
    let executables = case["executables"].clone();
    let cli = Rc::new(Scripted { case, apps: RefCell::new(apps), sessions: Cell::new(0), used: RefCell::default(), log: log.clone() });
    let (publishing, emitting, gone) = (log.clone(), log.clone(), dead.clone());
    let center = DesktopCenter::new(DesktopCenterInit {
        cli: cli.clone(),
        publish: Rc::new(move |topic, value| publishing.borrow_mut().push(value!({ "publish": topic, "value": value }))),
        emit: Rc::new(move |topic, value| emitting.borrow_mut().push(value!({ "emit": topic, "value": value }))),
        executable_of: Rc::new(move |pid| {
            ready(match executables.get(pid.to_string()).and_then(Value::as_str) {
                Some("THROW") => Err(err!("ps failed")),
                path => Ok(path.map(str::to_owned)),
            })
        }),
        alive: Rc::new(move |pid| !gone.borrow().contains(&pid)),
        now: Some(Rc::new(|| time::parse("2026-11-26T03:00:00Z").unwrap())),
    });
    center.track(SESSION, &roots);
    Made { center, cli, dead, log }
}

impl Made {
    async fn own(&self, name: &str, args: &Value) -> Result<Value> {
        let center = &self.center;
        let app = args.get("app").and_then(Value::as_str);
        Ok(match name {
            "@status" => json::to_value(&center.refresh_status().await),
            "@choices" => json::to_value(&center.choices(SESSION).await?),
            "@attach" => {
                let on = |name: &str| args["options"][name] == true;
                let outcome = center.attach(SESSION, app.unwrap(), AttachOptions { activate: on("activate"), announce: on("announce") }).await?;
                let windows: Vec<Value> = outcome.windows.iter().map(|window| value!({ "id": window.id, "title": window.title })).collect();
                value!({ "name": outcome.app.name, "launched": outcome.launched, "windows": windows })
            }
            "@detach" => center.detach(SESSION, app).iter().map(|app| app.name.clone()).collect(),
            "@cursor" => {
                center.set_cursor(SESSION, args["on"] == true).await?;
                Value::Null
            }
            "@retain" => {
                center.retain(&words(&args["ids"]).into_iter().collect());
                Value::Null
            }
            "@close" => {
                center.close().await;
                Value::Null
            }
            "@sweep" => {
                center.sweep().await?;
                Value::Null
            }
            "@session" => json::to_value(center.session(SESSION)),
            "@label" => center.ref_label(SESSION, args["ref"].as_str().unwrap()).into(),
            "@dead" => {
                self.dead.borrow_mut().extend(numbers(&args["pids"]));
                Value::Null
            }
            "@apps" => {
                self.cli.apps.replace(args["apps"].as_array().unwrap().clone());
                Value::Null
            }
            name => panic!("모르는 단계: {name}"),
        })
    }

    async fn step(&self, name: &str, args: &Value) {
        let entry = if name.starts_with('@') {
            match self.own(name, args).await {
                Ok(done) => value!({ "value": done }),
                Err(error) => value!({ "error": error.to_string() }),
            }
        } else {
            let server = desktop_mcp_server(SESSION, &self.center);
            let tool = server.tools.iter().find(|tool| tool.name == name).unwrap_or_else(|| panic!("도구가 없습니다: {name}"));
            value!({ "result": tool.call(args.clone()).await.unwrap() })
        };
        self.log.borrow_mut().push(entry);
        rt::sleep(2).await;
    }
}

#[test]
fn 도구_목록이_원본과_같다() {
    run(async {
        let server = desktop_mcp_server(SESSION, &make(value!({})).center);
        same(&value!({ "name": server.name, "version": server.version, "instructions": server.instructions }), golden("server"), "server");
        let listed = list_tools(Some(&server)).unwrap();
        for (ours, theirs) in listed.iter().zip(rows("tools")) {
            same(ours, theirs, "");
        }
        assert_eq!(listed.len(), rows("tools").len());
    });
}

#[test]
fn 도구와_수명의_명령_줄과_알림과_답이_원본과_같다() {
    run(async {
        for case in rows("calls") {
            let made = make(case.clone());
            for step in case["steps"].as_array().unwrap() {
                made.step(step[0].as_str().unwrap(), &step[1]).await;
            }
            let (ours, theirs) = (holderless(&*made.log.borrow()), case["log"].as_array().unwrap());
            let ours = ours.as_array().unwrap();
            for (at, (ours, theirs)) in ours.iter().zip(theirs).enumerate() {
                let about = format!("{} 의 {at}", case["steps"]);
                if ours.get("run").or(ours.get("result")).is_some() {
                    same(ours, theirs, &about);
                }
                assert_eq!(ours, theirs, "{about}");
            }
            assert_eq!(ours.len(), theirs.len(), "{}", case["steps"]);
        }
    });
}

#[test]
fn 기억하는_snapshot_과_최근_조작의_수가_원본과_같다() {
    run(async {
        let shots: Vec<Value> = (0..66)
            .map(|at| value!({ "ok": true, "command": "snapshot", "data": { "snapshot_id": format!("n{at}"), "tree": { "ref_id": format!("@n{at}:e1"), "role": "button" } } }))
            .collect();
        let busy = make(value!({ "apps": [support::slack()], "replies": { "snapshot": shots } }));
        busy.step("desktop_attach", &value!({ "app": "Slack" })).await;
        for _ in 0..66 {
            busy.step("desktop_snapshot", &value!({})).await;
        }
        for pair in golden("limits")["kept"].as_array().unwrap() {
            assert_eq!(Value::from(busy.center.ref_label(SESSION, pair[0].as_str().unwrap())), pair[1], "{pair}");
        }
        for _ in 0..32 {
            busy.step("desktop_click", &value!({ "ref_id": "@n65:e1" })).await;
        }
        let activity: Vec<String> = busy.center.session(SESSION).activity.into_iter().map(|entry| entry.id).collect();
        same(&activity, &golden("limits")["activity"], "activity");
    });
}

#[test]
fn 명령_줄과_답을_읽는_꼴이_원본과_같다() {
    for case in rows("args") {
        let (command, positionals) = (words(&case["command"]), words(&case["positionals"]));
        let refs = |list: &[String]| list.iter().map(|part| part.clone().leak() as &str).collect::<Vec<_>>();
        same(&desktop_args(&refs(&command), &case["options"], &refs(&positionals)), &case["line"], &case.to_string());
    }
    for case in rows("envelopes") {
        same(&parse_envelope(case["text"].as_str().unwrap()), &case["envelope"], &case["text"].to_string());
    }
}

#[test]
fn 권한_안내가_원본과_같다() {
    for pair in rows("holders") {
        assert_eq!(permission_holder(pair[0].as_str()), pair[1].as_str().unwrap());
    }
    for pair in rows("hints") {
        let permission = DesktopPermission::parse(pair[0].as_str().unwrap()).unwrap();
        assert_eq!(permission_hint(permission, "soguem"), pair[1].as_str().unwrap());
    }
    for case in rows("hinted") {
        same(&with_permission_hints(envelope(&case["envelope"]), "soguem"), &case["hinted"], &case["envelope"].to_string());
    }
}

#[derive(Default)]
struct Runner {
    seen: RefCell<Vec<Value>>,
    result: ProcessResult,
}

impl ProcessRunning for Runner {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        assert!(options.current_directory.is_none());
        self.seen.borrow_mut().push(value!({ "executable": executable, "args": args, "options": {
            "environment": options.environment, "timeout": options.timeout.map(jskit::Num),
        } }));
        ready(Ok(self.result.clone()))
    }
}

#[test]
fn agent_desktop_을_부르는_꼴이_원본과_같다() {
    run(async {
        for case in rows("runs") {
            let written = |name: &str| case.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
            let exit_code = case.get("exitCode").and_then(Value::as_i64).unwrap_or(0);
            let result = ProcessResult { exit_code, stdout: written("stdout"), stderr: written("stderr"), stdout_bytes: None };
            let runner = Rc::new(Runner { result, ..Runner::default() });
            let binary = case.get("binary").is_none().then(|| "/bin/agent-desktop".to_owned());
            let cli = DesktopCli::new(DesktopCliInit { binary: Rc::new(move || binary.clone()), home: "/home".to_owned(), runner: runner.clone() });
            let outcome = match cli.run(words(&case["args"]), case.get("timeout").and_then(Value::as_f64)).await {
                Ok(reply) => value!({ "reply": holderless(&reply) }),
                Err(error) => value!({ "error": error.to_string(), "unavailable": error.is::<DesktopUnavailable>() }),
            };
            same(&outcome, &case["outcome"], &case["args"].to_string());
            same(&*runner.seen.borrow(), &case["seen"], &case["args"].to_string());
        }
    });
}

#[test]
fn 설치와_자리가_원본과_같다() {
    use std::os::unix::fs::PermissionsExt;
    korean();
    let setup = golden("setup");
    let folder = tempfile::Builder::new().prefix("golden-desktop-").tempdir().unwrap();
    let data = folder.path().to_string_lossy().into_owned();
    let rooted = |value: Value| json::parse(&json::stringify(&value).replace(&data, "<data>")).unwrap();
    let command = |id: DesktopSetup| match desktop_setup_command(id, &data) {
        Ok(command) => rooted(value!({ "executable": command.executable, "args": command.args, "environment": command.environment })),
        Err(error) => value!({ "error": error.to_string() }),
    };
    let state = || value!([rooted(desktop_binary(&data).into()), command(DesktopSetup::DesktopAccess)]);
    same(&state(), &setup["before"], "before");
    let tools = desktop_tool_directory(&data);
    let tools = Path::new(&tools);
    std::fs::create_dir_all(tools).unwrap();
    std::fs::write(tools.join("agent-desktop"), "").unwrap();
    std::fs::set_permissions(tools.join("agent-desktop"), std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(Value::from(desktop_binary(&data)), setup["alone"]);
    std::fs::write(tools.join("agent-desktop-macos-helper"), "").unwrap();
    same(&state(), &setup["after"], "after");
    if process_arch() == "arm64" {
        same(&command(DesktopSetup::Desktop), &setup["command"], "command");
    }
    let notes = value!({ "desktop": desktop_setup_notes(DesktopSetup::Desktop), "desktopAccess": desktop_setup_notes(DesktopSetup::DesktopAccess) });
    same(&holderless(&notes), &setup["notes"], "notes");
    for pair in setup["ids"].as_array().unwrap() {
        assert_eq!(Value::from(is_desktop_setup(pair[0].as_str().unwrap())), pair[1], "{pair}");
    }
    for pair in setup["archives"].as_array().unwrap() {
        let ours = desktop_archive(pair[0].as_str().unwrap()).map(|archive| value!({ "url": archive.url, "sha256": archive.sha256 }));
        assert_eq!(value!(ours), pair[1], "{pair}");
    }
    let paths = &setup["paths"];
    let data = paths["data"].as_str().unwrap();
    assert_eq!(desktop_tool_directory(data), paths["tool"].as_str().unwrap());
    assert_eq!(desktop_state_root(data), paths["state"].as_str().unwrap());
}

#[test]
fn 세션에_얹는_말이_원본과_같다() {
    korean();
    let extension = DesktopExtension::new(make(value!({})).center, Rc::new(|| true)).unwrap();
    let context = SessionExtensionContext { session_id: Some(SESSION.to_owned()), cwd: Some("/repo".to_owned()), ..SessionExtensionContext::default() };
    assert_eq!(extension.contribute(&context).system_prompt.unwrap(), golden("prompt").as_str().unwrap());
}
