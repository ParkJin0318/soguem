mod live;
mod workspace;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use agent_drivers::testing::{FakeAgent, FakeAgentInit, FakeOpenKind, FakeSessionError};
use agent_drivers::{
    AgentConnection, AgentTurnEvent, BackgroundTaskState, BackgroundTaskUpdate, ForkPoint, ImageAttachment, PermissionDecision, PromptFile, PromptInput,
    PromptOrigin, PromptOutcome, PromptSettle, SessionClose, SessionPreferences, SessionUpdate, ThinkingDisplay, TurnResult, TurnUsage,
};
use jskit::rt::{self, AbortController, Deferred};
use live::{
    Line, answers, booted, controller, controller_with, fake, first_call, has, has_notice, idle, kind, noticed, notices, permission, prompted, refused, resume,
    started, texts, until, update,
};
use serde_json::{Value, json};
use server_session::{LiveSessionController, LiveSessionControllerInit, prompt_input};
use shared_session::{ConversationContent, Notice, NoticeKind, PendingInteraction, ToolCallState, ToolKind};
use workspace::run;

type Outcome = Rc<RefCell<Option<Value>>>;

fn asks(agent: &Rc<FakeAgent>, method: &'static str, params: impl Fn(&str) -> Value + 'static, answer: Option<&'static str>) -> Outcome {
    let outcome = Outcome::default();
    let kept = outcome.clone();
    agent.set_script(move |fake, input| {
        let (kept, asked) = (kept.clone(), fake.request(method, params(&input.session_id), None));
        async move {
            let answered = asked.await?;
            kept.replace(Some(answered));
            Ok(answer.map(str::to_owned))
        }
    });
    outcome
}

fn first_pending(live: &LiveSessionController) -> Rc<PendingInteraction> {
    live.snapshot().pending[0].clone()
}

fn selected(option_id: &str) -> PermissionDecision {
    PermissionDecision::Selected { option_id: option_id.into(), feedback: None }
}

fn omitted(init: &mut LiveSessionControllerInit) {
    init.start.spec.thinking_display = Some(ThinkingDisplay::Omitted);
}

fn ended(reason: &str, usage: Option<TurnUsage>) -> AgentTurnEvent {
    AgentTurnEvent::Ended { result: TurnResult { stop_reason: reason.into(), usage }, failure: None }
}

#[test]
fn 뜨기_전에_보낸_첫_프롬프트는_뜬_뒤_나가고_흘러온_글이_답이_된다() {
    run(async {
        let agent = fake();
        agent.set_script(|fake, input| async move {
            fake.update(&input.session_id, json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "생각" } }));
            fake.say(&input.session_id, "안녕");
            fake.say(&input.session_id, "하세요");
            Ok(None)
        });
        let live = controller(&agent);
        live.start(Some("처음"), None, None).unwrap();
        until(|| idle(&live) && has(&live, "notice")).await;
        let model = live.snapshot();
        assert_eq!(texts(&model, Line::User), ["처음"]);
        assert_eq!(texts(&model, Line::Thinking), ["생각"]);
        assert_eq!(texts(&model, Line::Assistant), ["안녕하세요"]);
        assert_eq!(model.status.session_id.as_deref(), Some("fake-session-1"));
        assert_eq!(model.status.model.as_deref(), Some("sonnet"));
        assert_eq!(prompted(&agent), ["처음"]);
    });
}

#[test]
fn 생각을_내지_않기로_한_세션은_에이전트가_보낸_생각을_대화에_싣지_않는다() {
    run(async {
        let agent = fake();
        agent.set_script(|fake, input| async move {
            fake.update(&input.session_id, json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "생각" } }));
            fake.say(&input.session_id, "답");
            Ok(None)
        });
        let live = controller_with(&agent, omitted);
        live.start(Some("처음"), None, None).unwrap();
        until(|| idle(&live) && has(&live, "notice")).await;
        assert!(texts(&live.snapshot(), Line::Thinking).is_empty());
        assert_eq!(texts(&live.snapshot(), Line::Assistant), ["답"]);
        let recorded = [
            update(json!({ "kind": "userText", "text": "지난 질문" })),
            update(json!({ "kind": "thought", "text": "지난 생각" })),
            update(json!({ "kind": "agentText", "text": "지난 답" })),
        ];
        let past = controller_with(&fake(), omitted);
        past.replay_recorded(&recorded);
        assert!(texts(&past.snapshot(), Line::Thinking).is_empty());
        assert_eq!(texts(&past.snapshot(), Line::Assistant), ["지난 답"]);
        let shown = controller(&fake());
        shown.replay_recorded(&recorded);
        assert_eq!(texts(&shown.snapshot(), Line::Thinking), ["지난 생각"]);
    });
}

