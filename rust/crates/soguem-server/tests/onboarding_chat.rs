mod support;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use agent_drivers::testing::{CalledTool, FakeAgent, FakeAgentInit, FakeConfigChange, FakeOpenKind, FakeSessionError, TEST_MCP_BASE, call_http_tool, until};
use agent_drivers::{
    AgentConnection, AgentKind, AgentMcpServer, AgentSessionSpec, GateCall, GateHooks, GateKind, McpHttpEndpoints, SessionEvent, SessionUpdate, ToolCallUpdate,
    ToolStatus,
};
use jskit::rt::{self, Deferred, LocalFuture, ready};
use jskit::{Result, err};
use serde_json::{Value, json};
use server_engine::server_agents;
use shared_base::{Locale, scoped_locale};
use shared_protocol::{
    IntegrationSettings, IntegrationSettingsPatch, ONBOARDING_CATALOG_ID, OnboardingChatActionArgs, OnboardingChatAvailability, OnboardingChatItem,
    OnboardingChatStatus, OnboardingChatStreamEvent, OnboardingChatValue, OnboardingStepID, OnboardingStepState, OnboardingSurfaceState, SettingsOption,
    SettingsSuggestArgs, SettingsSuggestValue,
};
use soguem_server::onboarding::chat::{
    ONBOARDING_MCP_SERVER, OnboardingChat, OnboardingChatInit, OnboardingLaunch, OnboardingLaunchOutcome, OnboardingLaunchProblem, secret_like,
};
use soguem_server::onboarding::draft::{DraftSuggestions, OnboardingDraft};
use soguem_server::onboarding::scan::{OnboardingScan, ScannedPart};
use soguem_tools::SESSION_GATE_ENV;
use support::{matches, run, settle};

#[derive(Default)]
struct Suggestions(SettingsSuggestValue);

impl DraftSuggestions for Suggestions {
    fn suggest(&self, _args: SettingsSuggestArgs) -> LocalFuture<Result<SettingsSuggestValue>> {
        ready(Ok(self.0.clone()))
    }
}

fn scan() -> OnboardingScan {
    OnboardingScan {
        claude: Some("/bin/claude".into()),
        agy: None,
        soguem_repo: "/repo/soguem".into(),
        machine: vec![ScannedPart { label: "baguette".into(), ok: true, detail: "/opt/homebrew/bin/baguette".into() }],
    }
}

struct Launched {
    agent: Rc<FakeAgent>,
    spec: AgentSessionSpec,
    open: Rc<RefCell<VecDeque<Deferred<Result<String>>>>>,
    started_by: Rc<RefCell<String>>,
}

#[derive(Default)]
struct Options {
    agent: FakeAgentInit,
    missing: bool,
    model: Option<&'static str>,
    observe: Option<Rc<dyn Fn(&SessionEvent)>>,
    run_with: Option<AgentKind>,
    installed: Option<&'static [AgentKind]>,
}

struct Setup {
    chat: Rc<OnboardingChat>,
    draft: Rc<OnboardingDraft>,
    launched: Rc<RefCell<Vec<Rc<Launched>>>>,
    published: Rc<RefCell<Vec<OnboardingChatValue>>>,
    streamed: Rc<RefCell<Vec<OnboardingChatStreamEvent>>>,
}

fn launch_fake(init: &FakeAgentInit, spec: &AgentSessionSpec) -> Launched {
    let agent = FakeAgent::new(FakeAgentInit { spec: Some(spec.clone()), ..init.clone() });
    let open: Rc<RefCell<VecDeque<Deferred<Result<String>>>>> = Rc::default();
    let turns = open.clone();
    agent.set_script(move |_, _| {
        let turn: Deferred<Result<String>> = Deferred::new();
        turns.borrow_mut().push_back(turn.clone());
        async move { turn.wait().await.map(Some) }
    });
    let started_by: Rc<RefCell<String>> = Rc::default();
    let seen = started_by.clone();
    agent.on_start.replace(Some(Rc::new(move || {
        let stack = std::backtrace::Backtrace::force_capture().to_string();
        let mut frames = stack.lines().filter(|line| !line.trim_start().starts_with("at ")).skip_while(|line| !line.contains("FakeAgent"));
        seen.replace(frames.find(|line| !line.contains("FakeAgent")).unwrap_or_default().trim().to_owned());
        Ok(())
    })));
    Launched { agent, spec: spec.clone(), open, started_by }
}

