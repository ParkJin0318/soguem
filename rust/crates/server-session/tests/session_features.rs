mod live;
mod workspace;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use agent_drivers::testing::{FakeAgent, FakeAgentInit, FakeConfigError, FakeMcpAction};
use agent_drivers::{
    AgentErrorCode, AgentRunRequest, AgentRunResult, AgentRunner, BackgroundTaskState, BackgroundTaskUpdate, ForkPoint, McpAction, McpServerState, McpSignIn,
    NO_SESSION_ABILITIES, PermissionDecision, PromptOrigin, ReloadOutcome, SessionAbilities, SessionClose, SessionServerSwitch, TaskOutput,
};
use jskit::Result;
use jskit::rt::{self, LocalFuture};
use live::{
    able, agent_error, answers, booted, controller, controller_with, fake, first_call, has, idle, kind, noticed, permission, refused, resume, unsupported,
    until, update, user_texts,
};
use serde_json::{Value, json};
use server_session::{
    Branch, BranchPlan, CarriedConversation, CarrySpan, CliOutput, Fidelity, FidelityContext, LiveSessionController, McpReach, McpSignInWatch, SessionFeature,
    TASK_OUTPUT_TAIL, branch_carry, branch_plan, feature_emulation, feature_fidelity, human_turn_point,
};
use shared_session::{ConversationContent, ConversationItem, NoticeKind, ToolCallState, new_conversation_item};
use workspace::{Folder, run};

#[derive(Default)]
struct FakeRunner {
    requests: RefCell<Vec<AgentRunRequest>>,
    failure: Option<String>,
}

impl AgentRunner for FakeRunner {
    fn run(&self, request: AgentRunRequest) -> LocalFuture<Result<AgentRunResult>> {
        self.requests.borrow_mut().push(request);
        let text = if self.failure.is_some() { String::new() } else { "런의 답".to_owned() };
        rt::ready(Ok(AgentRunResult { text, failure: self.failure.clone(), ..Default::default() }))
    }
}

fn user(id: &str, text: &str) -> ConversationItem {
    new_conversation_item(id, ConversationContent::User { text: text.into() })
}

fn assistant(id: &str, text: &str) -> ConversationItem {
    new_conversation_item(id, ConversationContent::Assistant { text: text.into(), is_streaming: false })
}

fn carried(item: ConversationItem) -> Rc<ConversationItem> {
    Rc::new(ConversationItem { carried: Some(true), ..item })
}

fn handed(plan: &BranchPlan) -> &str {
    let BranchPlan::Handoff { handoff } = plan else { panic!("글로 넘기는 갈래가 아닙니다") };
    &handoff.prompt
}

fn ids(items: &[Rc<ConversationItem>]) -> Vec<&str> {
    items.iter().map(|item| item.id.as_str()).collect()
}

#[test]
fn 연결이_알린_능력은_native_대체_길이_있으면_emulated_어느_길도_없으면_unavailable_이다() {
    let context = |abilities: SessionAbilities| FidelityContext { running: true, abilities, runner: false, cli: false };
    let none = || context(NO_SESSION_ABILITIES);
    let asking = context(SessionAbilities { side_question: true, ..Default::default() });
    assert_eq!(feature_fidelity(SessionFeature::SideQuestion, &asking), Fidelity::Native);
    assert_eq!(feature_fidelity(SessionFeature::SideQuestion, &none()), Fidelity::Unavailable);
    assert_eq!(feature_fidelity(SessionFeature::SideQuestion, &FidelityContext { runner: true, ..none() }), Fidelity::Emulated);
    let stopped = FidelityContext { running: false, ..context(SessionAbilities { fork: true, ..Default::default() }) };
    assert_eq!(feature_fidelity(SessionFeature::Branch, &stopped), Fidelity::Emulated);
    assert_eq!(feature_fidelity(SessionFeature::Inspect, &none()), Fidelity::Unavailable);
    assert_eq!(feature_fidelity(SessionFeature::Background, &none()), Fidelity::Unavailable);
    assert_eq!(feature_fidelity(SessionFeature::Mcp, &none()), Fidelity::Unavailable);
    assert_eq!(feature_fidelity(SessionFeature::Mcp, &FidelityContext { cli: true, ..none() }), Fidelity::Emulated);
    let direct: Vec<_> = SessionFeature::ALL.iter().filter(|feature| feature_emulation(**feature).is_none()).collect();
    assert_eq!(direct, [&SessionFeature::Inspect, &SessionFeature::Background]);
}