#[test]
fn 기동_때_모드와_모델과_노력도를_다시_싣는다() {
    run(async {
        let agent = fake();
        let live = controller_with(&agent, |init| {
            init.start.preferences = Some(SessionPreferences { mode: Some("plan".into()), model: Some("haiku".into()), effort: Some("nope".into()) });
        });
        live.start(None, None, None).unwrap();
        until(|| agent.config_changes.borrow().len() >= 2).await;
        let changes: Vec<_> = agent.config_changes.borrow().iter().map(|change| (change.config_id.clone(), change.value.clone())).collect();
        assert_eq!(changes, [("model".to_owned(), "haiku".to_owned()), ("mode".to_owned(), "plan".to_owned())]);
        until(|| live.status().permission_mode.as_deref() == Some("plan")).await;
        assert_eq!(live.status().model.as_deref(), Some("haiku"));
    });
}

const ALLOW_ONCE: &[(&str, &str, &str)] = &[("allow-once", "Allow", "allow_once"), ("reject", "Reject", "reject_once")];
const ALLOW_REJECT: &[(&str, &str, &str)] = &[("a", "Allow", "allow_once"), ("r", "Reject", "reject_once")];

#[test]
fn 권한_요청은_대기_카드가_되고_고른_선택지로_답한다() {
    run(async {
        let agent = fake();
        let outcome = Outcome::default();
        let kept = outcome.clone();
        agent.set_script(move |fake, input| {
            let kept = kept.clone();
            async move {
                let session_id = &input.session_id;
                fake.update(
                    session_id,
                    json!({
                        "sessionUpdate": "tool_call", "toolCallId": "t1", "name": "Bash", "title": "echo hi", "kind": "execute", "status": "pending",
                        "rawInput": { "command": "echo hi" }
                    }),
                );
                let call = json!({ "toolCallId": "t1", "name": "Bash", "title": "echo hi", "kind": "execute", "rawInput": { "command": "echo hi" } });
                let answer = fake.request("session/request_permission", permission(session_id, call, ALLOW_ONCE), None).await?;
                kept.replace(Some(answer));
                fake.update(session_id, json!({ "sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed", "rawOutput": "hi" }));
                Ok(None)
            }
        });
        let live = controller(&agent);
        live.start(Some("해 줘"), None, None).unwrap();
        until(|| live.snapshot().pending.len() == 1).await;
        let pending = first_pending(&live);
        assert!(pending.permission().is_some());
        assert_eq!(first_call(&live.snapshot()).unwrap().state, ToolCallState::AwaitingDecision);
        live.respond(pending.request_id(), selected("allow-once"));
        until(|| idle(&live)).await;
        assert_eq!(outcome.take(), Some(json!({ "outcome": { "outcome": "selected", "optionId": "allow-once" } })));
        let done = first_call(&live.snapshot()).unwrap();
        assert_eq!((done.state, done.result.as_deref(), done.kind), (ToolCallState::Succeeded, Some("hi"), Some(ToolKind::Execute)));
    });
}

#[test]
fn 관문이_물은_호출이면_카드에_사유를_단다() {
    run(async {
        let agent = fake();
        let call = json!({ "toolCallId": "t2", "name": "Bash", "title": "gh pr comment", "rawInput": { "command": "gh pr comment 1 -b hi" } });
        asks(&agent, "session/request_permission", move |session_id| permission(session_id, call.clone(), ALLOW_REJECT), None);
        let live = controller(&agent);
        live.note_guard("Bash", Some("gh pr comment 1 -b hi"), "발신입니다");
        live.start(Some("보내"), None, None).unwrap();
        until(|| live.snapshot().pending.len() == 1).await;
        let pending = first_pending(&live);
        assert_eq!(pending.permission().unwrap().request.guard_reason.as_deref(), Some("발신입니다"));
        live.respond(pending.request_id(), selected("r"));
    });
}

#[test]
fn 앱_도구는_묻지_않고_허용한다() {
    run(async {
        let agent = fake();
        let call = json!({ "toolCallId": "t3", "name": "mcp_turn_update_plan", "rawInput": {} });
        let outcome = asks(&agent, "session/request_permission", move |session_id| permission(session_id, call.clone(), ALLOW_REJECT), None);
        let live = controller_with(&agent, |init| init.start.auto_allow = Some(Rc::new(|name, _| name == "mcp__turn__update_plan")));
        live.start(Some("계획"), None, None).unwrap();
        until(|| outcome.borrow().is_some()).await;
        assert_eq!(outcome.take(), Some(json!({ "outcome": { "outcome": "selected", "optionId": "a" } })));
        assert!(live.snapshot().pending.is_empty());
    });
}

#[test]
fn 질문에_답한다() {
    run(async {
        let agent = fake();
        let schema = json!({
            "type": "object",
            "properties": { "color": { "type": "string", "oneOf": [{ "const": "red", "title": "빨강" }, { "const": "blue", "title": "파랑" }] } }
        });
        let ask = move |session_id: &str| json!({ "sessionId": session_id, "mode": "form", "message": "색은?", "requestedSchema": schema });
        let answer = asks(&agent, "elicitation/create", ask, None);
        let live = controller(&agent);
        live.start(Some("물어 봐"), None, None).unwrap();
        until(|| live.snapshot().pending.len() == 1).await;
        let pending = first_pending(&live);
        let PendingInteraction::Elicitation { fields, .. } = &*pending else { panic!("{pending:?}") };
        let labels: Vec<_> = fields[0].choices.iter().flatten().map(|choice| choice.label.as_str()).collect();
        assert_eq!(labels, ["빨강", "파랑"]);
        live.answer(pending.request_id(), json!({ "action": "accept", "content": { "color": "blue" } }));
        until(|| answer.borrow().is_some()).await;
        assert_eq!(answer.take(), Some(json!({ "action": "accept", "content": { "color": "blue" } })));
    });
}

