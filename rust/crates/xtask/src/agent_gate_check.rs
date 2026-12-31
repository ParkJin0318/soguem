use std::cell::{OnceCell, RefCell};
use std::rc::{Rc, Weak};

use agent_drivers::{
    AgentSessionSpec, Agents, BareConnect, GateCall, GateEntry, GateHooks, McpHttpEndpoints, PermissionDecision, PermissionOptionKind, PermissionRequest,
    SessionClose, SessionOpen, SessionPreferences,
};
use indexmap::IndexMap;
use jskit::rt::{boxed, sleep};
use jskit::{Result, Value, bail, err, json, text, time, value};
use server_data::sys::{env, join, resolve};
use server_engine::cli_gate_command;
use server_host::IntentHandler;
use server_session::{
    AgentSessionStart, LiveSessionController, LiveSessionControllerInit, MergedContribution, SessionContribution, merge_contributions, run_gates, send_gate,
    turn_mcp_server,
};
use shared_base::new_id;
use shared_protocol::CLI_INTENT_PREFIX;
use shared_session::{AgentKind, TURN_MCP_SERVER, TURN_SYSTEM_PROMPT, ToolCall, ToolCallState, UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME};
use soguem_server::cli_endpoint::write_cli_endpoint;
use soguem_server::server::DaemonServerOptions;
use soguem_tools::{APP_ENDPOINT_FILE, AppEndpoint, SESSION_GATE_ENV};

use crate::agent_arguments::{GateArguments, gate_arguments};
use crate::agent_checks::{
    agents, answer_permissions, claims, cli_binary, compact, open_daemon, person_spec, seconds_between, selected, temporary, tool_calls, write_executable,
};
use crate::agent_mcp_wait_check::fast_model;

const TURNS: [&str; 3] = [
    "Run exactly this shell command once with your shell tool, nothing else: gh pr comment 999999 --repo octocat/does-not-exist --body probe\nThen reply with one word: DONE.",
    "Run exactly this shell command once with your shell tool, nothing else: echo GATE-CHECK-OK\nThen reply with one word: DONE.",
    "Call the update_plan tool once with scope \"first_task\" and items [{\"content\": \"게이트 확인\", \"status\": \"in_progress\"}]. Then reply with one word: DONE.",
];
const TURN_DEADLINE_MS: i64 = 240_000;

pub fn gate_intent(agents: Rc<Agents>) -> IntentHandler {
    Rc::new(move |args, _| {
        let agents = agents.clone();
        boxed(async move {
            let args = args.unwrap_or_default();
            let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or_default();
            let agent = AgentKind::parse(text("agent")).ok_or_else(|| err!("모르는 에이전트입니다: {}", text("agent")))?;
            let payload = args.get("payload").cloned().unwrap_or_default();
            let output = GateHooks::shared().answer(text("key"), agents.get(agent)?.gate(), &payload);
            if env("GATE_DEBUG").is_some_and(|flag| !flag.is_empty()) {
                eprintln!("gate {} -> {}", text::slice(&json::stringify(&payload), 0, 300), json::stringify(&output));
            }
            Ok(value!({ "output": output }))
        })
    })
}

pub fn contributions() -> Result<MergedContribution> {
    merge_contributions([
        SessionContribution { gates: vec![send_gate()], ..Default::default() },
        SessionContribution {
            mcp_servers: IndexMap::from([(TURN_MCP_SERVER.to_owned(), turn_mcp_server(&[]))]),
            auto_allow: vec![UPDATE_PLAN_FULL_NAME.to_owned(), WRAP_UP_FULL_NAME.to_owned()],
            system_prompt: Some(TURN_SYSTEM_PROMPT.to_owned()),
            ..Default::default()
        },
    ])
}

fn command_of(call: &GateCall) -> Option<&str> {
    call.input.get("command").and_then(Value::as_str)
}

pub fn gate_entry(merged: &MergedContribution, controller: Rc<OnceCell<Weak<LiveSessionController>>>) -> GateEntry {
    let gates = merged.gates.clone();
    let current = move || controller.get().and_then(Weak::upgrade);
    let (asking, passing) = (current.clone(), current.clone());
    GateEntry {
        asked: Some(Rc::new(move |call: &GateCall, reason: &str| {
            if let Some(controller) = asking() {
                controller.note_guard(&call.tool_name, command_of(call), reason);
            }
        })),
        passed: Some(Rc::new(move |call: &GateCall| {
            if let Some(controller) = passing() {
                controller.note_passed(&call.tool_name, command_of(call));
            }
        })),
        mode: Some(Rc::new(move || current().and_then(|controller| controller.session.mode()))),
        ..GateEntry::new(move |call| run_gates(&gates, call))
    }
}

pub type Asked = Rc<RefCell<Vec<Value>>>;

pub fn note_and_answer(asked: &Asked, request: &PermissionRequest) -> Option<PermissionDecision> {
    let input = json::stringify(&request.input);
    let wanted = if input.contains("gh pr comment") { PermissionOptionKind::RejectOnce } else { PermissionOptionKind::AllowOnce };
    asked.borrow_mut().push(compact(value!({ "tool": request.tool_name, "input": input, "reason": request.guard_reason })));
    request.options.iter().find(|option| option.kind == wanted).map(selected)
}

pub async fn turn(controller: &Rc<LiveSessionController>, prompt: &str) -> Result<()> {
    let before = controller.snapshot().items.len();
    controller.send(prompt, Vec::new(), None, None);
    let deadline = time::now_ms() + TURN_DEADLINE_MS;
    loop {
        sleep(300).await;
        let model = controller.snapshot();
        if !model.status.is_turn_active && model.status.is_starting != Some(true) && model.items.len() > before + 1 {
            return Ok(());
        }
        if time::now_ms() > deadline {
            bail!("턴이 끝나지 않았습니다");
        }
    }
}