#[test]
fn 갈래의_길은_빈_세션이나_그_지점이나_앞_대화를_묶은_글이다() {
    run(async {
        assert_eq!(branch_plan(&[], true, None).unwrap(), BranchPlan::Empty);
        let first = ConversationItem { message_id: Some("rec-1".into()), ..user("u1", "첫 질문") };
        let items = [first, assistant("a1", "첫 답"), user("u2", "둘째 질문")].map(Rc::new);
        assert_eq!(branch_plan(&items, true, None).unwrap(), BranchPlan::Native { point: None });
        assert_eq!(branch_plan(&items, true, Some("u2")).unwrap(), BranchPlan::Native { point: Some(ForkPoint::Turn(1)) });
        assert_eq!(branch_plan(&items, true, Some("u1")).unwrap(), BranchPlan::Empty);
        assert!(handed(&branch_plan(&items, false, Some("u2")).unwrap()).contains("첫 질문"));
        refused(branch_plan(&items, true, Some("a1")), "가를 지점");
    });
}

#[test]
fn 넘겨받은_앞_대화는_이_세션의_에이전트_기록이_아니다() {
    run(async {
        let items = [
            carried(ConversationItem { message_id: Some("old-1".into()), ..user("c1", "앞 질문") }),
            carried(assistant("c2", "앞 답")),
            carried(user("c3", "앞 둘째 질문")),
            Rc::new(user("u1", "갈아탄 뒤 첫 질문")),
            Rc::new(assistant("a1", "답")),
            Rc::new(user("u2", "둘째 질문")),
        ];
        let plan = |native: bool, before: Option<&str>| branch_plan(&items, native, before).unwrap();
        let native = plan(true, Some("u2"));
        assert_eq!(native, BranchPlan::Native { point: Some(ForkPoint::Turn(1)) });
        assert_eq!(human_turn_point(&items, "u2"), Some(ForkPoint::Turn(1)));
        for (plan, before) in [(native, Some("u2")), (plan(true, None), None)] {
            let carry = branch_carry(&items, &plan, before);
            assert_eq!((carry.span, ids(&carry.items)), (CarrySpan::Earlier, vec!["c1", "c2", "c3"]));
        }
        let first = plan(true, Some("u1"));
        assert!(handed(&first).contains("앞 둘째 질문"));
        let carry = branch_carry(&items, &first, Some("u1"));
        assert_eq!((carry.span, ids(&carry.items)), (CarrySpan::Earlier, vec!["c1", "c2", "c3"]));
        let earlier = plan(true, Some("c3"));
        assert!(handed(&earlier).contains("앞 질문"));
        assert!(!handed(&earlier).contains("앞 둘째 질문"));
        let carry = branch_carry(&items, &earlier, Some("c3"));
        assert_eq!((carry.span, ids(&carry.items)), (CarrySpan::Part, vec!["c1", "c2"]));
        assert_eq!(human_turn_point(&items, "c1"), None);
        assert_eq!(branch_carry(&items, &plan(false, None), None).span, CarrySpan::All);
        assert_eq!(branch_carry(&items, &plan(false, Some("u2")), Some("u2")).span, CarrySpan::Part);
    });
}