#[test]
fn 도는_턴에_바로_넣은_글은_합류하고_열린_프롬프트가_모두_끝나야_턴이_닫힌다() {
    run(async {
        let agent = fake();
        let release: Deferred<()> = Deferred::new();
        let held = release.clone();
        agent.set_script(move |fake, input| {
            let held = held.clone();
            async move {
                if input.text == "첫" {
                    held.wait().await;
                } else {
                    fake.say(&input.session_id, "합쳐 답함");
                }
                Ok(Some("end_turn".into()))
            }
        });
        let live = controller(&agent);
        live.start(Some("첫"), None, None).unwrap();
        until(|| agent.prompts.borrow().len() == 1).await;
        live.send_now("둘째", Vec::new(), None);
        until(|| agent.prompts.borrow().len() == 2).await;
        until(|| texts(&live.snapshot(), Line::Assistant).len() == 1).await;
        assert!(live.status().is_turn_active);
        release.resolve(());
        until(|| idle(&live)).await;
        assert_eq!(notices(&live).iter().filter(|notice| notice.kind == NoticeKind::TurnStats).count(), 1);
    });
}

#[test]
fn 끼워_넣기를_알린_에이전트에는_바로_넣는_글을_그_길로_넣고_턴의_끝은_먼저_보낸_프롬프트가_받는다() {
    run(async {
        let agent = FakeAgent::new(FakeAgentInit { steering: true, ..Default::default() });
        let release: Deferred<()> = Deferred::new();
        let held = release.clone();
        agent.set_script(move |fake, input| {
            let held = held.clone();
            async move {
                held.wait().await;
                fake.say(&input.session_id, "끝");
                Ok(None)
            }
        });
        let live = controller(&agent);
        live.start(Some("첫째"), None, None).unwrap();
        until(|| agent.prompts.borrow().len() == 1).await;
        live.send_now("끼워 넣는 글", Vec::new(), None);
        until(|| agent.steered.borrow().len() == 1).await;
        assert_eq!(*agent.steered.borrow(), ["끼워 넣는 글"]);
        assert_eq!(prompted(&agent), ["첫째"]);
        assert!(live.status().is_turn_active);
        release.resolve(());
        until(|| idle(&live)).await;
        assert_eq!(texts(&live.snapshot(), Line::User), ["첫째", "끼워 넣는 글"]);
    });
}

#[test]
fn 도는_턴이_없을_때의_끼워_넣기는_프롬프트로_간다() {
    run(async {
        let agent = FakeAgent::new(FakeAgentInit { steering: true, ..Default::default() });
        let live = controller(&agent);
        live.start(None, None, None).unwrap();
        until(|| started(&live)).await;
        live.send_now("그냥 보낸다", Vec::new(), None);
        until(|| agent.prompts.borrow().len() == 1).await;
        assert!(agent.steered.borrow().is_empty());
        assert_eq!(prompted(&agent), ["그냥 보낸다"]);
    });
}

#[test]
fn 가르기를_알린_연결의_대화를_가르면_갈래를_여는_길이_온다() {
    run(async {
        let agent = FakeAgent::new(FakeAgentInit { fork: true, ..Default::default() });
        let live = controller(&agent);
        live.start(None, None, None).unwrap();
        until(|| started(&live)).await;
        assert!(live.abilities().fork);
        assert!(!live.abilities().steering);
        let points = [ForkPoint::Cursor("u-2".into()), ForkPoint::Turn(3)];
        assert_eq!(live.fork(Some(points[0].clone())).await.unwrap(), resume("fork-1"));
        assert_eq!(live.fork(Some(points[1].clone())).await.unwrap(), resume("fork-2"));
        assert_eq!(*agent.forks.borrow(), points.map(Some));
    });
}

#[test]
fn 가르기를_알리지_않은_에이전트의_가르기는_던진다() {
    run(async {
        let live = controller(&fake());
        live.start(None, None, None).unwrap();
        until(|| started(&live)).await;
        refused(live.fork(None).await, "가르지 못합니다");
    });
}