fn setup(options: Options) -> Setup {
    McpHttpEndpoints::shared().configure(|| Some(TEST_MCP_BASE.to_owned()));
    let Options { agent, missing, model, observe, run_with, installed } = options;
    let launched: Rc<RefCell<Vec<Rc<Launched>>>> = Rc::default();
    let published: Rc<RefCell<Vec<OnboardingChatValue>>> = Rc::default();
    let streamed: Rc<RefCell<Vec<OnboardingChatStreamEvent>>> = Rc::default();
    let own: Rc<RefCell<Option<Rc<OnboardingChat>>>> = Rc::default();
    let owner = own.clone();
    let draft = OnboardingDraft::new(
        IntegrationSettings { modules: Vec::new(), soguem_repo_path: "/repo/soguem".into(), ..Default::default() },
        Rc::new(Suggestions::default()),
        move |_| {
            let chat = owner.borrow().clone();
            if let Some(chat) = chat {
                chat.refresh();
            }
        },
        Some(Rc::new(|_| true)),
    );
    let (entries, values, events) = (launched.clone(), published.clone(), streamed.clone());
    let chat = OnboardingChat::new(OnboardingChatInit {
        draft: draft.clone(),
        scan: Rc::new(|| ready(Ok(scan()))),
        readiness: Rc::new(Vec::new),
        launch: Rc::new(move |agent| {
            ready(Ok(if missing || installed.is_some_and(|installed| !installed.contains(&agent)) {
                OnboardingLaunchOutcome::Problem(OnboardingLaunchProblem { problem: format!("{agent} 를 찾지 못했습니다."), missing: true })
            } else {
                OnboardingLaunchOutcome::Launch(OnboardingLaunch {
                    executable: format!("/bin/{agent}"),
                    environment: [("PATH".to_owned(), "/bin".to_owned())].into_iter().collect(),
                })
            }))
        }),
        publish: Rc::new(move |value| values.borrow_mut().push(value)),
        emit: Rc::new(move |value| events.borrow_mut().push(value)),
        connection: Some(Rc::new(move |spec| {
            let entry = Rc::new(launch_fake(&agent, spec));
            entries.borrow_mut().push(entry.clone());
            entry.agent.clone()
        })),
        agent: run_with,
        observe,
        model: model.map(str::to_owned),
        now: Some(Rc::new(|| 1_794_279_600_123)),
    });
    own.replace(Some(chat.clone()));
    Setup { chat, draft, launched, published, streamed }
}

impl Setup {
    fn session(&self) -> Rc<Launched> {
        self.launched.borrow().last().unwrap().clone()
    }

    fn agent(&self) -> Rc<FakeAgent> {
        self.session().agent.clone()
    }

    fn last(&self) -> OnboardingChatValue {
        self.published.borrow().last().unwrap().clone()
    }

    fn last_item(&self) -> OnboardingChatItem {
        self.last().items.last().unwrap().clone()
    }

    fn turns(&self) -> Vec<String> {
        self.agent().prompts.borrow().iter().map(|prompt| prompt.text.clone()).collect()
    }

    fn last_turn(&self) -> String {
        self.turns().last().unwrap().clone()
    }

    fn server(&self) -> Option<AgentMcpServer> {
        self.session().spec.mcp_servers.iter().find(|entry| entry.name == ONBOARDING_MCP_SERVER).cloned()
    }

    async fn render(&self, messages: Value) -> CalledTool {
        call_http_tool(self.server().as_ref(), "render", json!({ "messages": messages }), None).await.unwrap()
    }

    async fn turn(&self) -> Deferred<Result<String>> {
        let session = self.session();
        until(|| !session.open.borrow().is_empty()).await.unwrap();
        session.open.borrow_mut().pop_front().unwrap()
    }

    async fn finish_with(&self, stop: &str) {
        self.turn().await.resolve(Ok(stop.to_owned()));
        settle().await;
    }

    async fn finish(&self) {
        self.finish_with("end_turn").await;
    }

    async fn fail_turn(&self, message: &str) {
        self.turn().await.resolve(Err(err!("{message}")));
        settle().await;
    }

    fn say(&self, text: &str) {
        let agent = self.agent();
        agent.say(&agent.session_id(), text);
    }

    fn act(&self, surface_id: &str, data_model: Value) -> Result<()> {
        self.chat.action(&OnboardingChatActionArgs { surface_id: surface_id.into(), component_id: "next".into(), data_model })
    }

    fn outline(&self) -> Vec<String> {
        self.last()
            .items
            .iter()
            .map(|item| match item {
                OnboardingChatItem::Agent { text, .. } => text.clone(),
                other => json!(other)["kind"].as_str().unwrap().to_owned(),
            })
            .collect()
    }