#[test]
fn 곁가지_질문은_그_세션이나_사람_없는_런에_묻고_답만_돌려준다() {
    run(async {
        let native = able(SessionAbilities { side_question: true, ..Default::default() });
        let native_runner = Rc::new(FakeRunner::default());
        let given = native_runner.clone();
        let first = controller_with(&native, |init| init.runner = Some(given));
        booted(&first).await;
        assert_eq!(first.fidelity(SessionFeature::SideQuestion), Fidelity::Native);
        assert_eq!(first.side_question("왜?").await.unwrap(), "곁가지 답");
        assert_eq!(*native.asked.borrow(), ["왜?"]);
        assert!(native_runner.requests.borrow().is_empty());

        let plain = fake();
        answers(&plain, "본 대화의 답");
        let runner = Rc::new(FakeRunner::default());
        let given = runner.clone();
        let second = controller_with(&plain, |init| init.runner = Some(given));
        booted(&second).await;
        second.send("본 대화의 질문", Vec::new(), None, None);
        until(|| idle(&second) && second.snapshot().items.len() >= 2).await;
        assert_eq!(second.fidelity(SessionFeature::SideQuestion), Fidelity::Emulated);
        assert_eq!(second.side_question("왜?").await.unwrap(), "런의 답");
        let request = serde_json::to_value(&runner.requests.borrow()[0]).unwrap();
        let plan = &request["plan"];
        assert_eq!((&plan["agent"], &plan["model"]), (&json!("claude"), &json!("sonnet")));
        assert_eq!([&plan["builtinTools"], &plan["pluginDirs"], &plan["addDirs"]], [&json!([]); 3]);
        let prompt = plan["prompt"].as_str().unwrap();
        assert!(prompt.contains("본 대화의 질문"));
        assert!(prompt.contains("<side-question>"));
        assert_eq!((&request["executable"], &request["cwd"]), (&json!("/bin/claude"), &json!("/tmp/repo")));
        assert_eq!(user_texts(&second), ["본 대화의 질문"]);
        assert!(plain.asked.borrow().is_empty());
    });
}

#[test]
fn 곁가지_런이_실패하면_그_까닭으로_던지고_어느_길도_없으면_받지_못한다고_던진다() {
    run(async {
        let runner = Rc::new(FakeRunner { failure: Some("Not logged in".into()), ..Default::default() });
        let failing = controller_with(&fake(), |init| init.runner = Some(runner));
        booted(&failing).await;
        refused(failing.side_question("왜?").await, "Not logged in");
        let none = controller(&fake());
        booted(&none).await;
        assert_eq!(none.fidelity(SessionFeature::SideQuestion), Fidelity::Unavailable);
        unsupported(none.side_question("왜?").await);
    });
}

fn task(id: &str) -> BackgroundTaskUpdate {
    BackgroundTaskUpdate { id: id.into(), title: Some("bun run dev".into()), state: Some(BackgroundTaskState::Running), ..Default::default() }
}

#[test]
fn 멈추기는_연결이_바로_하고_없으면_에이전트에게_시킨다() {
    run(async {
        let native = able(SessionAbilities { stop_task: true, ..Default::default() });
        let first = controller(&native);
        booted(&first).await;
        native.background_task(task("task-1"));
        until(|| first.snapshot().background.len() == 1).await;
        first.stop_background("task-1");
        until(|| native.stopped_tasks.borrow().len() == 1).await;
        assert_eq!(*native.stopped_tasks.borrow(), ["task-1"]);
        assert!(native.prompts.borrow().is_empty());

        let plain = fake();
        let sends = Rc::new(Cell::new(0));
        let counted = sends.clone();
        let second = controller_with(&plain, |init| init.before_send = Some(Rc::new(move || counted.set(counted.get() + 1))));
        booted(&second).await;
        plain.background_task(task("task-1"));
        until(|| second.snapshot().background.len() == 1).await;
        second.stop_background("task-1");
        until(|| plain.prompts.borrow().len() == 1).await;
        assert!(plain.prompts.borrow()[0].text.contains("Stop the background task you started earlier: `bun run dev` (task id task-1)"));
        assert_eq!(user_texts(&second), ["백그라운드 작업을 멈춰 주십시오 · bun run dev"]);
        assert_eq!(sends.get(), 1);
        second.stop_background("없는 작업");
        assert_eq!(plain.prompts.borrow().len(), 1);
    });
}