#[test]
fn 압축과_안내와_제안과_하위_에이전트_글과_비용과_한도의_갱신을_대화에_싣는다() {
    run(async {
        let agent = fake();
        agent.set_script(|fake, input| async move {
            let session_id = &input.session_id;
            fake.update(
                session_id,
                json!({ "sessionUpdate": "plan", "entries": [
                    { "content": "첫 일", "status": "completed", "priority": "medium" }, { "content": "둘째 일", "status": "in_progress", "priority": "medium" }
                ] }),
            );
            fake.update(
                session_id,
                json!({
                    "sessionUpdate": "tool_call", "toolCallId": "agent-1", "name": "Agent", "kind": "other", "status": "in_progress",
                    "rawInput": { "prompt": "찾아 줘" }
                }),
            );
            fake.emit(update(json!({ "kind": "agentText", "text": "하위 답", "parentToolUseID": "agent-1" })));
            fake.emit(update(json!({
                "kind": "toolCall", "created": true,
                "update": { "toolCallId": "t-child", "name": "Read", "kind": "read", "status": "completed", "parentToolUseID": "agent-1" }
            })));
            fake.update(session_id, json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "본 답" }, "messageId": "msg_1" }));
            fake.emit(update(json!({ "kind": "notice", "severity": "warning", "title": "Stop says", "description": "확인하십시오" })));
            fake.emit(update(json!({ "kind": "compaction", "id": "c1", "status": "in_progress" })));
            fake.emit(update(json!({ "kind": "compaction", "id": "c1", "status": "completed", "summary": "요약" })));
            fake.emit(update(json!({
                "kind": "usage", "used": 1200, "size": 200000, "cost": { "amount": 0.42, "currency": "USD" },
                "rateLimit": { "status": "allowed_warning", "resetsAt": 1790000000, "window": "five_hour", "utilization": 0.91 }
            })));
            Ok(None)
        });
        let live = controller(&agent);
        live.start(Some("해 줘"), None, None).unwrap();
        until(|| idle(&live) && has(&live, "assistant")).await;
        agent.emit(SessionUpdate::Suggestions { prompts: vec!["테스트도 돌려 줘".into()] });
        until(|| live.status().prompt_suggestion.is_some()).await;
        let model = live.snapshot();
        let tasks: Vec<Value> = model.tasks.iter().map(|task| json!([task.subject, task.status])).collect();
        assert_eq!(tasks, [json!(["첫 일", "completed"]), json!(["둘째 일", "in_progress"])]);
        let child: Vec<_> = model.items.iter().filter(|item| item.parent_tool_use_id.as_deref() == Some("agent-1")).map(|item| kind(item)).collect();
        assert_eq!(child, ["assistant", "tool"]);
        let main = model.items.iter().find(|item| kind(item) == "assistant" && item.parent_tool_use_id.is_none());
        assert_eq!(main.unwrap().message_id.as_deref(), Some("msg_1"));
        assert!(has_notice(&live, NoticeKind::Compacted));
        assert!(notices(&live).iter().any(|notice| notice.text == "Stop says · 확인하십시오"));
        assert_eq!(model.status.is_compacting, None);
        assert_eq!(serde_json::to_value(&model.status.cost).unwrap(), json!({ "amount": 0.42, "currency": "USD" }));
        assert_eq!(
            serde_json::to_value(&model.status.rate_limit).unwrap(),
            json!({ "status": "allowed_warning", "resetsAt": 1790000000, "window": "five_hour", "utilization": 0.91 })
        );
        assert_eq!(model.status.prompt_suggestion.as_deref(), Some("테스트도 돌려 줘"));
        live.send("다음", Vec::new(), None, None);
        until(|| live.status().prompt_suggestion.is_none()).await;
    });
}

#[test]
fn 작업의_시작과_끝을_따로_알리는_에이전트의_백그라운드_작업() {
    run(async {
        let agent = fake();
        let live = controller(&agent);
        live.start(None, None, None).unwrap();
        until(|| started(&live)).await;
        let raw = |value: Value| agent.background_task(serde_json::from_value::<BackgroundTaskUpdate>(value).unwrap());
        raw(json!({ "id": "bg1", "title": "dev 서버", "state": "running", "backgrounded": true, "toolUseID": "t1" }));
        raw(json!({ "id": "fg1", "title": "테스트 실행", "state": "running", "backgrounded": false }));
        until(|| live.snapshot().background.len() == 2).await;
        let listed: Vec<Value> = live.snapshot().background.iter().map(|task| json!([task.id, task.title, task.state, task.backgrounded])).collect();
        assert_eq!(listed, [json!(["bg1", "dev 서버", "running", true]), json!(["fg1", "테스트 실행", "running", false])]);
        raw(json!({ "id": "fg1", "backgrounded": true }));
        raw(json!({ "id": "sub1", "state": "completed", "outputFile": "/tmp/sub.output", "summary": "끝" }));
        raw(json!({ "id": "bg1", "state": "failed", "outputFile": "/tmp/bg1.output", "summary": "exit 1" }));
        until(|| live.snapshot().background.iter().any(|task| task.state == BackgroundTaskState::Failed)).await;
        let listed: Vec<Value> = live.snapshot().background.iter().map(|task| json!([task.id, task.state, task.backgrounded, task.output_file])).collect();
        assert_eq!(listed, [json!(["bg1", "failed", true, "/tmp/bg1.output"]), json!(["fg1", "running", true, null])]);
    });
}

