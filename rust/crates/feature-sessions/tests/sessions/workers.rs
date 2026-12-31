use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use agent_drivers::testing::{CalledTool, McpRequestOptions, PromptScript, call_http_tool, mcp_request};
use agent_drivers::{AgentKind, AgentMcpServer, AgentSessionSpec};
use feature_sessions::{WorkerReply, WorkerTools, WorkerTurnResult, peer_sessions, worker_turn_result};
use jskit::{Value, json, value};
use shared_session::{
    ConsultQuestion, ConversationContent, ConversationItem, DelegatedTask, Notice, NoticeKind, WorkerIsolation, WorkerOutcome, delegated_worker_id,
    new_conversation_item, worker_prompt_display,
};

use crate::support::*;

fn server_in(specs: &RefCell<Vec<AgentSessionSpec>>, index: usize) -> Option<AgentMcpServer> {
    specs.borrow()[index].mcp_servers.iter().find(|server| server.name == "session").cloned()
}

async fn tool_names(world: &World, index: usize) -> Vec<String> {
    let server = server_in(&world.specs, index).unwrap();
    let listing = value!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let body = mcp_request(&server, &listing, McpRequestOptions::default()).await.unwrap().body.unwrap();
    array(&body["result"]["tools"]).iter().map(|tool| text_of(&tool["name"])).collect()
}

fn has(names: &[String], name: &str) -> bool {
    names.iter().any(|other| other == name)
}

fn answers_with(answer: impl Fn(&str) -> &'static str + 'static) -> PromptScript {
    script(move |fake, input| {
        fake.say(&input.session_id, answer(&input.text));
        async {
            working().await;
            Ok(None)
        }
    })
}

fn answers(answer: &'static str) -> AgentPlan {
    AgentPlan::scripted(answers_with(move |_| answer))
}

fn answers_held(answer: &'static str) -> HeldTurns {
    let mut held = held_turns();
    let turn = held.script.clone();
    held.script = Rc::new(move |fake, input| {
        fake.say(&input.session_id, answer);
        turn(fake, input)
    });
    held
}

fn plan_held(world: &World, held: &HeldTurns) {
    world.plan(AgentPlan::scripted(held.script.clone()));
}

fn calling(world: &World, starts: &'static str, tool: &'static str, args: Value) -> (PromptScript, Rc<RefCell<Option<CalledTool>>>) {
    let reply: Rc<RefCell<Option<CalledTool>>> = Rc::default();
    let (specs, answered) = (world.specs.clone(), reply.clone());
    let script = script(move |fake, input| {
        let (specs, answered, args) = (specs.clone(), answered.clone(), args.clone());
        async move {
            if !input.text.starts_with(starts) {
                return Ok(None);
            }
            let name = format!("mcp__session__{tool}");
            fake.update(&input.session_id, value!({ "sessionUpdate": "tool_call", "toolCallId": "d1", "name": name, "status": "pending", "rawInput": {} }));
            let server = server_in(&specs, 0);
            let called = call_http_tool(server.as_ref(), tool, args, None).await?;
            answered.replace(Some(called));
            Ok(None)
        }
    });
    (script, reply)
}

fn row(world: &World, id: &str) -> Value {
    sessions(world).into_iter().find(|session| session["id"] == id).unwrap_or_default()
}

fn task(title: &str, prompt: &str) -> DelegatedTask {
    DelegatedTask { title: title.to_owned(), prompt: prompt.to_owned(), agent: None, model: None, isolation: None }
}

fn task_for(agent: AgentKind, title: &str, prompt: &str) -> DelegatedTask {
    DelegatedTask { agent: Some(agent), ..task(title, prompt) }
}

async fn delegate(world: &World, id: &str, task: DelegatedTask) -> WorkerReply {
    world.module.workers.delegate(Some(id.to_owned()), task).await
}

fn worker_of(reply: &WorkerReply) -> String {
    delegated_worker_id(Some(&reply.text)).unwrap_or_else(|| panic!("no worker in {reply:?}"))
}

async fn start_worker(world: &World, id: &str, task: DelegatedTask) -> String {
    worker_of(&delegate(world, id, task).await)
}