#[test]
fn 연결이_그_작업을_모르면_에이전트에게_시키는_길로_넘어간다() {
    run(async {
        let native = able(SessionAbilities { stop_task: true, ..Default::default() });
        native.stop_task_error.replace(Some(agent_error(AgentErrorCode::NotFound, "에이전트가 알린 작업이 아닙니다.")));
        let live = controller(&native);
        booted(&live).await;
        native.background_task(task("tool:call-1"));
        until(|| live.snapshot().background.len() == 1).await;
        live.stop_background("tool:call-1");
        until(|| native.prompts.borrow().len() == 1).await;
        assert!(native.prompts.borrow()[0].text.contains("Stop the background task you started earlier: `bun run dev`."));
    });
}

#[test]
fn 출력_꼬리는_에이전트와_출력_파일과_띄운_호출의_결과_순으로_찾는다() {
    run(async {
        let output = |text: &str, truncated: bool| TaskOutput { text: text.into(), truncated };
        let native = able(SessionAbilities { task_output: true, ..Default::default() });
        native.task_outputs.borrow_mut().insert("task-1".into(), "에이전트가 준 출력".into());
        native.task_output_truncated.set(true);
        let first = controller(&native);
        booted(&first).await;
        native.background_task(task("task-1"));
        until(|| first.snapshot().background.len() == 1).await;
        assert_eq!(first.background_output("task-1").await, output("에이전트가 준 출력", true));

        let folder = Folder::new();
        folder.write("task.log", &format!("{}꼬리", "x".repeat(TASK_OUTPUT_TAIL)));
        let plain = fake();
        plain.set_script(|fake, input| async move {
            fake.update(
                &input.session_id,
                json!({
                    "sessionUpdate": "tool_call", "toolCallId": "call-2", "name": "Bash", "kind": "execute", "status": "completed",
                    "content": [{ "type": "content", "content": { "type": "text", "text": "호출의 결과" } }]
                }),
            );
            Ok(None)
        });
        let second = controller(&plain);
        booted(&second).await;
        second.send("돌려 줘", Vec::new(), None, None);
        until(|| idle(&second) && has(&second, "tool")).await;
        plain.background_task(BackgroundTaskUpdate { output_file: Some(folder.at("task.log")), ..task("task-1") });
        plain.background_task(BackgroundTaskUpdate { title: Some("파일 없는 작업".into()), tool_use_id: Some("call-2".into()), ..task("task-2") });
        until(|| second.snapshot().background.len() == 2).await;
        let tail = second.background_output("task-1").await;
        assert!(tail.truncated);
        assert!(tail.text.ends_with("꼬리"));
        assert_eq!(second.background_output("task-2").await, output("호출의 결과", false));
        assert_eq!(second.background_output("없는 작업").await, output("", false));
    });
}

#[test]
fn 뒤로_보내기는_그_길을_가진_연결만_한다() {
    run(async {
        let native = able(SessionAbilities { background: true, ..Default::default() });
        let first = controller(&native);
        booted(&first).await;
        first.send_to_background(Some("call-1")).await.unwrap();
        first.send_to_background(None).await.unwrap();
        assert_eq!(*native.backgrounded.borrow(), [Some("call-1".to_owned()), None]);
        let second = controller(&fake());
        booted(&second).await;
        assert_eq!(second.fidelity(SessionFeature::Background), Fidelity::Unavailable);
        unsupported(second.send_to_background(Some("call-1")).await);
    });
}

fn asks_bash(agent: &Rc<FakeAgent>) -> LocalFuture<Result<Value>> {
    let call = json!({ "toolCallId": "t1", "name": "Bash", "rawInput": { "command": "rm -rf build" } });
    let options = [("ok", "Allow", "allow_once"), ("no", "Reject", "reject_once")];
    agent.request("session/request_permission", permission("fake-session-1", call, &options), None)
}

fn rejected(feedback: Option<&str>) -> PermissionDecision {
    PermissionDecision::Selected { option_id: "no".into(), feedback: feedback.map(str::to_owned) }
}