#[test]
fn 답이_이어지는데_아직_도는_명령은_백그라운드_작업이다() {
    run(async {
        let agent = fake();
        let finish: Deferred<()> = Deferred::new();
        let held = finish.clone();
        agent.set_script(move |fake, input| {
            let held = held.clone();
            async move {
                let session_id = &input.session_id;
                fake.update(
                    session_id,
                    json!({
                        "sessionUpdate": "tool_call", "toolCallId": "cmd", "name": "run_command", "kind": "execute", "status": "in_progress",
                        "rawInput": { "CommandLine": "npm run dev" }
                    }),
                );
                fake.say(session_id, "띄웠습니다");
                held.wait().await;
                fake.update(
                    session_id,
                    json!({
                        "sessionUpdate": "tool_call_update", "toolCallId": "cmd", "status": "completed", "rawOutput": { "output": "ready\nlistening on 3000" }
                    }),
                );
                Ok(None)
            }
        });
        let live = controller(&agent);
        live.start(Some("서버 띄워 줘"), None, None).unwrap();
        until(|| live.snapshot().background.len() == 1).await;
        let task = live.snapshot().background[0].clone();
        assert_eq!((task.id.as_str(), task.title.as_str(), task.state), ("tool:cmd", "npm run dev", BackgroundTaskState::Running));
        assert_eq!(task.tool_use_id.as_deref(), Some("cmd"));
        finish.resolve(());
        until(|| live.snapshot().background[0].state == BackgroundTaskState::Completed).await;
        assert_eq!(live.snapshot().background[0].summary.as_deref(), Some("listening on 3000"));
    });
}

#[test]
fn 도구_결과의_그림은_본문을_모델의_표에_두고_호출에는_참조만_단다() {
    const BODY: &str = "iVBORw0KGgoAAAANSUhEUg";
    run(async {
        let agent = fake();
        agent.set_script(|fake, input| async move {
            let session_id = &input.session_id;
            fake.update(
                session_id,
                json!({
                    "sessionUpdate": "tool_call", "toolCallId": "shot", "name": "mcp_preview_preview_screenshot", "kind": "other", "status": "in_progress",
                    "rawInput": {}
                }),
            );
            fake.update(
                session_id,
                json!({
                    "sessionUpdate": "tool_call_update", "toolCallId": "shot", "status": "completed",
                    "content": [{ "type": "content", "content": { "type": "image", "mimeType": "image/png", "data": BODY } }]
                }),
            );
            Ok(None)
        });
        let live = controller(&agent);
        live.start(Some("화면 찍어 줘"), None, None).unwrap();
        until(|| idle(&live) && has(&live, "tool")).await;
        let model = live.snapshot();
        let call = first_call(&model).unwrap();
        assert_eq!(serde_json::to_value(&call.result_images).unwrap(), json!([{ "id": "shot:image:0", "mediaType": "image/png" }]));
        let image = model.images.borrow().get("shot:image:0").cloned().unwrap();
        assert_eq!((image.media_type.as_str(), image.data.as_str()), ("image/png", BODY));
        assert!(!serde_json::to_string(&model.items).unwrap().contains(BODY));
    });
}

#[test]
fn 하위_대화를_따로_쥐는_연결은_턴이_끝날_때_그_대화를_다시_읽어_띄운_호출_아래에_단다() {
    run(async {
        let agent = FakeAgent::new(FakeAgentInit { subagent_tool: Some("invoke_subagent".into()), ..Default::default() });
        agent.set_script(|fake, input| async move {
            let session_id = &input.session_id;
            fake.update(
                session_id,
                json!({
                    "sessionUpdate": "tool_call", "toolCallId": "spawn", "name": "invoke_subagent", "kind": "other", "status": "completed",
                    "rawInput": { "Prompt": "읽어 줘" }
                }),
            );
            fake.say(session_id, "하위 에이전트가 읽었습니다");
            let transcript = [
                json!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "읽는다" } }),
                json!({ "sessionUpdate": "tool_call", "toolCallId": "child-read", "name": "read_file", "kind": "read", "status": "completed" }),
                json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "hello 입니다" } }),
            ];
            fake.subagent_transcripts.replace(vec![transcript.map(Into::into).to_vec()]);
            Ok(None)
        });
        let live = controller(&agent);
        let children = || -> Vec<&'static str> {
            let model = live.snapshot();
            model.items.iter().filter(|item| item.parent_tool_use_id.as_deref() == Some("spawn")).map(|item| kind(item)).collect()
        };
        live.start(Some("a.txt 를 하위 에이전트로 읽어 줘"), None, None).unwrap();
        until(|| !children().is_empty()).await;
        assert_eq!(children(), ["thinking", "tool", "assistant"]);
        assert_eq!(agent.subagent_reads.get(), 1);
        let model = live.snapshot();
        assert_eq!(texts(&model, Line::Assistant).iter().filter(|text| *text == "hello 입니다").count(), 1);
        assert_eq!(model.items.iter().filter(|item| item.parent_tool_use_id.is_none() && kind(item) == "assistant").count(), 1);
        answers(&agent, "네");
        live.send("고마워", Vec::new(), None, None);
        until(|| agent.subagent_reads.get() == 2).await;
        until(|| children().len() == 3).await;
        assert_eq!(live.snapshot().items.iter().filter(|item| item.id == "child-read").count(), 1);
    });
}