    fn surfaces(&self) -> Vec<OnboardingSurfaceState> {
        self.last()
            .items
            .iter()
            .filter_map(|item| match item {
                OnboardingChatItem::Surface { state, .. } => Some(*state),
                _ => None,
            })
            .collect()
    }
}

async fn opened(options: Options) -> Setup {
    let out = setup(options);
    out.chat.check_availability().await.unwrap();
    out.chat.start().wait().await.unwrap();
    settle().await;
    out
}

fn failing(code: i64, message: &str) -> FakeAgentInit {
    FakeAgentInit { new_session_error: Some(FakeSessionError { code, message: message.into() }), ..Default::default() }
}

fn ready_with(agent: &str, account: &str) -> OnboardingChatAvailability {
    OnboardingChatAvailability::Ready { account: account.into(), agent: Some(agent.into()) }
}

fn unavailable(reason: &str) -> OnboardingChatAvailability {
    OnboardingChatAvailability::Unavailable { reason: reason.into() }
}

fn bash() -> GateCall {
    GateCall { tool_name: "Bash".into(), input: json!({ "command": "ls" }).as_object().unwrap().clone().into_iter().collect(), cwd: None, mode: None }
}

fn denies_bash(spec: &AgentSessionSpec) -> bool {
    spec.gate.as_ref().and_then(|gate| gate(&bash())).is_some_and(|decision| decision.kind == GateKind::Deny)
}

fn work_surface_as(surface_id: &str) -> Value {
    json!([
        { "createSurface": { "surfaceId": surface_id, "catalogId": ONBOARDING_CATALOG_ID } },
        { "updateComponents": { "surfaceId": surface_id, "components": [
            { "id": "root", "component": "Column", "children": ["pick", "next"] },
            { "id": "pick", "component": "ChoicePicker", "selection": "multiple", "value": { "path": "/work" }, "options": [{ "value": "review", "label": "코드·PR 리뷰" }] },
            { "id": "next", "component": "Button", "label": "다음", "action": { "event": { "name": "answer", "context": { "work": { "path": "/work" } } } } },
        ] } },
    ])
}

fn work_surface() -> Value {
    work_surface_as("work")
}

fn module_surface() -> Value {
    json!([
        { "createSurface": { "surfaceId": "modules", "catalogId": ONBOARDING_CATALOG_ID } },
        { "updateDataModel": { "surfaceId": "modules", "path": "/modules", "value": ["sessions", "calendar"] } },
        { "updateComponents": { "surfaceId": "modules", "components": [
            { "id": "root", "component": "Column", "children": ["picker", "ics", "next"] },
            { "id": "picker", "component": "ModulePicker", "value": { "path": "/modules" }, "reasons": { "calendar": "ICS 주소를 받아 두었음" } },
            { "id": "ics", "component": "SecretField", "field": "calendarICSURL", "value": { "path": "/ics" } },
            { "id": "next", "component": "Button", "label": "이대로 갑니다",
              "action": { "event": { "name": "modules_done", "context": { "modules": { "path": "/modules" }, "ics": { "path": "/ics" } } } } },
        ] } },
    ])
}

#[test]
fn 모델_턴_없이_세션_하나를_열어_보고_닫는다_사람의_설정_내장_도구는_싣지_않는다() {
    run(async {
        let out = setup(Options::default());
        out.chat.check_availability().await.unwrap();
        assert_eq!(out.last().availability, ready_with("Claude Code", "로그인됨"));
        let probe = out.launched.borrow()[0].clone();
        assert!(probe.agent.prompts.borrow().is_empty());
        assert_eq!(probe.agent.opens.borrow().iter().map(|entry| entry.kind).collect::<Vec<_>>(), [FakeOpenKind::New]);
        assert!(probe.spec.isolated && probe.spec.no_builtin_tools);
        assert_eq!(*probe.agent.calls.borrow(), ["open", "close"]);
        until(|| !probe.agent.is_running()).await.unwrap();
    });
}

#[test]
fn 로그인_표시는_낼_때의_언어로_쓴다_확인한_뒤_첫_설정에서_언어를_바꿔도_앞_언어로_남지_않는다() {
    run(async {
        let out = setup(Options::default());
        out.chat.check_availability().await.unwrap();
        assert_eq!(out.last().availability, ready_with("Claude Code", "로그인됨"));
        let english = scoped_locale(Locale::En);
        out.chat.refresh();
        assert_eq!(out.last().availability, ready_with("Claude Code", "Signed in"));
        drop(english);
    });
}