async fn refusal(world: &World, id: &str, task: DelegatedTask) -> String {
    let reply = delegate(world, id, task).await;
    assert!(!reply.ok, "{reply:?}");
    reply.text
}

fn prompts(agent: &agent_drivers::testing::FakeAgent) -> usize {
    agent.prompts.borrow().len()
}

fn peers_of(world: &World) -> Rc<dyn feature_sessions::PeerSessions> {
    peer_sessions(world.engine.clone(), world.host.clients.clone(), Some(world.module.workers.clone()))
}

fn listed(world: &World, fields: &[&str]) -> Value {
    pick(&world.list()["groups"][0]["rows"], fields)
}

fn last_user(items: &[Value]) -> Value {
    items.iter().rfind(|item| item["content"]["kind"] == "user").unwrap().clone()
}

#[test]
fn 맡긴_일은_고른_에이전트의_일꾼_탭에서_돌고_그_답이_맡긴_세션에_새_턴으로_돌아온다() {
    run(async {
        let world = make_world().await;
        let args = value!({ "title": "검토", "prompt": "src/a.ts 를 검토해 주십시오.", "agent": "agy" });
        let (script, reply) = calling(&world, "agy 에게", "delegate", args);
        let parent = open_tab_with(&world, "alpha", AgentPlan::scripted(script)).await;
        world.session(&parent.id).set_custom_title(Some("조율".to_owned()));
        let held = answers_held("문제 없습니다.");
        plan_held(&world, &held);
        world.submit(&parent.id, "agy 에게 검토를 맡겨 줘").await;
        until(|| reply.borrow().is_some()).await;
        let reply = reply.take().unwrap();
        assert!(!reply.is_error);
        let worker_id = delegated_worker_id(Some(&reply.text)).unwrap();
        let worker = world.session(&worker_id);
        assert_eq!(worker.agent(), AgentKind::Agy);
        assert_eq!(worker.worker_of().as_deref(), Some(&parent.id[..]));
        let spec = world.spec(1);
        assert_eq!((spec.agent, &spec.cwd), (AgentKind::Agy, &world.folder("alpha")));
        assert_eq!(live(&world)["focusedSessionID"], parent.id);
        let worker_agent = world.last_agent();
        until(|| prompts(&worker_agent) == 1).await;
        let first = prompt_text(&worker_agent, 0);
        assert_contains(&first, &format!("(\"조율\", id {})", parent.id));
        assert_ends(&first, "\n\nsrc/a.ts 를 검토해 주십시오.");
        synced(&world, &worker_id).await;
        let shown = model_items(&worker);
        let asked = shown.iter().find(|item| item["content"]["kind"] == "user").unwrap();
        assert_eq!(asked["content"], value!({ "kind": "user", "text": "↪ 조율 에서 맡긴 일: src/a.ts 를 검토해 주십시오." }));
        assert!(worker.controller.is_app_turn(&id_of(asked)));
        assert_eq!(head(&world, &worker_id)["title"], "검토");
        turns_done(&world, &parent.id, &parent.agent, 1).await;
        until(|| row(&world, &parent.id)["backgroundRunning"] == 1).await;
        assert_holds(&row(&world, &worker_id), value!({ "parentID": parent.id, "agent": "agy" }));
        held.release();
        until(|| prompts(&parent.agent) == 2).await;
        let result = prompt_text(&parent.agent, 1);
        assert_eq!(result, format!("Result from worker session \"검토\" (id {worker_id}, agent agy) — finished:\n\n문제 없습니다."));
        turns_done(&world, &parent.id, &parent.agent, 2).await;
        let session = world.session(&parent.id);
        let shown = last_user(&model_items(&session));
        assert_eq!(shown["content"], value!({ "kind": "user", "text": "↩ 검토 결과: 문제 없습니다." }));
        assert!(session.controller.is_app_turn(&id_of(&shown)));
        until(|| row(&world, &parent.id)["backgroundRunning"].is_null()).await;
        assert_eq!(worker_prompt_display(&result).as_deref(), Some("↩ 검토 결과: 문제 없습니다."));
        assert_eq!(worker_prompt_display(&first).as_deref(), Some("↪ 조율 에서 맡긴 일: src/a.ts 를 검토해 주십시오."));
    });
}