#[test]
fn 턴_중에_보낸_글은_쌓였다가_턴이_끝나면_한_턴으로_나간다() {
    run(async {
        let agent = fake();
        let release: Deferred<()> = Deferred::new();
        let held = release.clone();
        agent.set_script(move |_, input| {
            let held = held.clone();
            async move {
                if input.text == "첫" {
                    held.wait().await;
                }
                Ok(Some("end_turn".into()))
            }
        });
        let live = controller(&agent);
        live.start(Some("첫"), None, None).unwrap();
        until(|| agent.prompts.borrow().len() == 1).await;
        live.send("가", Vec::new(), None, None);
        live.send("나", Vec::new(), None, None);
        assert_eq!(live.snapshot().queued.iter().map(|message| message.text.as_str()).collect::<Vec<_>>(), ["가", "나"]);
        release.resolve(());
        until(|| agent.prompts.borrow().len() == 2).await;
        assert_eq!(prompted(&agent)[1], "가\n\n나");
    });
}

#[test]
fn 턴의_출처를_연결에_건넨다() {
    run(async {
        let agent = fake();
        let live = controller(&agent);
        let done = |count: usize| agent.prompts.borrow().len() == count && idle(&live);
        live.start(Some("첫 턴의 글"), None, None).unwrap();
        until(|| done(1)).await;
        live.send("사람이 친 글", Vec::new(), None, None);
        until(|| done(2)).await;
        live.send_from("이어 가 주십시오", PromptOrigin::AutoContinuation, "이어 갑니다");
        until(|| done(3)).await;
        let peer = PromptOrigin::Peer { from: "s2".into(), name: Some("옆 세션".into()) };
        live.send_from("옆 세션의 말", peer.clone(), "옆 세션의 말");
        until(|| agent.prompts.borrow().len() == 4).await;
        let origins: Vec<_> = agent.prompts.borrow().iter().map(|prompt| prompt.input.origin.clone()).collect();
        assert_eq!(origins, [Some(PromptOrigin::Human), Some(PromptOrigin::Human), Some(PromptOrigin::AutoContinuation), Some(peer)]);
    });
}

#[test]
fn 멈추면_열린_권한_요청을_거두고_턴을_멈춘다() {
    run(async {
        let agent = fake();
        let call = json!({ "toolCallId": "t4", "name": "Bash", "rawInput": {} });
        let ask = move |session_id: &str| permission(session_id, call.clone(), &[("a", "Allow", "allow_once")]);
        let outcome = asks(&agent, "session/request_permission", ask, Some("cancelled"));
        let live = controller(&agent);
        live.start(Some("길게"), None, None).unwrap();
        until(|| live.snapshot().pending.len() == 1).await;
        live.interrupt();
        until(|| idle(&live)).await;
        assert_eq!(outcome.take(), Some(json!({ "outcome": { "outcome": "cancelled" } })));
        assert_eq!(agent.cancelled.get(), 1);
        assert!(has_notice(&live, NoticeKind::Interrupted));
    });
}

#[test]
fn 에이전트가_스스로_연_턴은_사람_줄_없이_열리고_끝나면_흘리던_답을_닫고_쌓인_글을_내보낸다() {
    run(async {
        let agent = fake();
        let live = controller(&agent);
        let ends = Rc::new(RefCell::new(Vec::new()));
        let kept = ends.clone();
        live.set_observers(None, Some(Rc::new(move |status| kept.borrow_mut().push(status.is_turn_active))));
        booted(&live).await;
        agent.agent_turn(AgentTurnEvent::Began);
        agent.say(&agent.session_id(), "빌드가 끝났습니다");
        until(|| texts(&live.snapshot(), Line::Assistant).len() == 1).await;
        assert!(live.status().is_turn_active);
        assert!(texts(&live.snapshot(), Line::User).is_empty());
        live.send("다음 일", Vec::new(), None, None);
        assert_eq!(live.snapshot().queued.iter().map(|message| message.text.as_str()).collect::<Vec<_>>(), ["다음 일"]);
        assert!(agent.prompts.borrow().is_empty());

        agent.agent_turn(ended("end_turn", Some(TurnUsage { output_tokens: Some(12), total_tokens: Some(12), ..Default::default() })));
        until(|| agent.prompts.borrow().len() == 1).await;
        let model = live.snapshot();
        let streaming = model.items.iter().find_map(|item| match item.content {
            ConversationContent::Assistant { is_streaming, .. } => Some(is_streaming),
            _ => None,
        });
        assert_eq!(streaming, Some(false));
        assert!(!ends.borrow()[0]);
        assert_eq!(texts(&live.snapshot(), Line::User), ["다음 일"]);
        until(|| idle(&live)).await;
    });
}

#[test]
fn 스스로_연_턴도_멈춘다() {
    run(async {
        let agent = fake();
        let live = controller(&agent);
        booted(&live).await;
        live.interrupt();
        assert_eq!(agent.cancelled.get(), 0);
        agent.agent_turn(AgentTurnEvent::Began);
        until(|| !idle(&live)).await;
        live.interrupt();
        assert_eq!(agent.cancelled.get(), 1);
        agent.agent_turn(ended("cancelled", None));
        until(|| idle(&live)).await;
        let last = live.snapshot().items.last().unwrap().content.clone();
        assert_eq!(last, ConversationContent::Notice { notice: Notice { kind: NoticeKind::Interrupted, text: "중단했습니다.".into() } });
    });
}