#[test]
fn 거부_사유는_답에_싣고_실을_수_없으면_도는_턴에_바로_보낸다() {
    run(async {
        let native = able(SessionAbilities { deny_feedback: true, ..Default::default() });
        let first = controller(&native);
        booted(&first).await;
        let asked = rt::start(asks_bash(&native));
        until(|| first.snapshot().pending.len() == 1).await;
        first.respond(first.snapshot().pending[0].request_id(), rejected(Some("dist 만 지워 주세요")));
        asked.wait().await.unwrap();
        assert_eq!(*native.decisions.borrow(), [rejected(Some("dist 만 지워 주세요"))]);
        assert!(native.prompts.borrow().is_empty());

        let plain = fake();
        let second = controller(&plain);
        booted(&second).await;
        let again = rt::start(asks_bash(&plain));
        until(|| second.snapshot().pending.len() == 1).await;
        second.respond(second.snapshot().pending[0].request_id(), rejected(Some("dist 만 지워 주세요")));
        again.wait().await.unwrap();
        assert_eq!(*plain.decisions.borrow(), [rejected(None)]);
        until(|| plain.prompts.borrow().len() == 1).await;
        assert!(plain.prompts.borrow()[0].text.contains("dist 만 지워 주세요"));
        assert_eq!(user_texts(&second), ["dist 만 지워 주세요"]);
    });
}

async fn turned(agent: &Rc<FakeAgent>, live: &Rc<LiveSessionController>) {
    answers(agent, "답");
    live.send("질문", Vec::new(), None, None);
    until(|| idle(live) && live.snapshot().items.len() >= 2).await;
}

#[test]
fn 갈래는_여는_길이나_앞_대화를_글로_묶은_것이다() {
    run(async {
        let native = FakeAgent::new(FakeAgentInit { fork: true, ..Default::default() });
        let first = controller(&native);
        booted(&first).await;
        turned(&native, &first).await;
        let Branch::Native { open, carried } = first.branch(None).await.unwrap() else { panic!("원본으로 가르지 않았습니다") };
        assert_eq!(open, resume("fork-1"));
        assert_eq!((carried.items.len(), carried.span), (0, CarrySpan::Earlier));
        assert_eq!(*native.forks.borrow(), [None]);

        let plain = fake();
        let second = controller(&plain);
        booted(&second).await;
        turned(&plain, &second).await;
        let Branch::Handoff { handoff, carried } = second.branch(None).await.unwrap() else { panic!("글로 넘기지 않았습니다") };
        assert!(handoff.prompt.contains("질문"));
        assert_eq!(carried.span, CarrySpan::All);
        assert_eq!(carried.items.iter().take(2).map(|item| kind(item)).collect::<Vec<_>>(), ["user", "assistant"]);
        assert!(plain.forks.borrow().is_empty());
    });
}

#[test]
fn 넘겨받은_앞_대화는_띄우기_전에_싣고_이_세션의_대화로_세지_않는다() {
    run(async {
        let earlier = fake();
        let before = controller(&earlier);
        booted(&before).await;
        answers(&earlier, "앞 답");
        before.send("앞 질문", Vec::new(), None, None);
        until(|| idle(&before) && before.snapshot().items.len() >= 2).await;
        before.send_from("앱이 넣은 줄", PromptOrigin::AutoContinuation, "이어 갑니다");
        until(|| idle(&before) && user_texts(&before).len() == 2).await;
        before.close(SessionClose::default()).await;
        until(|| before.status().exit_code.is_some()).await;
        let conversation = before.conversation();
        let count = conversation.items.len();

        let agent = FakeAgent::new(FakeAgentInit { fork: true, ..Default::default() });
        let live = controller(&agent);
        live.carry(conversation);
        assert!(!live::has_notice(&live, NoticeKind::Ended));
        assert!(live.snapshot().items.iter().all(|item| item.is_carried()));
        assert_eq!(user_texts(&live), ["앞 질문", "이어 갑니다"]);
        let model = live.snapshot();
        let app_line = model.items.iter().find(|item| item.content == ConversationContent::User { text: "이어 갑니다".into() });
        assert!(live.is_app_turn(&app_line.unwrap().id));
        booted(&live).await;
        assert!(matches!(live.branch_plan(None).unwrap(), BranchPlan::Handoff { .. }));
        answers(&agent, "새 답");
        live.send("새 질문", Vec::new(), None, None);
        until(|| idle(&live) && user_texts(&live).len() == 3).await;
        assert_eq!(user_texts(&live), ["앞 질문", "이어 갑니다", "새 질문"]);
        let own: Vec<_> = live.snapshot().items.iter().filter(|item| !item.is_carried()).take(2).map(|item| kind(item)).collect();
        assert_eq!(own, ["user", "assistant"]);
        let Branch::Native { carried, .. } = live.branch(None).await.unwrap() else { panic!("원본으로 가르지 않았습니다") };
        assert_eq!((carried.span, carried.items.len()), (CarrySpan::Earlier, count - 1));
        live.carry(CarriedConversation { items: vec![Rc::new(user("late", "늦은 줄"))], images: None, app_turns: Vec::new() });
        assert!(!user_texts(&live).contains(&"늦은 줄".to_owned()));
    });
}

