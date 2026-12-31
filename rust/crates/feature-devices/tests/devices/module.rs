use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use agent_drivers::testing::{FakeAgent, FakeAgentInit, TEST_MCP_BASE, call_http_tool, until};
use agent_drivers::{AgentConnection, AgentKind, AgentSessionSpec, McpHttpEndpoints, SessionClaims};
use feature_devices::install;
use jskit::rt;
use serde_json::{Value, json};
use server_data::{LocalStore, ProcessResult};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices};
use server_session::{CreateSession, LiveSession, SessionEngine, SessionEngineOptions, SessionLaunch, SessionShellContext, ShellPlan};
use shared_protocol::protocol::devices::{DEVICE_SCREEN_STREAM, DevicePlatform};
use shared_session::{TerminalLaunchTarget, TerminalLaunchTargetKind};
use tempfile::TempDir;

use crate::device_center::{Acts, FakeBackend, FakePeer, galaxy, iphone, old_phone, params};
use crate::support::{FakeRunner, contains, failure, matches, path_of, run, temporary};

const PROMPT: &str = include_str!("../../prompts/devices.md");

struct World {
    folder: TempDir,
    server: Rc<FakeServer>,
    host: Rc<AppHost>,
    engine: Rc<SessionEngine>,
    ios: Rc<FakeBackend>,
    module: Rc<dyn AppModule>,
    specs: Rc<RefCell<Vec<AgentSessionSpec>>>,
    agents: Rc<RefCell<Vec<Rc<FakeAgent>>>>,
}

fn world() -> World {
    let folder = temporary("soguem-devices-module-");
    let root = path_of(&folder);
    let home = format!("{root}/home");
    fs::create_dir_all(format!("{root}/work")).unwrap();
    fs::create_dir_all(&home).unwrap();
    let server = FakeServer::new();
    let init = AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), |_| Ok(BaseServices::default()));
    let host = AppHost::new(AppHostInit { home: Some(home.clone()), data_directory: Some(format!("{root}/data")), ..init }).unwrap();
    let specs: Rc<RefCell<Vec<AgentSessionSpec>>> = Rc::default();
    let agents: Rc<RefCell<Vec<Rc<FakeAgent>>>> = Rc::default();
    let (seen, made, shell_home) = (specs.clone(), agents.clone(), home.clone());
    let runner = FakeRunner::new(|_, _| ProcessResult { exit_code: 128, stdout: String::new(), stderr: "not a git repository".to_owned(), stdout_bytes: None });
    let options = SessionEngineOptions {
        make_connection: Some(Rc::new(move |spec, open| {
            seen.borrow_mut().push(spec.clone());
            let agent = FakeAgent::new(FakeAgentInit { spec: Some(spec.clone()), open: Some(open.clone()), ..FakeAgentInit::default() });
            made.borrow_mut().push(agent.clone());
            agent as Rc<dyn AgentConnection>
        })),
        shell: Some(Rc::new(SessionShellContext::with(
            Rc::new(|_, _, _, _| rt::ready(None)),
            move || ShellPlan {
                shell: "/bin/zsh".to_owned(),
                environment: [("PATH", "/login/bin"), ("HOME", shell_home.as_str())].map(|(name, value)| (name.to_owned(), value.to_owned())).into(),
            },
            &home,
        ))),
        home: Some(home),
        claims: Some(SessionClaims::new(|_| Ok(false))),
        runner: Some(runner),
        agy_workspace: Some(format!("{root}/agy")),
        browser_shim_root: Some(format!("{root}/browser")),
        resolve_executable: Some(Rc::new(|_, _| None)),
        ..SessionEngineOptions::default()
    };
    let engine = server_session::install(&host, options).unwrap();
    let ios = FakeBackend::new(DevicePlatform::Ios, vec![iphone(), old_phone()], None, None, Acts::default());
    let phones = FakeBackend::new(DevicePlatform::Android, vec![galaxy()], None, Some("adb"), Acts::default());
    let module = install(&host, &engine, Some(vec![ios.clone(), phones])).unwrap();
    World { folder, server, host, engine, ios, module, specs, agents }
}

impl World {
    async fn call(&self, name: &str, args: Value) -> jskit::Result<Value> {
        self.server.call(name, Some(args)).await
    }

    async fn open(&self) -> Rc<LiveSession> {
        let target = TerminalLaunchTarget {
            kind: TerminalLaunchTargetKind::Repo,
            label: "work".to_owned(),
            directory: format!("{}/work", path_of(&self.folder)),
            worktree_of: None,
        };
        self.engine.create_session(CreateSession::new(target, SessionLaunch::new(AgentKind::Claude))).await.unwrap()
    }

    fn spec(&self) -> AgentSessionSpec {
        self.specs.borrow().last().unwrap().clone()
    }

    fn servers(&self) -> Vec<String> {
        self.spec().mcp_servers.into_iter().map(|server| server.name).collect()
    }
}