#[test]
fn 로그인이_없거나_에이전트가_하나도_없으면_까닭을_낸다() {
    run(async {
        let out = setup(Options { agent: failing(-32000, "Authentication required"), ..Default::default() });
        out.chat.check_availability().await.unwrap();
        let OnboardingChatAvailability::Unavailable { reason } = out.last().availability else { panic!("쓸 수 없어야 한다") };
        assert!(reason.contains("로그인"));
        let missing = setup(Options { missing: true, ..Default::default() });
        missing.chat.check_availability().await.unwrap();
        assert_eq!(
            missing.last().availability,
            unavailable("Claude Code 나 Antigravity 를 찾지 못했습니다. 하나를 설치하고 로그인하면 대화로 설정할 수 있습니다.")
        );
        assert!(missing.launched.borrow().is_empty());
        let refused = missing.chat.start().wait().await.unwrap_err();
        assert!(refused.message().contains("양식"), "{refused}");
    });
}

#[test]
fn 다른_오류면_띄우지_못한_까닭을_낸다_깔려_있는_에이전트의_까닭만() {
    run(async {
        let out = setup(Options { agent: failing(-32603, "boom"), installed: Some(&[AgentKind::Claude]), ..Default::default() });
        out.chat.check_availability().await.unwrap();
        assert_eq!(out.last().availability, unavailable("Claude Code 를 띄우지 못했습니다: boom"));
        let both = setup(Options { agent: failing(-32603, "boom"), ..Default::default() });
        both.chat.check_availability().await.unwrap();
        assert_eq!(both.last().availability, unavailable("Claude Code 를 띄우지 못했습니다: boom Antigravity 를 띄우지 못했습니다: boom"));
    });
}

#[test]
fn 로그인돼_있는_첫_에이전트가_대화를_돌린다_앞의_에이전트가_없으면_다음_것이다() {
    run(async {
        let out = setup(Options { installed: Some(&[AgentKind::Agy]), ..Default::default() });
        out.chat.check_availability().await.unwrap();
        assert_eq!(out.last().availability, ready_with("Antigravity", "로그인됨"));
        out.chat.start().wait().await.unwrap();
        settle().await;
        let session = out.session();
        let spec = &session.spec;
        assert_eq!((spec.agent, spec.executable.as_str()), (AgentKind::Agy, "/bin/agy"));
        assert!(spec.isolated && spec.no_builtin_tools && !spec.thinking_off);
        assert!(spec.gate_command.is_some());
        assert!(denies_bash(spec));
        out.say("무엇을 하시는지 여쭙니다");
        out.finish().await;
        assert_eq!(out.outline(), ["무엇을 하시는지 여쭙니다"]);
    });
}

#[test]
fn 둘_다_있으면_앞의_에이전트다_뒤의_것은_열어_보지_않는다() {
    run(async {
        let out = setup(Options::default());
        out.chat.check_availability().await.unwrap();
        assert_eq!(out.launched.borrow().iter().map(|entry| entry.spec.agent).collect::<Vec<_>>(), [AgentKind::Claude]);
        out.chat.start().wait().await.unwrap();
        settle().await;
        let session = out.session();
        let spec = &session.spec;
        assert_eq!(spec.agent, AgentKind::Claude);
        assert!(spec.isolated && spec.no_builtin_tools && spec.thinking_off);
    });
}

#[test]
fn 하나로_못_박으면_그_에이전트만_본다() {
    run(async {
        let out = setup(Options { run_with: Some(AgentKind::Agy), installed: Some(&[AgentKind::Claude]), ..Default::default() });
        out.chat.check_availability().await.unwrap();
        assert_eq!(out.last().availability, unavailable("agy 를 찾지 못했습니다."));
        assert!(out.launched.borrow().is_empty());
        let refused = out.chat.start().wait().await.unwrap_err();
        assert!(refused.message().contains("대화로 설정할 수 없습니다"), "{refused}");
    });
}

#[test]
fn 온보딩의_두_기동도_세션의_코어가_띄운다_연결을_띄운_자리가_그_한_곳이다() {
    run(async {
        let out = opened(Options::default()).await;
        assert_eq!(out.launched.borrow().len(), 2);
        for entry in out.launched.borrow().iter() {
            let started_by = entry.started_by.borrow();
            assert!(started_by.contains("agent_session::agent_session::AgentSession") && started_by.ends_with("::launch"), "{started_by}");
        }
    });
}