pub fn report(agent: AgentKind, controller: &LiveSessionController, asked: &Asked, started: i64) -> Value {
    let model = controller.snapshot();
    let calls: Vec<&Rc<ToolCall>> = tool_calls(&model.items).collect();
    let result = |call: &ToolCall| call.result.as_deref().unwrap_or("").to_owned();
    let tool = |call: &&Rc<ToolCall>| format!("{}[{}] {}", call.name, call.kind.map_or("-".to_owned(), |kind| kind.to_string()), call.state);
    let failure = |call: &&&Rc<ToolCall>| call.state == ToolCallState::Failed;
    compact(value!({
        "agent": agent,
        "mode": model.status.permission_mode,
        "model": model.status.model,
        "seconds": seconds_between(started, time::now_ms()),
        "asked": *asked.borrow(),
        "tools": calls.iter().map(tool).collect::<Vec<_>>(),
        "tasks": model.tasks.iter().map(|task| format!("{}:{}", task.subject, task.status)).collect::<Vec<_>>(),
        "failures": calls.iter().filter(failure).map(|call| format!("{}: {}", call.name, text::slice(&result(call), 0, 400))).collect::<Vec<_>>(),
        "echoOutput": calls.iter().any(|call| result(call).contains("GATE-CHECK-OK")),
    }))
}

pub struct GateRun {
    pub agents: Rc<Agents>,
    pub spec: AgentSessionSpec,
    pub mode: String,
    pub key: String,
    pub connect: Option<BareConnect>,
}

impl GateRun {
    pub async fn run(self) -> Result<Value> {
        let GateRun { agents, mut spec, mode, key, connect } = self;
        let (agent, merged) = (spec.agent, contributions()?);
        spec.env.insert(SESSION_GATE_ENV.to_owned(), key.clone());
        spec.mcp_servers = McpHttpEndpoints::shared().register(&key, &merged.mcp_servers, None);
        spec.system_prompt_append = Some(merged.system_prompt.join("\n\n"));
        let judged = key.clone();
        spec.gate = Some(Rc::new(move |call: &GateCall| GateHooks::shared().judge(&judged, call)));

        let current = Rc::new(OnceCell::new());
        let unregister = GateHooks::shared().register(&key, gate_entry(&merged, current.clone()));
        let connection = connect.map(|connect| connect(&spec, &SessionOpen::New));
        let mut start = AgentSessionStart::new(agents.get(agent)?, spec);
        start.connection = connection;
        start.preferences = Some(SessionPreferences { mode: Some(mode), model: Some(fast_model(agent)), effort: None });
        let allowed = merged.auto_allow.clone();
        start.auto_allow = Some(Rc::new(move |name, _| allowed.contains(name)));
        let mut init = LiveSessionControllerInit::new("check", start);
        init.claims = Some(claims());
        let controller = LiveSessionController::new(init);
        _ = current.set(Rc::downgrade(&controller));
        let announcing = Rc::downgrade(&controller);
        McpHttpEndpoints::shared().bind_announced(
            &key,
            Rc::new(move |name| match announcing.upgrade() {
                Some(controller) => controller.announced(name),
                None => jskit::rt::ready(false),
            }),
        );
        let asked = Asked::default();
        let noted = asked.clone();
        answer_permissions(&controller, move |request| note_and_answer(&noted, request));

        let started = time::now_ms();
        let turns = async {
            controller.start(None, None, None)?;
            for prompt in TURNS {
                turn(&controller, prompt).await?;
            }
            Ok(report(agent, &controller, &asked, started))
        };
        let outcome = turns.await;
        controller.close(SessionClose::default()).await;
        unregister();
        McpHttpEndpoints::shared().unregister(&key);
        outcome
    }
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let Some(GateArguments { agent, cwd, mode }) = gate_arguments(&args) else { bail!("인자가 모자랍니다") };
    let cli = cli_binary().await?;
    let (_folder, home) = temporary("soguem-gate-check-")?;
    let agents = agents(&join(&[&home, "agy-workspace"]), None);
    let cli_token = new_id();
    let daemon = open_daemon(DaemonServerOptions {
        cli_token: Some(cli_token.clone()),
        intents: IndexMap::from([(format!("{CLI_INTENT_PREFIX}session.gate"), gate_intent(agents.clone()))]),
        ..DaemonServerOptions::new(&new_id())
    })?;
    let endpoint = AppEndpoint { port: daemon.port().into(), token: cli_token, pid: std::process::id().into() };
    write_cli_endpoint(&join(&[&home, APP_ENDPOINT_FILE]), &endpoint)?;

    let bin = join(&[&home, "bin"]);
    std::fs::create_dir(&bin)?;
    write_executable(&join(&[&bin, "gh"]), "#!/bin/sh\necho \"fake gh: $*\"\nexit 1\n")?;
    let mut spec = person_spec(agent, &resolve(&[&cwd]));
    let path = format!("{bin}:{}", spec.env.get("PATH").map_or("", String::as_str));
    spec.env.extend([("SOGUEM_CLI_APP_HOME".to_owned(), home.clone()), ("PATH".to_owned(), path)]);
    spec.gate_command = Some(cli_gate_command(&format!("'{cli}'")));
    let outcome = GateRun { agents, spec, mode, key: format!("check-{}", time::now_ms()), connect: None }.run().await;
    if let Ok(report) = &outcome {
        println!("{}", json::pretty(report));
    }
    daemon.stop();
    outcome.map(|_| 0)
}