#[test]
fn 스스로_연_턴_도중에_바로_보낸_프롬프트가_있으면_그_답까지_턴이_이어진다() {
    run(async {
        let agent = fake();
        let release: Deferred<()> = Deferred::new();
        let held = release.clone();
        agent.set_script(move |_, _| {
            let held = held.clone();
            async move {
                held.wait().await;
                Ok(None)
            }
        });
        let live = controller(&agent);
        booted(&live).await;
        agent.agent_turn(AgentTurnEvent::Began);
        until(|| !idle(&live)).await;
        live.send_now("이것도", Vec::new(), None);
        until(|| agent.prompts.borrow().len() == 1).await;
        agent.agent_turn(ended("end_turn", None));
        rt::sleep(5).await;
        assert!(live.status().is_turn_active);
        release.resolve(());
        until(|| idle(&live)).await;

        agent.say(&agent.session_id(), "알림에 답합니다");
        until(|| texts(&live.snapshot(), Line::Assistant).iter().any(|text| text == "알림에 답합니다")).await;
        agent.agent_turn(ended("end_turn", None));
        until(|| live.snapshot().items.iter().all(|item| !matches!(item.content, ConversationContent::Assistant { is_streaming: true, .. }))).await;
        assert!(!live.status().is_turn_active);
    });
}

#[test]
fn 에이전트가_거둔_권한_요청은_카드를_내린다() {
    run(async {
        let agent = fake();
        let withdrawn = Rc::new(AbortController::new());
        let outcome = Outcome::default();
        let (kept, signal) = (outcome.clone(), withdrawn.signal.clone());
        agent.set_script(move |fake, input| {
            let call = json!({ "toolCallId": "t1", "name": "Bash", "title": "echo hi", "kind": "execute", "rawInput": { "command": "echo hi" } });
            let asked = fake.request("session/request_permission", permission(&input.session_id, call, ALLOW_ONCE), Some(signal.clone()));
            let kept = kept.clone();
            async move {
                let answered = asked.await?;
                kept.replace(Some(answered));
                Ok(None)
            }
        });
        let live = controller(&agent);
        live.start(Some("해 줘"), None, None).unwrap();
        until(|| live.snapshot().pending.len() == 1).await;
        withdrawn.abort();
        until(|| outcome.borrow().is_some()).await;
        assert_eq!(outcome.take(), Some(json!({ "outcome": { "outcome": "cancelled" } })));
        assert!(live.snapshot().pending.is_empty());
    });
}

fn past_prompt() -> Value {
    json!({ "sessionUpdate": "user_message_chunk", "content": { "type": "text", "text": "지난 질문" } })
}

#[test]
fn 이어_열기는_기록을_다시_흘려_받는다() {
    run(async {
        let agent = fake();
        let recorded = [
            past_prompt(),
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "text", "text": "지난 답" } }),
            json!({
                "sessionUpdate": "tool_call", "toolCallId": "old", "name": "Read", "kind": "read", "status": "completed", "rawInput": { "file_path": "/a.ts" }
            }),
        ];
        agent.replay.replace(recorded.map(Into::into).to_vec());
        let live = controller_with(&agent, |init| init.start.open = Some(resume("past")));
        live.start(None, None, None).unwrap();
        until(|| live.status().session_id.as_deref() == Some("past") && started(&live)).await;
        let model = live.snapshot();
        assert_eq!(texts(&model, Line::User), ["지난 질문"]);
        assert_eq!(texts(&model, Line::Assistant), ["지난 답"]);
        assert!(!model.status.is_turn_active);
        let opened = agent.opens.borrow()[0].clone();
        assert_eq!((opened.kind, opened.session_id.as_deref()), (FakeOpenKind::Load, Some("past")));
    });
}

#[test]
fn 앱_도구의_호출은_흐름에_먼저_나온_호출만_받는다() {
    run(async {
        let agent = fake();
        agent.set_script(|fake, input| async move {
            fake.update(&input.session_id, json!({ "sessionUpdate": "tool_call", "toolCallId": "m1", "name": "mcp__turn__update_plan", "status": "pending" }));
            Ok(None)
        });
        let live = controller(&agent);
        live.start(Some("계획"), None, None).unwrap();
        until(|| idle(&live)).await;
        assert!(live.announced_within("mcp__turn__update_plan", 50).await);
        assert!(!live.announced_within("mcp__turn__update_plan", 50).await);
    });
}

#[test]
fn 프로세스가_나가면_끝난_세션이_되고_기다리던_쪽이_풀린다() {
    run(async {
        let agent = fake();
        let live = controller(&agent);
        live.start(None, None, None).unwrap();
        until(|| started(&live)).await;
        agent.exit(1, "boom");
        live.exited.wait().await;
        until(|| live.status().exit_code == Some(1)).await;
        assert_eq!(live.stderr_tail(), "boom");
    });
}