#[test]
fn 사람의_설정을_싣지_않고_첫_턴에_이_맥의_점검을_싣는다() {
    run(async {
        let out = opened(Options::default()).await;
        let session = out.session();
        let spec = &session.spec;
        assert_eq!(spec.agent, AgentKind::Claude);
        assert!(spec.isolated && spec.no_builtin_tools && spec.thinking_off);
        assert_eq!(spec.env.get("ENABLE_CLAUDEAI_MCP_SERVERS").map(String::as_str), Some("false"));
        assert!(spec.system_prompt_append.as_deref().unwrap().contains(ONBOARDING_CATALOG_ID));
        assert_eq!(spec.mcp_servers.len(), 1);
        let server = json!(spec.mcp_servers[0]);
        assert_eq!(server["name"], ONBOARDING_MCP_SERVER);
        assert!(server["url"].as_str().unwrap().contains(TEST_MCP_BASE));
        assert!(server["headers"].is_array());
        assert!(denies_bash(spec));
        assert!(out.turns()[0].contains("/opt/homebrew/bin/baguette"));

        let agent = out.agent();
        let ask = |name: &str| {
            let options = json!([{ "optionId": "ok", "name": "Allow", "kind": "allow_once" }, { "optionId": "no", "name": "Reject", "kind": "reject_once" }]);
            let params = json!({ "sessionId": agent.session_id(), "toolCall": { "toolCallId": name, "name": name, "rawInput": {} }, "options": options });
            agent.request("session/request_permission", params, None)
        };
        let selected = |option: &str| json!({ "outcome": { "outcome": "selected", "optionId": option } });
        assert_eq!(ask("mcp__onboarding__render").await.unwrap(), selected("ok"));
        assert_eq!(ask("mcp_onboarding_inspect").await.unwrap(), selected("ok"));
        assert_eq!(ask("Bash").await.unwrap(), selected("no"));
        let key = spec.env.get(SESSION_GATE_ENV).unwrap();
        let claude = server_agents(None).get(AgentKind::Claude).unwrap();
        let answer = |payload: Value| GateHooks::shared().answer(key, claude.gate(), &payload);
        let denied = answer(json!({ "tool_name": "Bash", "tool_input": { "command": "ls" } }));
        assert_eq!(denied["hookSpecificOutput"]["permissionDecision"], "deny");
        assert_eq!(answer(json!({ "tool_name": "mcp__onboarding__render", "tool_input": {} })), json!({}));
    });
}

#[test]
fn 모델은_sonnet_이_아니면_고른_모델로_바꾼다() {
    run(async {
        assert!(opened(Options::default()).await.agent().config_changes.borrow().is_empty());
        let other = opened(Options { model: Some("haiku"), ..Default::default() }).await;
        assert_eq!(*other.agent().config_changes.borrow(), [FakeConfigChange { config_id: "model".into(), value: "haiku".into() }]);
    });
}

#[test]
fn 이_맥_다시_보기는_초안과_남은_것을_돌려준다() {
    run(async {
        let out = opened(Options::default()).await;
        let inspected = call_http_tool(out.server().as_ref(), "inspect", json!({}), None).await.unwrap();
        assert!(!inspected.is_error);
        let seen: Value = serde_json::from_str(&inspected.text).unwrap();
        assert_eq!(seen["scan"]["soguemRepo"], "/repo/soguem");
        assert!(seen["remaining"].is_array());
    });
}

#[test]
fn 받은_화면만_항목이_되고_틀린_화면은_고칠_말을_돌려준다() {
    run(async {
        let out = opened(Options::default()).await;
        let bad = out.render(json!([{ "createSurface": { "surfaceId": "x", "catalogId": "other" } }])).await;
        assert!(bad.is_error);
        assert!(bad.text.contains(&format!("catalogId 는 \"{ONBOARDING_CATALOG_ID}\"")), "{}", bad.text);
        assert!(out.surfaces().is_empty());
        let good = out.render(work_surface()).await;
        assert!(!good.is_error, "{}", good.text);
        matches(out.last_item(), json!({ "kind": "surface", "state": "open" }));
        assert_eq!(out.last().status, OnboardingChatStatus::Thinking);
    });
}

#[test]
fn 새_화면이_열리면_답하지_않은_앞_화면은_닫힌다() {
    run(async {
        let out = opened(Options::default()).await;
        out.render(work_surface_as("one")).await;
        out.render(work_surface_as("two")).await;
        assert_eq!(out.surfaces(), [OnboardingSurfaceState::Closed, OnboardingSurfaceState::Open]);
    });
}