#[test]
fn 넘겨받은_앞_세션의_기록은_따로_재생해_싣고_id_가_겹쳐도_항목을_잃지_않는다() {
    run(async {
        let live = controller(&fake());
        for text in ["첫 세션", "둘째 세션"] {
            live.carry_recorded(&[update(json!({ "kind": "userText", "text": text })), update(json!({ "kind": "agentText", "text": format!("{text}의 답") }))]);
        }
        let model = live.snapshot();
        let said = model.items.iter().filter_map(|item| match &item.content {
            ConversationContent::User { text } | ConversationContent::Assistant { text, .. } => Some(text.as_str()),
            _ => None,
        });
        assert_eq!(said.collect::<Vec<_>>(), ["첫 세션", "첫 세션의 답", "둘째 세션", "둘째 세션의 답"]);
        assert_eq!(ids(&model.items).into_iter().collect::<HashSet<_>>().len(), model.items.len());
        assert!(model.items.iter().all(|item| item.is_carried()));
        assert!(!model.status.is_turn_active);
    });
}

#[test]
fn 다시_읽기는_그_자리에서_읽는_연결만_결과를_돌려준다() {
    run(async {
        let native = able(SessionAbilities { reload: true, ..Default::default() });
        let first = controller(&native);
        booted(&first).await;
        assert_eq!(first.reload().await.unwrap(), Some(ReloadOutcome { summary: "플러그인 1개를 다시 읽었습니다".into() }));
        let plain = fake();
        let second = controller(&plain);
        booted(&second).await;
        assert_eq!(second.reload().await.unwrap(), None);
        assert_eq!(plain.reloads.get(), 0);
    });
}

#[test]
fn 제목은_에이전트의_기록에_거는_길이_있을_때만_건다() {
    run(async {
        let native = able(SessionAbilities { rename: true, ..Default::default() });
        let first = controller(&native);
        booted(&first).await;
        assert!(first.rename("결제 리팩터링").await);
        assert_eq!(*native.renamed.borrow(), ["결제 리팩터링"]);
        let second = controller(&fake());
        booted(&second).await;
        assert!(!second.rename("결제 리팩터링").await);
    });
}

#[test]
fn 모드를_바꾸지_못하면_그_까닭을_안내로_남긴다() {
    run(async {
        let agent = fake();
        let error = agent_error(AgentErrorCode::Rejected, "에이전트가 거절했습니다.");
        agent.config_error.replace(Some(FakeConfigError { config_id: "mode".into(), error }));
        let live = controller(&agent);
        booted(&live).await;
        live.set_permission_mode("bypassPermissions");
        until(|| noticed(&live, "에이전트가 거절했습니다")).await;
    });
}

fn servers(states: &[(&str, &str)]) -> Vec<McpServerState> {
    states.iter().map(|(name, status)| McpServerState { name: (*name).into(), status: (*status).into(), detail: None }).collect()
}

fn controlling() -> Rc<FakeAgent> {
    able(SessionAbilities { mcp_control: true, ..Default::default() })
}