#[test]
fn 일을_맡긴_세션이_다른_에이전트의_모델로_갈아타도_일꾼의_끝은_갈아탄_세션에_돌아온다_넘겨받은_앞_대화와_함께() {
    run(async {
        let world = make_world().await;
        let parent = talk(&world, "sid-boss", "일을 나눠서 하자").await;
        let held = answers_held("검토를 마쳤습니다.");
        plan_held(&world, &held);
        let started = delegate(&world, &parent.id, task_for(AgentKind::Claude, "검토", "src/a.ts 를 검토해 주십시오.")).await;
        assert!(started.ok);
        let worker_id = worker_of(&started);
        let worker = world.session(&worker_id);
        until(|| prompts(&world.agent(1)) == 1).await;
        let next = switch_to_agy_with(&world, &parent.id, Switch { others: 1, ..Default::default() }).await;
        assert_eq!(worker.worker_of().as_ref(), Some(&next));
        assert_eq!(world.module.workers.outstanding(&world.session(&next)), 1);
        held.release();
        let boss = world.agent(2);
        until(|| prompts(&boss) == 1).await;
        let prompt = prompt_text(&boss, 0);
        assert_starts(&prompt, "<previous-conversation>");
        assert_contains(&prompt, "## User\n\n일을 나눠서 하자");
        assert_ends(&prompt, &format!("Result from worker session \"검토\" (id {worker_id}, agent claude) — finished:\n\n검토를 마쳤습니다."));
        turns_done(&world, &next, &boss, 1).await;
        assert_eq!(shown_users(&items(&world, &next).await), [said("일을 나눠서 하자", true), said("↩ 검토 결과: 검토를 마쳤습니다.", false)]);
    });
}

#[test]
fn agy_세션도_같은_길로_claude_에게_맡긴다_에이전트를_고르지_않으면_제_에이전트다() {
    run(async {
        let world = make_world().await;
        let id = open_agy_tab(&world).await;
        world.plan(answers("구현했습니다."));
        world.plan(answers("저도 했습니다."));
        let to_claude = delegate(&world, &id, task_for(AgentKind::Claude, "구현", "함수를 구현해 주십시오.")).await;
        assert!(to_claude.ok);
        assert_eq!(world.session(&worker_of(&to_claude)).agent(), AgentKind::Claude);
        let same = start_worker(&world, &id, task("둘째", "같은 일을 해 주십시오.")).await;
        assert_eq!(world.session(&same).agent(), AgentKind::Agy);
        until(|| prompts(&world.agent(0)) == 2).await;
        let mut results: Vec<String> = texts(&world.agent(0)).iter().map(|text| text.split("\n\n").nth(1).unwrap().to_owned()).collect();
        results.sort();
        assert_eq!(results, ["구현했습니다.", "저도 했습니다."]);
        let lines = peers_of(&world).list(Some(&id), 20);
        let columns: Vec<Vec<&str>> =
            lines.iter().map(|line| line.split('\t').skip(2).enumerate().filter(|(index, _)| *index != 1).map(|(_, part)| part).collect()).collect();
        assert_eq!(columns, [["claude", "idle", "your worker"], ["agy", "idle", "your worker"]]);
    });
}