#[test]
fn 단추를_눌러야_초안이_바뀌고_비밀은_에이전트에게_가지_않는다() {
    run(async {
        let out = opened(Options::default()).await;
        out.render(module_surface()).await;
        out.finish().await;
        assert_eq!(out.draft.draft().modules, ["sessions", "meetings", "wiki"]);
        let ics = "https://calendar.google.com/calendar/ical/me/private-abc123/basic.ics";
        out.act("modules", json!({ "modules": ["sessions", "calendar"], "ics": ics })).unwrap();
        settle().await;
        assert_eq!(out.draft.draft().modules, ["sessions", "calendar"]);
        assert_eq!(out.draft.draft().calendar_ics_url, ics);
        assert_eq!(out.surfaces()[0], OnboardingSurfaceState::Answered);
        matches(out.last_item(), json!({ "kind": "action", "label": "이대로 갑니다" }));
        let turn = out.last_turn();
        assert!(turn.contains("\"name\":\"modules_done\""));
        assert!(turn.contains("켤 기능: 세션, 캘린더"));
        assert!(!turn.contains("private-abc123"));
        let refused = out.act("modules", json!({})).unwrap_err();
        assert!(refused.message().contains("이미 답했거나"), "{refused}");
    });
}

#[test]
fn 답한_화면은_고치지_못한다() {
    run(async {
        let out = opened(Options::default()).await;
        out.render(work_surface()).await;
        out.finish().await;
        out.act("work", json!({ "work": ["review"] })).unwrap();
        let result = out.render(json!([{ "updateDataModel": { "surfaceId": "work", "path": "/work", "value": [] } }])).await;
        assert!(result.is_error);
        assert!(result.text.contains("이미 답했거나 닫혔습니다"), "{}", result.text);
    });
}

#[test]
fn 화면_뒤에_쓴_말은_그_턴의_화면_앞에_서고_앞의_말에_이어진다() {
    run(async {
        let out = opened(Options::default()).await;
        out.say("먼저 하는 일을 골라 주십시오.");
        settle().await;
        out.render(work_surface()).await;
        out.say("\n\n고른 뒤 [다음]을 눌러 주십시오.");
        out.finish().await;
        assert_eq!(out.outline(), ["먼저 하는 일을 골라 주십시오.\n\n고른 뒤 [다음]을 눌러 주십시오.", "surface"]);
    });
}

#[test]
fn 도구_호출을_사이에_둔_두_말은_문단을_나눠_잇는다_앞_말의_마침표에_뒤_말이_붙지_않는다() {
    run(async {
        let out = opened(Options::default()).await;
        out.say("먼저 하는 일을 골라 주십시오.");
        settle().await;
        let update = ToolCallUpdate {
            tool_call_id: "r1".into(),
            name: Some("mcp__onboarding__render".into()),
            status: Some(ToolStatus::InProgress),
            raw_input: Some(json!({})),
            ..Default::default()
        };
        out.agent().emit(SessionUpdate::ToolCall { update: Box::new(update), created: true });
        out.render(work_surface()).await;
        out.say("고른 뒤 [다음]을 눌러 주십시오.");
        out.finish().await;
        assert_eq!(out.outline(), ["먼저 하는 일을 골라 주십시오.\n\n고른 뒤 [다음]을 눌러 주십시오.", "surface"]);
    });
}

#[test]
fn 도는_턴_사이에_누른_단추는_줄을_섰다가_턴이_끝나면_간다() {
    run(async {
        let out = opened(Options::default()).await;
        out.render(work_surface()).await;
        out.act("work", json!({ "work": ["review"] })).unwrap();
        settle().await;
        assert_eq!(out.turns().len(), 1);
        out.finish().await;
        assert_eq!(out.turns().len(), 2);
        assert!(out.turns()[1].contains("\"name\":\"answer\""));
        assert_eq!(out.last().status, OnboardingChatStatus::Thinking);
        out.finish().await;
        assert_eq!(out.last().status, OnboardingChatStatus::Waiting);
    });
}

#[test]
fn 토큰처럼_생긴_글은_보내지_않는다() {
    run(async {
        let out = opened(Options::default()).await;
        out.finish().await;
        assert!(secret_like("ATATT3xFfGF0aaaaaaaaaaaaaaaaaaaaaaaaaaaa"));
        let refused = out.chat.send("토큰은 ATATT3xFfGF0aaaaaaaaaaaaaaaaaaaaaaaaaaaa 입니다").unwrap_err();
        assert!(refused.message().contains("보내지 않습니다"), "{refused}");
        out.chat.send("회의록 정리를 주로 합니다").unwrap();
        settle().await;
        assert_eq!(out.last_turn(), "회의록 정리를 주로 합니다");
        matches(out.last_item(), json!({ "kind": "human", "text": "회의록 정리를 주로 합니다" }));
        assert_eq!(out.last().status, OnboardingChatStatus::Thinking);
    });
}

