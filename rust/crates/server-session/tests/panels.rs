mod workspace;

use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::rc::Rc;

use agent_drivers::testing::{FakeAgent, FakeAgentInit, until};
use agent_drivers::{
    AgentInspectTopic, AgentKind, AgentSessionSpec, AgyAgentOptions, ClaudeAgentOptions, InspectSection, McpServerState, McpSignIn, SessionAbilities,
    SessionClaims, SessionClose, SessionUpdate, agy_agent, claude_agent,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use indexmap::IndexMap;
use jskit::rt::{self, LocalFuture};
use jskit::{Result, re};
use serde::Deserialize;
use serde_json::{Value, json};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use server_session::{
    AgentSessionStart, CliOutput, LiveSession, LiveSessionController, LiveSessionControllerInit, LiveSessionInit, LiveSessionRequest, LiveSessionSink,
    PanelContext, peer_mention_snippet, peer_state, peer_transcript, session_panel, session_panel_action,
};
use shared_protocol::{ComposerInjection, SessionItemsPatch};
use shared_session::{ConversationContent, SessionPanelName, TerminalLaunchTarget, TerminalLaunchTargetKind};
use soguem_tools::encode_uri_component;
use workspace::{Folder, ROOT, Seed, equal, golden, outcome, planted, run, same};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PanelCase {
    agent: AgentKind,
    connected: bool,
    items: Vec<SessionUpdate>,
    files: Vec<Seed>,
    plugins: Value,
    sign_in: Option<McpSignIn>,
    cli: Option<i64>,
    inspected: IndexMap<AgentInspectTopic, Vec<InspectSection>>,
    servers: Vec<McpServerState>,
    steps: Vec<Value>,
    peer: Value,
    changed: Value,
    requests: Value,
    calls: Value,
    cli_calls: Value,
    mcp_actions: Value,
    mcp_sign_ins: Value,
}

fn hidden(value: &Value, root: &str) -> Value {
    let text = value.to_string().replace(root, ROOT).replace(&encode_uri_component(root), "$ENCODED");
    let text = re!(r"\d{4}-\d\d-\d\d( |T)[\d:.]+Z?").replace_all(&text, "$$NOW").into_owned();
    serde_json::from_str(&re!(r"20\d\d-\d\d-\d\d").replace_all(&text, "$$DAY")).unwrap()
}

#[derive(Default)]
struct Requests(RefCell<Vec<Value>>);

impl LiveSessionSink for Requests {
    fn head(&self, _: &Rc<LiveSession>) {}
    fn items(&self, _: &Rc<LiveSession>, _: SessionItemsPatch) {}
    fn composer(&self, _: &Rc<LiveSession>, _: ComposerInjection) {}
    fn request(&self, _: &Rc<LiveSession>, request: LiveSessionRequest) {
        let LiveSessionRequest::ChangeCwd { directory } = request else { panic!("{request:?}") };
        self.0.borrow_mut().push(json!({ "kind": "changeCwd", "directory": directory }));
    }
}

#[derive(Default)]
struct Commands(RefCell<Vec<Value>>);

impl ProcessRunning for Commands {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        let line: Vec<&str> = [executable].iter().chain(args).copied().collect();
        self.0.borrow_mut().push(json!({ "args": line, "options": { "currentDirectory": options.current_directory, "timeout": options.timeout } }));
        let answer = if args.last() == Some(&"깨짐") {
            ProcessResult { exit_code: 1, stdout: "나온 말".into(), stderr: "첫 줄\n마지막 줄 \n".into(), stdout_bytes: None }
        } else {
            ProcessResult::default()
        };
        Box::pin(async move { Ok(answer) })
    }
}

fn notices(controller: &LiveSessionController) -> Vec<Value> {
    let model = controller.snapshot();
    let found = model.items.iter().filter_map(|item| match &item.content {
        ConversationContent::Notice { notice } => Some(serde_json::to_value(notice).unwrap()),
        _ => None,
    });
    found.collect()
}

fn listed(root: &Path, at: &str, found: &mut Vec<String>) {
    let mut names: Vec<String> = fs::read_dir(root.join(at)).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    names.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
    for name in names {
        let path = if at.is_empty() { name } else { format!("{at}/{name}") };
        if root.join(&path).is_dir() { listed(root, &path, found) } else { found.push(path) }
    }
}

fn changed(root: &Folder, files: &[Seed]) -> Value {
    let mut paths = Vec::new();
    listed(Path::new(root.path()), "", &mut paths);
    let unchanged = |path: &str, content: &[u8]| {
        files.iter().any(|file| file.path == path && file.base64.as_ref().is_some_and(|seed| BASE64_STANDARD.decode(seed).unwrap() == content))
    };
    let mut found = Vec::new();
    for path in paths {
        let content = fs::read(root.join(&path)).unwrap();
        if !unchanged(&path, &content) {
            found.push(json!([path, String::from_utf8(content).unwrap()]));
        }
    }
    Value::Array(found)
}