#[test]
fn 일꾼은_다시_맡기지_못하고_한_세션이_돌리는_일꾼_수에는_한도가_있다() {
    run(async {
        let world = make_world().await;
        let parent = open_tab(&world).await;
        change_settings(&world, |settings| settings.session_worker_limit = 1).await;
        let held = answers_held("하는 중");
        plan_held(&world, &held);
        let worker_id = start_worker(&world, &parent.id, task_for(AgentKind::Agy, "하나", "일 하나")).await;
        booted(&world, &worker_id).await;
        let parent_tools = tool_names(&world, 0).await;
        assert!(["delegate", "stop_worker", "consult", "send_message"].iter().all(|name| has(&parent_tools, name)), "{parent_tools:?}");
        let worker_tools = tool_names(&world, 1).await;
        assert!(has(&worker_tools, "consult"));
        assert!(!has(&worker_tools, "delegate"));
        assert!(!has(&worker_tools, "stop_worker"));
        assert_contains(&world.spec(0).system_prompt_append.unwrap(), "mcp__session__delegate");
        let rules = world.spec(1).system_prompt_append.unwrap();
        assert_contains(&rules, "Task from another session");
        assert_lacks(&rules, "mcp__session__delegate");
        assert_contains(&refusal(&world, &worker_id, task("되맡기기", "다시 맡긴다")).await, "cannot delegate further");
        let before = world.agent_count();
        assert_contains(&refusal(&world, &parent.id, task("둘", "일 둘")).await, "limit");
        assert_eq!(world.agent_count(), before);
        held.release();
        until(|| prompts(&parent.agent) == 1).await;
        world.plan(answers("둘째 끝"));
        assert!(delegate(&world, &parent.id, task("둘", "일 둘")).await.ok);
    });
}

#[test]
fn 다시_건_말의_끝도_돌려주고_사람이_일꾼_탭에서_직접_건_턴의_끝은_돌려주지_않는다() {
    run(async {
        let world = make_world().await;
        let parent = open_tab(&world).await;
        world.plan(AgentPlan::scripted(answers_with(|text| match text {
            text if text.contains("다시") => "둘째 답",
            text if text.contains("사람") => "사람에게 한 답",
            _ => "첫 답",
        })));
        let worker_id = start_worker(&world, &parent.id, task("조사", "조사해 주십시오.")).await;
        until(|| prompts(&parent.agent) == 1).await;
        assert_ends(&prompt_text(&parent.agent, 0), "finished:\n\n첫 답");
        turns_done(&world, &parent.id, &parent.agent, 1).await;
        let worker_agent = world.agent(1);
        world.submit(&worker_id, "사람이 묻는다").await;
        turns_done(&world, &worker_id, &worker_agent, 2).await;
        settle().await;
        assert_eq!(prompts(&parent.agent), 1);
        assert!(peers_of(&world).send(Some(&parent.id), &worker_id, "다시 봐 주십시오").ok);
        until(|| row(&world, &parent.id)["backgroundRunning"] == 1 || prompts(&parent.agent) == 2).await;
        until(|| prompts(&parent.agent) == 2).await;
        assert_ends(&prompt_text(&parent.agent, 1), "finished:\n\n둘째 답");
    });
}

#[test]
fn 멈춘_일꾼의_끝은_돌려주지_않는다_제_일꾼만_멈춘다() {
    run(async {
        let world = make_world().await;
        let parent = open_tab(&world).await;
        let other = open_tab_in(&world, "soguem").await;
        let held = answers_held("하다 만 답");
        plan_held(&world, &held);
        let worker_id = start_worker(&world, &parent.id, task("긴 일", "오래 걸리는 일")).await;
        let worker_agent = world.last_agent();
        until(|| prompts(&worker_agent) == 1).await;
        let workers = &world.module.workers;
        assert!(!workers.stop(Some(&other.id), &worker_id).ok);
        assert_eq!(workers.stop(Some(&parent.id), &worker_id), WorkerReply::done("Stopped. The worker session stays open for the user."));
        until(|| worker_agent.cancelled.get() == 1).await;
        turns_done(&world, &worker_id, &worker_agent, 1).await;
        settle().await;
        assert_eq!(prompts(&parent.agent), 0);
        assert!(world.session(&worker_id).is_running());
        assert!(row(&world, &parent.id)["backgroundRunning"].is_null());
    });
}