#[test]
fn 흘러오는_글과_화면을_사건으로_보내고_다_오면_거둔다() {
    run(async {
        let out = opened(Options::default()).await;
        let agent = out.agent();
        out.say("무슨 일을");
        let mut partial = work_surface();
        partial[1]["updateComponents"]["components"].as_array_mut().unwrap().truncate(2);
        agent.update(
            &agent.session_id(),
            json!({ "sessionUpdate": "tool_call", "toolCallId": "t1", "name": "mcp__onboarding__render", "status": "pending", "rawInput": { "messages": partial } }),
        );
        rt::sleep(80).await;
        let preview = out.streamed.borrow().last().unwrap().clone();
        assert_eq!(preview.text.unwrap().text, "무슨 일을");
        let surface = preview.surface.unwrap();
        assert_eq!(surface.id, "t1");
        assert!(surface.surface.components.contains_key("pick"));
        assert!(!surface.surface.components.contains_key("next"));
        out.say(" 하십니까?");
        out.finish().await;
        matches(out.last_item(), json!({ "kind": "agent", "text": "무슨 일을 하십니까?" }));
        assert_eq!(*out.streamed.borrow().last().unwrap(), OnboardingChatStreamEvent::default());
        assert_eq!(out.last().status, OnboardingChatStatus::Waiting);
    });
}

#[test]
fn 거절로_끝난_턴은_실패다() {
    run(async {
        let out = opened(Options::default()).await;
        out.finish_with("refusal").await;
        matches(out.last(), json!({ "status": "failed", "failure": "응답하지 못했습니다." }));
    });
}

#[test]
fn 실패하면_까닭을_남기고_다시_열면_새_대화다() {
    run(async {
        let out = opened(Options::default()).await;
        out.render(work_surface()).await;
        out.fail_turn("API 오류").await;
        matches(out.last(), json!({ "status": "failed", "failure": "API 오류" }));
        let refused = out.chat.send("다시").unwrap_err();
        assert!(refused.message().contains("다시 시도"), "{refused}");
        let first = out.session();
        out.chat.start().wait().await.unwrap();
        assert_eq!(out.launched.borrow().len(), 3);
        until(|| !first.agent.is_running()).await.unwrap();
        matches(out.last_item(), json!({ "kind": "notice", "text": "대화를 새로 엽니다." }));
        matches(&out.last().items[0], json!({ "kind": "surface", "state": "closed" }));
        assert!(!out.render(work_surface()).await.is_error);
        let closed = call_http_tool(first.spec.mcp_servers.first(), "inspect", json!({}), None).await;
        assert!(closed.unwrap_err().message().contains("오류"));
    });
}

#[test]
fn 에이전트가_나가면_실패로_남는다() {
    run(async {
        let out = opened(Options::default()).await;
        out.agent().exit(1, "fatal: 끊겼습니다");
        until(|| out.last().status == OnboardingChatStatus::Failed).await.unwrap();
        assert_eq!(out.last().failure.as_deref(), Some("대화가 끝났습니다: fatal: 끊겼습니다"));
    });
}

#[test]
fn 겹쳐_열어도_대화는_하나다_환영_화면이_미리_열고_대화_화면이_또_부른다() {
    run(async {
        let out = setup(Options::default());
        out.chat.check_availability().await.unwrap();
        let (first, second) = (out.chat.start(), out.chat.start());
        first.wait().await.unwrap();
        second.wait().await.unwrap();
        out.chat.start().wait().await.unwrap();
        assert_eq!(out.launched.borrow().len(), 2);
    });
}

#[test]
fn 첫_턴과_단추_턴_끝에_남은_것을_싣는다() {
    run(async {
        let out = opened(Options::default()).await;
        let kickoff = out.turns()[0].clone();
        assert!(kickoff.contains("남은 것\n- 칸 claudeExecutable(claude 경로 · 쓰는 기능 세션·미팅 · PathField): claude — 이름만 적으면"), "{kickoff}");
        assert!(kickoff.contains("- 칸 vaultPath(vault 폴더 · 쓰는 기능 위키 · PathField): 비워 두면 /repo/soguem/llm-wiki 를 씁니다"));
        out.render(module_surface()).await;
        out.finish().await;
        out.act("modules", json!({ "modules": ["sessions", "calendar"] })).unwrap();
        settle().await;
        let turn = out.last_turn();
        assert!(turn.contains("- 칸 calendarICSURL(캘린더 ICS 주소 · 쓰는 기능 캘린더 · SecretField): 비어 있음"), "{turn}");
        assert!(!turn.contains("- 칸 vaultPath"));
    });
}