#[test]
fn 세션_패널의_줄과_고른_결과와_남는_말과_파일이_원본과_같다() {
    let cases: Vec<PanelCase> = golden("panels");
    assert!(cases.len() >= 6);
    run(async {
        for (index, case) in cases.iter().enumerate() {
            let root = planted(&case.files);
            let (home, directory, executable) = (root.at("집"), root.at("일감"), root.at("bin/agent"));
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
            let plugins = case.plugins.as_str().unwrap().replace(ROOT, root.path());
            let environment = IndexMap::from([("PLUGINS".to_owned(), plugins)]);
            let definition = match case.agent {
                AgentKind::Claude => claude_agent(ClaudeAgentOptions::default()),
                AgentKind::Agy => agy_agent(AgyAgentOptions::default()),
                other => panic!("{other}"),
            };
            let agent =
                FakeAgent::new(FakeAgentInit { abilities: SessionAbilities { mcp_control: true, inspect: true, ..Default::default() }, ..Default::default() });
            agent.inspected.replace(case.inspected.clone());
            agent.mcp_server_states.replace(case.servers.clone());
            agent.mcp_sign_in.replace(case.sign_in.clone());
            agent.mcp_failing.replace(Some("bad".into()));
            let mut spec = AgentSessionSpec::new(case.agent, directory.clone(), executable.clone());
            spec.env = environment.clone();
            let mut start = AgentSessionStart::new(definition.clone(), spec);
            start.connection = Some(agent.clone());
            let mut init = LiveSessionControllerInit::new("c1", start);
            init.claims = Some(SessionClaims::new(|_| Ok(false)));
            let cli_calls = Rc::new(RefCell::new(Vec::<Vec<String>>::new()));
            if let Some(exit_code) = case.cli {
                let calls = cli_calls.clone();
                init.cli = Some(Rc::new(move |argv| {
                    calls.borrow_mut().push(argv);
                    Box::pin(async move { Ok(CliOutput { exit_code, stdout: String::new(), stderr: "앞\n명령 실패\n".into() }) })
                }));
            }
            let controller = LiveSessionController::new(init);
            controller.replay_recorded(&case.items);
            let requests = Rc::new(Requests::default());
            let target = TerminalLaunchTarget { kind: TerminalLaunchTargetKind::Home, label: "일감".into(), directory, worktree_of: None };
            let mut init = LiveSessionInit::new(target, controller.clone(), requests.clone());
            init.id = Some("s1".into());
            let session = LiveSession::new(init);
            if case.connected {
                session.start(None, None, None);
                until(|| {
                    let status = controller.snapshot().status;
                    status.session_id.is_some() && status.is_starting != Some(true)
                })
                .await
                .unwrap();
                rt::sleep(80).await;
            }
            let commands = Rc::new(Commands::default());
            let context = PanelContext {
                session: session.clone(),
                definition,
                home,
                executable,
                environment,
                runner: commands.clone(),
                plan_usage: None,
                local_usage: None,
            };
            let noted = Cell::new(notices(&controller).len());
            for (at, step) in case.steps.iter().enumerate() {
                let read = |name: &str| step.get(name).map(|value| value.as_str().unwrap().replace(ROOT, root.path()));
                let name = |key: &str| serde_json::from_value::<SessionPanelName>(step[key].clone()).unwrap();
                let answer = if step.get("panel").is_some() {
                    outcome(session_panel(&context, name("panel"), read("row").as_deref(), read("argument").as_deref()).await)
                } else {
                    let row = step["row"].as_str().unwrap().replace("$ENCODED", &encode_uri_component(root.path()));
                    outcome(session_panel_action(&context, name("act"), &row).await)
                };
                let said = notices(&controller);
                let actual = json!({ "answer": answer, "notices": said[noted.get()..] });
                noted.set(said.len());
                let expected = json!({ "answer": step["answer"], "notices": step["notices"] });
                equal(&hidden(&actual, root.path()), &expected, &format!("{index}번 경우 {at}번 걸음 {step}"));
            }
            let peer = json!({
                "state": peer_state(&session),
                "one": peer_transcript(&session, 1),
                "all": peer_transcript(&session, 8),
                "snippet": peer_mention_snippet(&session),
            });
            equal(&hidden(&peer, root.path()), &case.peer, &index);
            same(&hidden(&changed(&root, &case.files), root.path()), &case.changed, &index);
            same(&hidden(&json!(*requests.0.borrow()), root.path()), &case.requests, &index);
            same(&hidden(&json!(*commands.0.borrow()), root.path()), &case.calls, &index);
            same(&hidden(&json!(*cli_calls.borrow()), root.path()), &case.cli_calls, &index);
            let actions: Vec<Value> = agent.mcp_actions.borrow().iter().map(|done| json!({ "action": done.action, "server": done.server })).collect();
            equal(&actions, &case.mcp_actions, &index);
            same(&*agent.mcp_sign_ins.borrow(), &case.mcp_sign_ins, &index);
            if case.connected {
                controller.close(SessionClose::default()).await;
            }
        }
    });
}