#[test]
fn 맡긴_세션이_닫혔으면_돌려줄_곳이_없다_일꾼은_여느_세션으로_남는다_내려간_일꾼은_그_끝을_알린다() {
    run(async {
        let world = make_world().await;
        let parent = open_tab(&world).await;
        let held = answers_held("답");
        plan_held(&world, &held);
        let orphan = start_worker(&world, &parent.id, task("남는 일", "일")).await;
        until(|| prompts(&world.agent(1)) == 1).await;
        world.call("sessions.close", value!({ "id": parent.id })).await;
        held.release();
        turns_done(&world, &orphan, &world.agent(1), 1).await;
        settle().await;
        assert!(world.session(&orphan).is_running());

        let second = open_tab_in(&world, "soguem").await;
        plan_held(&world, &held_turns());
        let dying = start_worker(&world, &second.id, task("죽는 일", "일")).await;
        let dying_agent = world.last_agent();
        until(|| prompts(&dying_agent) == 1).await;
        world.call("sessions.close", value!({ "id": dying })).await;
        until(|| prompts(&second.agent) == 1).await;
        assert_contains(&prompt_text(&second.agent, 0), &format!("(id {dying}, agent claude) — ended:"));
    });
}

#[test]
fn 맡긴_일의_끝을_기다리는_세션은_세션_상한이_내리지_않는다() {
    run(async {
        let world = make_world_with(WorldInit { session_cap: Some(2), ..Default::default() }).await;
        let parent = open_tab(&world).await;
        let held = answers_held("답");
        plan_held(&world, &held);
        delegate(&world, &parent.id, task("일", "일")).await;
        until(|| prompts(&world.agent(1)) == 1).await;
        open_tab_in(&world, "soguem").await;
        jskit::rt::sleep(60).await;
        assert!(world.session(&parent.id).is_running());
        held.release();
        until(|| prompts(&parent.agent) == 1).await;
    });
}

#[test]
fn 일꾼은_맡긴_세션의_권한_모드로_뜬다_계획_모드의_세션이_맡기면_기본_모드다() {
    run(async {
        let world = make_world().await;
        let parent = open_tab(&world).await;
        let mode = |id: &str| head(&world, id)["status"]["permissionMode"].clone();
        world.call("session.setPermissionMode", value!({ "id": parent.id, "value": "acceptEdits" })).await;
        until(|| mode(&parent.id) == "acceptEdits").await;
        world.engine.permission_modes.remember(&format!("{}\nagy", world.folder("alpha")), "bypassPermissions").unwrap();
        world.plan(answers("끝"));
        let edits = start_worker(&world, &parent.id, task_for(AgentKind::Agy, "편집", "일")).await;
        booted(&world, &edits).await;
        assert!(config_changes(&world.agent(1)).contains(&changed("mode", "acceptEdits")));
        assert!(!world.spec(1).skip_permissions);
        until(|| prompts(&parent.agent) == 1).await;
        turns_done(&world, &parent.id, &parent.agent, 1).await;

        world.call("session.setPermissionMode", value!({ "id": parent.id, "value": "plan" })).await;
        until(|| mode(&parent.id) == "plan").await;
        world.plan(answers("끝"));
        let planned = start_worker(&world, &parent.id, task("계획", "일")).await;
        booted(&world, &planned).await;
        assert!(!config_changes(&world.agent(2)).iter().any(|(id, _)| id == "mode"));
        assert_eq!(mode(&planned), "default");
    });
}

#[test]
fn 앱이_닫혀_있으면_일꾼의_첫_턴과_돌려줄_결과를_앱이_붙을_때까지_미룬다() {
    run(async {
        let world = make_world_with(WorldInit { unattended: true, ..Default::default() }).await;
        let parent = open_tab(&world).await;
        world.plan(answers("답"));
        let started = delegate(&world, &parent.id, task("일", "일")).await;
        assert!(started.ok);
        assert_contains(&started.text, "Queued");
        booted(&world, &worker_of(&started)).await;
        settle().await;
        assert_eq!(prompts(&world.agent(1)), 0);
        attach_window(&world);
        until(|| prompts(&world.agent(1)) == 1).await;
        until(|| prompts(&parent.agent) == 1).await;
    });
}