#[test]
fn mcp_는_떠_있는_연결이_그_자리에서_하고_없으면_그_에이전트의_cli_로_설정을_고친다() {
    run(async {
        let native = controlling();
        native.mcp_server_states.replace(servers(&[("linear", "connected")]));
        let first = controller(&native);
        booted(&first).await;
        assert_eq!(first.mcp_servers().await, Some(servers(&[("linear", "connected")])));
        assert_eq!(first.mcp_reach(McpAction::Disable, "linear"), McpReach::Live);
        assert_eq!(first.mcp_act(McpAction::Disable, "linear", false).await.unwrap(), McpReach::Live);
        assert_eq!(*native.mcp_actions.borrow(), [FakeMcpAction { action: McpAction::Disable, server: "linear".into() }]);

        let calls = Rc::new(RefCell::new(Vec::new()));
        let kept = calls.clone();
        let second = controller_with(&fake(), |init| {
            init.cli = Some(Rc::new(move |argv| {
                kept.borrow_mut().push(argv);
                rt::ready(Ok(CliOutput { exit_code: 0, stdout: String::new(), stderr: String::new() }))
            }));
        });
        booted(&second).await;
        assert_eq!(second.mcp_servers().await, None);
        assert_eq!(second.mcp_reach(McpAction::Disable, "linear"), McpReach::None);
        assert_eq!(second.mcp_act(McpAction::Disable, "linear", true).await.unwrap(), McpReach::None);
        unsupported(second.mcp_act(McpAction::Disable, "linear", false).await);
        assert!(calls.borrow().is_empty());
    });
}

#[test]
fn mcp_로그인은_주소를_돌려주고_서버가_붙을_때까지_지켜보다가_목록과_안내를_낸다() {
    run(async {
        let watch = || McpSignInWatch { poll_ms: 5, watch_ms: 2_000 };
        let native = controlling();
        let sign_in = McpSignIn { url: Some("https://mcp.example.com/authorize".into()), reconnects: true };
        native.mcp_server_states.replace(servers(&[("cloudflare", "needs-auth")]));
        native.mcp_sign_in.replace(Some(sign_in.clone()));
        let live = controller(&native);
        booted(&live).await;
        assert!(live.mcp_can_sign_in());
        assert_eq!(live.mcp_sign_in_watched("cloudflare", watch()).await.unwrap(), sign_in);
        assert_eq!(*native.mcp_sign_ins.borrow(), ["cloudflare"]);
        rt::sleep(30).await;
        native.mcp_server_states.replace(servers(&[("cloudflare", "pending")]));
        rt::sleep(30).await;
        assert!(!noticed(&live, "로그인을 마쳐"));
        native.mcp_server_states.replace(servers(&[("cloudflare", "connected")]));
        until(|| noticed(&live, "MCP 서버 cloudflare · 로그인을 마쳐 이 세션에 붙었습니다.")).await;
        let listed = live.status().mcp_servers.unwrap();
        assert_eq!(serde_json::to_value(&*listed).unwrap(), json!([{ "name": "cloudflare", "status": "connected" }]));

        native.mcp_server_states.replace(servers(&[("cloudflare", "needs-auth")]));
        live.mcp_sign_in_watched("cloudflare", watch()).await.unwrap();
        native.mcp_server_states.replace(servers(&[("cloudflare", "failed")]));
        until(|| noticed(&live, "로그인은 마쳤지만 붙지 못했습니다")).await;

        native.mcp_sign_in.replace(Some(McpSignIn { url: Some("https://claude.ai/settings/connectors".into()), reconnects: false }));
        native.mcp_server_states.replace(servers(&[("linear", "needs-auth")]));
        live.mcp_sign_in_watched("linear", watch()).await.unwrap();
        native.mcp_server_states.replace(servers(&[("linear", "connected")]));
        rt::sleep(40).await;
        assert!(!noticed(&live, "MCP 서버 linear"));

        let plain = controller(&controlling());
        booted(&plain).await;
        assert!(!plain.mcp_can_sign_in());
        unsupported(plain.mcp_sign_in("cloudflare").await);
    });
}