#[test]
fn 에이전트가_미리_채우지_않은_칸은_지금_초안의_값으로_채운다_비밀_칸은_비운다() {
    run(async {
        let out = opened(Options::default()).await;
        let mut bare = module_surface();
        bare.as_array_mut().unwrap().retain(|message| message.get("updateDataModel").is_none());
        assert!(!out.render(bare).await.is_error);
        let OnboardingChatItem::Surface { surface, .. } = out.last_item() else { panic!("화면이어야 한다") };
        assert_eq!(surface.data_model, json!({ "modules": ["sessions", "meetings", "wiki"] }));
        let edited = json!([{ "updateDataModel": { "surfaceId": "modules", "path": "/modules", "value": ["sessions"] } }]);
        assert!(!out.render(edited).await.is_error);
    });
}

#[test]
fn 단계는_마지막_화면이_정한다() {
    run(async {
        let out = opened(Options::default()).await;
        let current = out.last().progress.steps.into_iter().find(|step| step.state == OnboardingStepState::Current);
        assert_eq!(current.map(|step| step.id), Some(OnboardingStepID::Work));
        out.render(work_surface()).await;
        out.render(module_surface()).await;
        assert_eq!(
            out.last().progress.steps.iter().map(|step| step.state).collect::<Vec<_>>(),
            [OnboardingStepState::Done, OnboardingStepState::Done, OnboardingStepState::Current, OnboardingStepState::Todo, OnboardingStepState::Todo,]
        );
    });
}

#[test]
fn 멈추기는_도는_턴을_끊는다() {
    run(async {
        let out = opened(Options::default()).await;
        out.chat.stop();
        settle().await;
        assert_eq!(out.agent().cancelled.get(), 1);
    });
}

#[test]
fn 곁에서_듣는_쪽은_세션의_사건을_그대로_받는다_평가가_연결을_따로_짓지_않고_갱신과_턴의_끝을_센다() {
    run(async {
        let (seen, turns): (Rc<RefCell<Vec<String>>>, Rc<Cell<usize>>) = Default::default();
        let (texts, ended) = (seen.clone(), turns.clone());
        let observe: Rc<dyn Fn(&SessionEvent)> = Rc::new(move |event| match event {
            SessionEvent::Update { update: SessionUpdate::AgentText { text, .. } } => texts.borrow_mut().push(text.clone()),
            SessionEvent::TurnEnded { .. } => ended.set(ended.get() + 1),
            _ => {}
        });
        let out = opened(Options { observe: Some(observe), ..Default::default() }).await;
        out.say("무엇을 하시는지 여쭙니다");
        out.finish().await;
        assert_eq!(*seen.borrow(), ["무엇을 하시는지 여쭙니다"]);
        assert_eq!(turns.get(), 1);
        assert_eq!(out.outline(), ["무엇을 하시는지 여쭙니다"]);
    });
}

#[test]
fn 권하는_값은_빈_칸에_한_번만_채운다() {
    run(async {
        let recommended = SettingsOption { value: "/Users/dev/.local/bin/claude".into(), recommended: Some(true), ..Default::default() };
        let suggestions = Suggestions(SettingsSuggestValue { claude_executable: vec![recommended], ..Default::default() });
        let detected = IntegrationSettings { claude_executable: "claude".into(), ..Default::default() };
        let draft = OnboardingDraft::new(detected, Rc::new(suggestions), |_| {}, None);
        draft.start().wait().await;
        assert_eq!(draft.draft().claude_executable, "/Users/dev/.local/bin/claude");
        draft.patch(IntegrationSettingsPatch { claude_executable: Some(String::new()), ..Default::default() }).unwrap();
        settle().await;
        assert_eq!(draft.draft().claude_executable, "");
    });
}

#[test]
fn 초안은_모르는_값을_기본값으로_되돌리고_자료형이_다르면_거절한다() {
    run(async {
        let draft = OnboardingDraft::new(IntegrationSettings::default(), Rc::new(Suggestions::default()), |_| {}, None);
        let patch = |fields: Value| draft.patch_fields(fields.as_object().unwrap());
        patch(json!({ "id": "other", "locale": "fr", "theme": { "mode": "pink" }, "modules": ["wiki", "nope"], "nope": 1 })).unwrap();
        let before = draft.draft();
        assert_eq!(before, IntegrationSettings { modules: vec!["wiki".into()], ..Default::default() });
        patch(json!({ "claudeExecutable": 3 })).unwrap_err();
        assert_eq!(draft.draft(), before);
    });
}