#[test]
fn 세션_간_메시지를_받지_않는_폴더에는_일꾼을_띄우지_않고_레포가_아닌_폴더에서는_worktree_일꾼을_띄우지_않는다() {
    run(async {
        let world = make_world().await;
        let parent = open_tab(&world).await;
        let before = world.agent_count();
        let isolated = DelegatedTask { isolation: Some(WorkerIsolation::Worktree), ..task("격리", "일") };
        assert_contains(&refusal(&world, &parent.id, isolated).await, "git 저장소가 아니라");
        let settings = at(&[&world.folder("alpha"), ".claude"]);
        make_folder(&settings);
        fs::write(at(&[&settings, "settings.json"]), json::stringify(&value!({ "crossSessionInbound": "refuse" }))).unwrap();
        assert_contains(&refusal(&world, &parent.id, task("거절", "일")).await, "crossSessionInbound");
        assert_eq!(world.agent_count(), before);
        assert!(row(&world, &parent.id)["backgroundRunning"].is_null());
    });
}

#[test]
fn 목록은_일꾼을_맡긴_세션_아래에_세우고_앱을_다시_켜도_그_관계가_남는다_이어_연_일꾼은_일꾼으로_뜨고_다시_건_말의_끝을_돌려준다() {
    run(async {
        let first = make_world().await;
        let parent = talk(&first, "sid-parent", "조율하자").await;
        let held = answers_held("답");
        first.plan(AgentPlan::id("sid-worker").script(held.script.clone()));
        let worker_id = start_worker(&first, &parent.id, task_for(AgentKind::Agy, "일꾼", "일")).await;
        until(|| prompts(&first.agent(1)) == 1).await;
        synced(&first, &worker_id).await;
        let status = |field: &str| listed(&first, &[field])[0].clone();
        until(|| array(&listed(&first, &["key"])).len() == 2 && status("statusLabel") == "맡긴 일 1개 진행 중").await;
        let (parent_key, worker_key) = (format!("live:{}", parent.id), format!("live:{worker_id}"));
        assert_eq!(
            listed(&first, &["key", "parentKey", "indicator", "meta"]),
            value!([[parent_key, null, "working", null], [worker_key, parent_key, "working", "Antigravity"]])
        );
        held.release();
        until(|| prompts(&parent.agent) == 2).await;
        turns_done(&first, &parent.id, &parent.agent, 2).await;
        until(|| status("indicator") == "none").await;

        let second = make_world_on(&first.store).await;
        let kept = |world: &World| listed(world, &["key", "parentKey"]);
        assert_eq!(kept(&second), value!([["past:sid-parent", null], ["past:sid-worker", "past:sid-parent"]]));
        let resume = |session_id: &str| second.call("sessions.resumePast", value!({ "sessionID": session_id, "cwd": second.folder("alpha") }));
        second.plan(AgentPlan::id("sid-worker").script(answers_with(|_| "다시 한 답")));
        let worker = id_of(&resume("sid-worker").await);
        booted(&second, &worker).await;
        assert_eq!(second.session(&worker).agent(), AgentKind::Agy);
        assert_eq!(second.session(&worker).worker_of().as_deref(), Some("sid-parent"));
        assert!(!has(&tool_names(&second, 0).await, "delegate"));
        let worker_key = format!("live:{worker}");
        assert_eq!(kept(&second), value!([["past:sid-parent", null], [worker_key, "past:sid-parent"]]));
        second.plan(AgentPlan::id("sid-parent"));
        let resumed = id_of(&resume("sid-parent").await);
        booted(&second, &resumed).await;
        let resumed_key = format!("live:{resumed}");
        assert_eq!(kept(&second), value!([[resumed_key, null], [worker_key, resumed_key]]));
        assert!(peers_of(&second).send(Some(&resumed), &worker, "다시 봐 주십시오").ok);
        until(|| prompts(&second.agent(1)) == 1).await;
        assert_ends(&prompt_text(&second.agent(1), 0), "finished:\n\n다시 한 답");
    });
}