#[test]
fn 로그인_전이면_안내_줄을_남기고_내린다() {
    run(async {
        let refused = FakeSessionError { code: -32000, message: "Authentication required".into() };
        let agent = FakeAgent::new(FakeAgentInit { new_session_error: Some(refused), ..Default::default() });
        let live = controller(&agent);
        live.start(None, None, None).unwrap();
        live.exited.wait().await;
        assert!(noticed(&live, "로그인"));
    });
}

const DISCARD: SessionClose = SessionClose { discard: true };

#[test]
fn 버리며_닫는_세션은_사람_줄이_한_번도_없었을_때만_연결에_버린다고_알린다() {
    run(async {
        let blank = fake();
        let untouched = controller(&blank);
        booted(&untouched).await;
        untouched.close(DISCARD).await;
        assert_eq!(*blank.discards.borrow(), [true]);
        let kept = fake();
        let stopped = controller(&kept);
        booted(&stopped).await;
        stopped.close(SessionClose::default()).await;
        assert_eq!(*kept.discards.borrow(), [false]);
        let spoken = fake();
        let talked = controller(&spoken);
        talked.start(Some("안녕"), None, None).unwrap();
        until(|| spoken.prompts.borrow().len() == 1 && idle(&talked)).await;
        talked.close(DISCARD).await;
        assert_eq!(*spoken.discards.borrow(), [false]);
        let slow = FakeAgent::new(FakeAgentInit { open_delay_ms: Some(30), ..Default::default() });
        let typed = controller(&slow);
        typed.start(Some("뜨기 전에"), None, None).unwrap();
        typed.close(DISCARD).await;
        assert_eq!(*slow.discards.borrow(), [false]);
        let past = fake();
        past.replay.replace(vec![past_prompt().into()]);
        let resumed = controller_with(&past, |init| init.start.open = Some(resume("past")));
        resumed.start(None, None, None).unwrap();
        until(|| resumed.status().session_id.as_deref() == Some("past") && started(&resumed)).await;
        resumed.close(DISCARD).await;
        assert_eq!(*past.discards.borrow(), [false]);
    });
}

#[test]
fn 앱_종료의_앞_박자는_사람_줄이_한_번도_없던_세션만_버리며_닫고_프로세스는_내리지_않는다() {
    run(async {
        let blank = fake();
        let untouched = controller(&blank);
        booted(&untouched).await;
        untouched.close_blank().await;
        assert_eq!(*blank.discards.borrow(), [true]);
        assert!(blank.is_running());
        untouched.terminate_now();
        assert!(!blank.is_running());
        let spoken = fake();
        let talked = controller(&spoken);
        talked.start(Some("안녕"), None, None).unwrap();
        until(|| spoken.prompts.borrow().len() == 1 && idle(&talked)).await;
        talked.close_blank().await;
        assert!(!spoken.calls.borrow().iter().any(|call| call == "close"));
        assert!(spoken.is_running());
    });
}

#[test]
fn 글머리의_첨부_파일은_떼어_따로_싣고_그림은_그대로_싣는다() {
    let image = ImageAttachment { id: "i".into(), media_type: "image/png".into(), data: vec![1, 2] };
    let expected =
        PromptInput {
            text: "봐 줘".into(), images: vec![image.clone()], files: vec![PromptFile { path: "/tmp/a.ts".into(), directory: false }], origin: None
        };
    assert_eq!(prompt_input("@\"/tmp/a.ts\"\n\n봐 줘", &[image], None), expected);
}

#[test]
fn 쌓인_글과_끊긴_세션의_글은_보낸_쪽에_결과를_알린다() {
    run(async {
        let agent = fake();
        let release: Deferred<()> = Deferred::new();
        let held = release.clone();
        agent.set_script(move |_, _| {
            let held = held.clone();
            async move {
                held.wait().await;
                Ok(None)
            }
        });
        let live = controller(&agent);
        let told = Rc::new(RefCell::new(Vec::new()));
        let count = Rc::new(Cell::new(0));
        let settle = |name: &'static str| -> PromptSettle {
            let (told, count) = (told.clone(), count.clone());
            Box::new(move |outcome| {
                count.set(count.get() + 1);
                told.borrow_mut().push((name, outcome));
            })
        };
        live.start(Some("첫"), None, Some(settle("첫"))).unwrap();
        until(|| agent.prompts.borrow().len() == 1).await;
        live.send("쌓인 글", Vec::new(), None, Some(settle("거둔 글")));
        live.send("남은 글", Vec::new(), None, Some(settle("남은 글")));
        let first = live.snapshot().queued[0].id.clone();
        live.take_queued(&first).unwrap();
        assert!(told.borrow().iter().any(|(name, outcome)| *name == "거둔 글" && *outcome == PromptOutcome::Dropped));
        agent.exit(1, "");
        live.exited.wait().await;
        until(|| count.get() == 2).await;
        assert!(told.borrow().iter().any(|(name, outcome)| *name == "남은 글" && *outcome == PromptOutcome::Dropped));
        release.resolve(());
        until(|| count.get() == 3).await;
        assert!(told.borrow().iter().any(|(name, outcome)| *name == "첫" && *outcome == PromptOutcome::Accepted));
    });
}