#[derive(Default)]
struct Switches {
    off: RefCell<HashSet<String>>,
    reached: RefCell<HashSet<String>>,
}

impl SessionServerSwitch for Switches {
    fn names(&self) -> Vec<String> {
        vec!["turn".into()]
    }

    fn enabled(&self, name: &str) -> bool {
        !self.off.borrow().contains(name)
    }

    fn reached(&self, name: &str) -> bool {
        self.reached.borrow().contains(name)
    }

    fn set(&self, name: &str, enabled: bool) -> bool {
        if name != "turn" {
            return false;
        }
        if enabled {
            self.off.borrow_mut().remove(name);
        } else {
            self.off.borrow_mut().insert(name.into());
        }
        true
    }
}

#[test]
fn mcp_는_세션에_실은_앱_서버를_연결이_켜고_끄지_못하면_스위치로_끈다() {
    run(async {
        let switches = Rc::new(Switches::default());
        let native = controlling();
        native.mcp_server_states.replace(servers(&[("turn", "connected"), ("linear", "connected")]));
        native.mcp_failing.replace(Some("turn".into()));
        let given = switches.clone();
        let live = controller_with(&native, |init| init.session_servers = Some(given));
        booted(&live).await;
        let listed = async |states: &[(&str, &str)]| assert_eq!(live.mcp_servers().await, Some(servers(states)));
        let turn = async |action: McpAction| assert_eq!(live.mcp_act(action, "turn", false).await.unwrap(), McpReach::Live);
        turn(McpAction::Disable).await;
        assert!(!switches.enabled("turn"));
        listed(&[("turn", "disabled"), ("linear", "connected")]).await;
        turn(McpAction::Enable).await;
        listed(&[("turn", "connected"), ("linear", "connected")]).await;
        refused(live.mcp_act(McpAction::Reconnect, "turn", false).await, "Server not found");
        native.mcp_failing.replace(Some("linear".into()));
        refused(live.mcp_act(McpAction::Disable, "linear", false).await, "Server not found");

        native.mcp_server_states.replace(servers(&[("linear", "connected")]));
        listed(&[("linear", "connected"), ("turn", "pending")]).await;
        switches.reached.borrow_mut().insert("turn".into());
        listed(&[("linear", "connected"), ("turn", "connected")]).await;
        native.mcp_failing.replace(Some("turn".into()));
        turn(McpAction::Disable).await;
        listed(&[("linear", "connected"), ("turn", "disabled")]).await;
        turn(McpAction::Enable).await;

        let given = switches.clone();
        let second = controller_with(&fake(), |init| init.session_servers = Some(given));
        booted(&second).await;
        assert_eq!(second.mcp_reach(McpAction::Disable, "turn"), McpReach::Live);
        assert_eq!(second.mcp_reach(McpAction::Disable, "linear"), McpReach::None);
        assert_eq!(second.mcp_act(McpAction::Disable, "turn", true).await.unwrap(), McpReach::Live);
        assert!(!switches.enabled("turn"));
    });
}

#[test]
fn 지난_대화는_재생과_같은_길로_서고_세션은_띄우지_않는다() {
    run(async {
        let agent = fake();
        let live = controller(&agent);
        live.replay_recorded(&[
            update(json!({ "kind": "userText", "text": "지난 질문", "messageID": "rec-1" })),
            update(json!({ "kind": "agentText", "text": "지난 답" })),
            update(
                json!({ "kind": "toolCall", "created": true, "update": { "toolCallId": "t1", "name": "Bash", "kind": "execute", "status": "in_progress" } }),
            ),
        ]);
        let model = live.snapshot();
        assert!(!model.replaying);
        assert!(!model.status.is_turn_active);
        assert_eq!(model.items.iter().map(|item| kind(item)).collect::<Vec<_>>(), ["user", "assistant", "tool"]);
        assert_eq!(first_call(&model).unwrap().state, ToolCallState::Failed);
        assert!(agent.calls.borrow().is_empty());
    });
}