#[test]
fn 세션_도구의_절차_스킬_팩은_세션_탭_모듈이_싣는다_일꾼에게도_싣고_레포에_없으면_싣지_않는다() {
    run(async {
        let bare = make_world().await;
        open_tab(&bare).await;
        assert!(bare.spec(0).packs.is_empty());

        let (_held, workspace) = temp("sessions-pack-");
        let pack = at(&[&workspace, "soguem", "server", "packs", "soguem-sessions"]);
        make_folder(&pack);
        let world = make_world_with(WorldInit { workspace: Some(workspace), ..Default::default() }).await;
        let parent = open_tab(&world).await;
        world.plan(answers("끝"));
        delegate(&world, &parent.id, task_for(AgentKind::Agy, "일", "일")).await;
        let packs: Vec<Vec<String>> = world.specs.borrow().iter().map(|spec| spec.packs.clone()).collect();
        assert_eq!(packs, [[pack.clone()], [pack]]);
        change_settings(&world, |settings| settings.packs_off = vec!["soguem-sessions".to_owned()]).await;
        open_tab_in(&world, "soguem").await;
        assert!(world.specs.borrow().last().unwrap().packs.is_empty());
    });
}

fn item(content: ConversationContent) -> Rc<ConversationItem> {
    Rc::new(new_conversation_item(shared_base::new_id(), content))
}

fn assistant(text: &str) -> ConversationContent {
    ConversationContent::Assistant { text: text.to_owned(), is_streaming: false }
}

fn notice(kind: NoticeKind, text: &str) -> Rc<ConversationItem> {
    item(ConversationContent::Notice { notice: Notice { kind, text: text.to_owned() } })
}

#[test]
fn 일꾼의_턴이_끝난_꼴_답_멈춤_오류를_마지막_사람_줄_뒤의_본_대화에서_읽는다() {
    let user = item(ConversationContent::User { text: "일".to_owned() });
    let nested = new_conversation_item(shared_base::new_id(), assistant("하위 에이전트의 글"));
    let nested = Rc::new(ConversationItem { parent_tool_use_id: Some("t1".to_owned()), ..nested });
    let ended = |outcome: WorkerOutcome, text: &str| WorkerTurnResult { outcome, text: text.to_owned() };
    assert_eq!(
        worker_turn_result(&[item(assistant("지난 답")), user.clone(), nested, item(assistant("첫 문단")), item(assistant("둘째 문단"))]),
        ended(WorkerOutcome::Finished, "첫 문단\n\n둘째 문단")
    );
    assert_eq!(
        worker_turn_result(&[user.clone(), item(assistant("하다 만 답")), notice(NoticeKind::Interrupted, "중단했습니다.")]),
        ended(WorkerOutcome::Stopped, "하다 만 답")
    );
    assert_eq!(worker_turn_result(&[user, notice(NoticeKind::Error, "한도 초과")]), ended(WorkerOutcome::Failed, "[Error] 한도 초과"));
}

#[test]
fn 묻기_세션을_띄우지_않고_도구_없는_런_한_번으로_다른_에이전트의_답을_그_호출의_결과로_받는다() {
    run(async {
        let world = make_world().await;
        let (script, reply) = calling(&world, "", "consult", value!({ "prompt": "이 설계가 맞습니까?", "agent": "agy" }));
        let asker = open_tab_with(&world, "alpha", AgentPlan::scripted(script)).await;
        world.plan(answers("대체로 맞습니다."));
        world.submit(&asker.id, "agy 에게 물어봐 줘").await;
        until(|| reply.borrow().is_some()).await;
        let reply = reply.take().unwrap();
        assert_eq!((&reply.text[..], reply.is_error), ("Answer from Antigravity:\n\n대체로 맞습니다.", false));
        let spec = world.specs.borrow().last().unwrap().clone();
        assert_eq!((spec.agent, spec.no_builtin_tools, spec.packs.len()), (AgentKind::Agy, true, 0));
        assert_ne!(spec.cwd, world.folder("alpha"));
        assert_contains(&spec.system_prompt_append.unwrap(), "You have no tools");
        assert_eq!(texts(&world.last_agent()), ["이 설계가 맞습니까?"]);
        assert_eq!(pick(&live(&world)["sessions"], &["id"]), value!([asker.id]));
        let again = ConsultQuestion { prompt: "다시 묻는다".to_owned(), agent: None, model: None };
        assert_eq!(world.module.workers.consult(Some(asker.id.clone()), again, None).await, WorkerReply::refused("Claude ended without a text answer."));
    });
}