#[test]
fn 모듈이_인텐트와_화면_흐름을_걸고_뜰_때_기기를_살핀다() {
    run(async {
        let world = world();
        assert_eq!(world.module.name(), "devices");
        let names: Vec<String> = world.server.intent_names().into_iter().filter(|name| name.starts_with("devices.")).collect();
        assert_eq!(
            names,
            ["devices.refresh", "devices.attach", "devices.detach", "devices.shutdown", "devices.record", "devices.screenshot", "devices.dismiss"]
        );
        assert!(!world.ios.watched());
        world.module.clone().bootstrapped().await.unwrap();
        until(|| world.server.last("devices.list").is_some()).await.unwrap();
        assert_eq!(world.server.last("devices.list").unwrap()["devices"].as_array().unwrap().len(), 3);
        assert!(world.ios.watched());

        assert_eq!(world.server.call("devices.refresh", None).await.unwrap(), Value::Null);
        let attached = world.call("devices.attach", json!({ "id": "S1", "device": "ios" })).await.unwrap();
        matches(&attached, json!({ "status": "ready", "device": { "id": "ios:U0" } }));
        contains(&failure(world.call("devices.attach", json!({ "id": "S1", "device": "x" })).await), "No device matches \"x\"");
        assert!(world.call("devices.attach", json!({ "id": "S1" })).await.is_err());
        assert!(world.call("devices.record", json!({ "id": "S1", "action": "pause" })).await.is_err());
        assert_eq!(world.call("devices.dismiss", json!({ "id": "S1", "notice": "n" })).await.unwrap(), Value::Null);

        let stream = world.server.stream(DEVICE_SCREEN_STREAM).unwrap();
        stream(params(&[("device", "ios:U0")]), Rc::new(FakePeer::default())).await.unwrap().close();

        assert_eq!(world.call("devices.detach", json!({ "id": "S1" })).await.unwrap(), Value::Null);
        matches(&world.server.last("devices.session:S1"), json!({ "status": "idle" }));
        assert_eq!(world.call("devices.shutdown", json!({ "device": "ios:U0" })).await.unwrap(), Value::Null);
        world.module.clone().shutdown().await.unwrap();
        assert!(!world.ios.watched());
        world.host.shutdown().await;
    });
}

fn asking(id: &str, name: &str, input: Value) -> Value {
    json!({
        "sessionId": "fake-session-1",
        "options": [{ "optionId": "ok", "name": "Allow", "kind": "allow_once" }, { "optionId": "no", "name": "Reject", "kind": "reject_once" }],
        "toolCall": { "toolCallId": id, "name": name, "rawInput": input },
    })
}

#[test]
fn 세션에_기기_도구와_안내와_자동_허용이_실리고_내리면_빠진다() {
    run(async {
        let world = world();
        McpHttpEndpoints::shared().configure(|| Some(TEST_MCP_BASE.to_owned()));
        world.open().await;
        let without = world.servers();
        assert!(!without.is_empty() && !without.contains(&"device".to_owned()), "{without:?}");
        assert!(!world.spec().system_prompt_append.unwrap().contains(PROMPT.trim()));

        world.module.clone().assembled(Rc::new(BaseServices::default())).await.unwrap();
        let live = world.open().await;
        assert_eq!(world.servers(), [vec!["device".to_owned()], without.clone()].concat());
        let spec = world.spec();
        contains(spec.system_prompt_append.as_ref().unwrap(), PROMPT.trim());
        let server = spec.mcp_servers.iter().find(|server| server.name == "device");
        let agent = world.agents.borrow().last().unwrap().clone();
        live.start(None, None, None);
        until(|| live.controller.status().session_id.is_some()).await.unwrap();
        let announced = json!({
            "sessionUpdate": "tool_call",
            "toolCallId": "t0",
            "name": "mcp__device__device_attach",
            "title": "mcp__device__device_attach",
            "rawInput": { "device": "ios" },
        });
        agent.update(&agent.session_id(), announced);
        let attached = call_http_tool(server, "device_attach", json!({ "device": "ios" }), None).await.unwrap();
        assert!(!attached.is_error, "{}", attached.text);
        let topic = format!("devices.session:{}", live.id);
        matches(&world.server.last(&topic), json!({ "status": "ready", "device": { "id": "ios:U0" } }));

        let ask = |id: &str, name: &str, input: Value| agent.request("session/request_permission", asking(id, name, input), None);
        let allowed = json!({ "outcome": { "outcome": "selected", "optionId": "ok" } });
        assert_eq!(ask("t1", "mcp__device__device_tap", json!({ "x": 1, "y": 1 })).await.unwrap(), allowed);
        assert_eq!(ask("t2", "mcp__device__device_screenshot", json!({})).await.unwrap(), allowed);
        assert!(live.controller.snapshot().pending.is_empty());
        let saving = ask("t3", "mcp__device__device_screenshot", json!({ "save": true }));
        until(|| live.controller.snapshot().pending.len() == 1).await.unwrap();
        let attaching = ask("t4", "mcp__device__device_attach", json!({}));
        until(|| live.controller.snapshot().pending.len() == 2).await.unwrap();
        live.terminate_now();
        drop((saving, attaching));

        world.module.clone().shutdown().await.unwrap();
        world.open().await;
        assert_eq!(world.servers(), without);
        world.host.shutdown().await;
    });
}
