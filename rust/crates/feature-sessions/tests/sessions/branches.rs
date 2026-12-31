use std::fs;

use agent_drivers::testing::{FakeAgentInit, FakeMcpAction, FakeOpenKind};
use agent_drivers::{
    AgentInspectTopic, AgentKind, BackgroundTaskState, BackgroundTaskUpdate, FileRewind, ForkPoint, InspectRow, InspectSection, McpAction, McpServerState,
    McpSignIn, SessionAbilities,
};
use jskit::{Value, err, json, value};
use shared_session::EarlierSession;

use crate::support::*;

fn user_texts(items: &[Value]) -> Vec<String> {
    shown_users(items).into_iter().map(|(text, _)| text).collect()
}

fn forking(session_id: &str) -> AgentPlan {
    AgentPlan::with(FakeAgentInit { session_id: Some(session_id.to_owned()), fork: true, ..Default::default() }).script(answering())
}

fn able(session_id: &str, abilities: SessionAbilities) -> AgentPlan {
    AgentPlan::with(FakeAgentInit { session_id: Some(session_id.to_owned()), abilities, ..Default::default() })
}

fn forking_agy() -> AgentPlan {
    AgentPlan::with(FakeAgentInit { config_options: Some(vec![agy_model()]), fork: true, ..Default::default() }).script(answering())
}

fn message(update: &str, text: &str, message_id: &str) -> Value {
    value!({ "sessionUpdate": update, "content": { "type": "text", "text": text }, "messageId": message_id })
}

async fn say(world: &World, tab: &Tab, text: &str, turns: usize) {
    world.submit(&tab.id, text).await;
    turns_done(world, &tab.id, &tab.agent, turns).await;
}

async fn rewind_points(world: &World, id: &str) -> Vec<Value> {
    array(&world.call("session.rewindPoints", value!({ "id": id })).await)
}

async fn point_of(world: &World, id: &str, text: &str) -> String {
    let points = rewind_points(world, id).await;
    text_of(&points.iter().find(|point| point["text"] == text).unwrap()["itemID"])
}

async fn preview(world: &World, id: &str, item_id: &str) -> Value {
    world.call("session.rewindPreview", value!({ "id": id, "itemID": item_id })).await
}

fn rewind_args(id: &str, item_id: &str, scope: &str) -> Value {
    value!({ "id": id, "itemID": item_id, "scope": scope })
}

async fn replaced(world: &World, id: &str) -> String {
    until(|| matches!(&sessions(world)[..], [only] if only["id"] != id)).await;
    let next = id_of(&sessions(world)[0]);
    booted(world, &next).await;
    next
}

async fn draft_returned(world: &World, id: &str) -> Value {
    until(|| world.composer(id).len() == 1).await;
    world.composer(id)[0]["draft"].clone()
}

#[test]
fn 가르기를_알린_에이전트의_fork_는_원본_그대로_갈라_새_탭에서_이어_연다_원본은_그대로_돈다() {
    run(async {
        let world = make_world().await;
        let tab = open_tab_with(&world, "alpha", forking("sid-fork")).await;
        say(&world, &tab, "첫 요청", 1).await;
        world.plan(AgentPlan::replaying(vec![message("user_message_chunk", "첫 요청", "u-1")]));
        world.submit(&tab.id, "/fork").await;
        until(|| sessions(&world).len() == 2).await;
        let next = sessions(&world)[1].clone();
        let next_id = id_of(&next);
        booted(&world, &next_id).await;
        assert_eq!(*tab.agent.forks.borrow(), [None]);
        let opened = world.agent(1).opens.borrow()[0].clone();
        assert_eq!((opened.kind, opened.session_id.as_deref()), (FakeOpenKind::Load, Some("fork-1")));
        assert_eq!(next["title"], "첫 요청 (갈래)");
        assert_eq!(live(&world)["focusedSessionID"], next_id);
        assert!(world.session(&tab.id).is_running());
        assert_eq!(texts(&tab.agent), ["첫 요청"]);
    });
}

#[test]
fn 가르기를_알리지_않은_에이전트는_앞_대화를_글로_넘겨받은_새_세션이_된다() {
    run(async {
        let world = make_world().await;
        let tab = talk(&world, "sid-plain", "첫 요청").await;
        world.call("session.fork", value!({ "id": tab.id })).await;
        until(|| sessions(&world).len() == 2).await;
        let next = Tab { id: id_of(&sessions(&world)[1]), agent: world.agent(1) };
        booted(&world, &next.id).await;
        assert_eq!(next.agent.opens.borrow()[0].kind, FakeOpenKind::New);
        say(&world, &next, "다르게 해 보자", 1).await;
        let prompt = prompt_text(&next.agent, 0);
        assert_contains(&prompt, "<previous-conversation>");
        assert_contains(&prompt, "## User\n\n첫 요청");
        let shown = items(&world, &next.id).await;
        assert_eq!(user_texts(&shown), ["첫 요청", "다르게 해 보자"]);
        let carried: Vec<String> = shown.iter().filter(|item| item["carried"] == true).map(|item| text_of(&item["content"]["kind"])).take(2).collect();
        assert_eq!(carried, ["user", "notice"]);
    });
}

#[test]
fn 대화_되감기는_그_메시지_앞까지_갈라_갈아탄다_원본_탭은_닫히고_그_메시지는_새_탭의_입력란으로_돌아온다() {
    run(async {
        let world = make_world().await;
        let tab = open_tab_with(&world, "alpha", forking("sid-rewind")).await;
        say(&world, &tab, "첫 요청", 1).await;
        say(&world, &tab, "둘째 요청", 2).await;
        let points = Value::Array(rewind_points(&world, &tab.id).await);
        assert_eq!(pick(&points, &["text", "code"]), value!([["둘째 요청", false], ["첫 요청", false]]));
        let second = text_of(&points[0]["itemID"]);
        assert_eq!(preview(&world, &tab.id, &second).await, value!({ "turns": 1, "native": true }));
        assert_contains(&world.refused("session.rewind", rewind_args(&tab.id, &second, "both")).await, "되돌릴 코드 상태가 없습니다");
        assert!(tab.agent.forks.borrow().is_empty());

        world.plan(AgentPlan::replaying(vec![message("user_message_chunk", "첫 요청", "u-1"), message("agent_message_chunk", "답", "msg-1")]));
        world.call("session.rewind", rewind_args(&tab.id, &second, "conversation")).await;
        let next = Tab { id: replaced(&world, &tab.id).await, agent: world.agent(1) };
        assert_eq!(*tab.agent.forks.borrow(), [Some(ForkPoint::Turn(1))]);
        assert!(world.engine.session(&tab.id).is_none());
        assert_eq!(user_texts(&items(&world, &next.id).await), ["첫 요청"]);
        assert_eq!(draft_returned(&world, &next.id).await, "둘째 요청");
        say(&world, &next, "셋째 요청", 1).await;
        let replayed = point_of(&world, &next.id, "첫 요청").await;
        assert_eq!(preview(&world, &next.id, &replayed).await, value!({ "turns": 2, "native": true }));
    });
}

#[test]
fn 다른_에이전트의_모델로_갈아탄_세션도_되감는다_갈아탄_뒤의_첫_메시지는_앞_대화를_다시_넘겨받고_갈아타기_전의_메시지는_그_앞까지만_넘겨받는다() {
    run(async {
        let world = make_world().await;
        let tab = talk(&world, "sid-before", "첫 요청").await;
        say(&world, &tab, "둘째 요청", 2).await;
        let switch = Switch { init: FakeAgentInit { fork: true, ..Default::default() }, script: Some(answering()), ..Default::default() };
        let agy = Tab { id: switch_to_agy_with(&world, &tab.id, switch).await, agent: world.agent(1) };
        say(&world, &agy, "셋째 요청", 1).await;
        let points = Value::Array(rewind_points(&world, &agy.id).await);
        assert_eq!(pick(&points, &["text"]), value!(["셋째 요청", "둘째 요청", "첫 요청"]));
        let third = text_of(&points[0]["itemID"]);
        assert_eq!(preview(&world, &agy.id, &third).await, value!({ "turns": 1, "native": false }));
        world.plan(forking_agy());
        world.call("session.rewind", rewind_args(&agy.id, &third, "conversation")).await;
        let again = Tab { id: replaced(&world, &agy.id).await, agent: world.agent(2) };
        assert!(agy.agent.forks.borrow().is_empty());
        assert_eq!(again.agent.opens.borrow()[0].kind, FakeOpenKind::New);
        assert_eq!(shown_users(&items(&world, &again.id).await), [said("첫 요청", true), said("둘째 요청", true)]);
        let before = EarlierSession { session_id: "sid-before".to_owned(), agent: AgentKind::Claude, cwd: world.folder("alpha") };
        assert_eq!(world.session(&again.id).earlier, [before]);
        assert_eq!(draft_returned(&world, &again.id).await, "셋째 요청");
        say(&world, &again, "셋째 요청을 고쳐서", 1).await;
        let prompt = prompt_text(&again.agent, 0);
        assert_starts(&prompt, "<previous-conversation>");
        assert_contains(&prompt, "## User\n\n둘째 요청");
        assert_lacks(&prompt, "셋째 요청\n");

        let earlier = point_of(&world, &again.id, "둘째 요청").await;
        world.plan(forking_agy());
        world.call("session.rewind", rewind_args(&again.id, &earlier, "conversation")).await;
        let back = Tab { id: replaced(&world, &again.id).await, agent: world.agent(3) };
        assert_eq!(shown_users(&items(&world, &back.id).await), [said("첫 요청", true)]);
        assert!(world.session(&back.id).earlier.is_empty());
        say(&world, &back, "둘째 요청을 고쳐서", 1).await;
        let prompt = prompt_text(&back.agent, 0);
        assert_contains(&prompt, "## User\n\n첫 요청");
        assert_lacks(&prompt, "## User\n\n둘째 요청");
    });
}

#[test]
fn 갈아탄_뒤_말을_걸기_전에_세션을_다시_띄워도_앞_대화와_넘겨줄_글을_그대로_든다() {
    run(async {
        let world = make_world().await;
        let tab = talk(&world, "sid-reload-carry", "다시 띄우기 전의 대화").await;
        let agy = switch_to_agy(&world, &tab.id).await;
        world.plan(AgentPlan::configs(vec![agy_model()]));
        world.submit(&agy, "/reload-plugins").await;
        until(|| world.agent_count() == 3).await;
        let reopened = Tab { id: replaced(&world, &agy).await, agent: world.agent(2) };
        assert_eq!(reopened.agent.opens.borrow()[0].kind, FakeOpenKind::New);
        assert_eq!(shown_users(&items(&world, &reopened.id).await), [said("다시 띄우기 전의 대화", true)]);
        world.module.publish_live();
        let other = make_world_on(&world.store).await;
        assert_eq!(pick(&live(&other)["dormant"], &["sessionID"]), value!(["sid-reload-carry"]));
        say(&world, &reopened, "이제 이어서", 1).await;
        let prompt = prompt_text(&reopened.agent, 0);
        assert_eq!(prompt.matches("<previous-conversation>").count(), 1);
        assert_contains(&prompt, "## User\n\n다시 띄우기 전의 대화");
        assert_ends(&prompt, "이제 이어서");
    });
}

#[test]
fn 앱의_지점이_없는_메시지는_에이전트의_지점으로_코드를_되돌린다() {
    run(async {
        let world = make_world().await;
        let abilities = SessionAbilities { file_rewind: true, ..Default::default() };
        let init = FakeAgentInit { session_id: Some("sid-agent-rewind".to_owned()), fork: true, abilities, ..Default::default() };
        let tab = open_tab_with(&world, "alpha", AgentPlan::with(init).script(answering())).await;
        say(&world, &tab, "첫 요청", 1).await;
        say(&world, &tab, "둘째 요청", 2).await;
        let cwd = world.session(&tab.id).cwd();
        let inside = |name: &str| at(&[&cwd, name]);
        tab.agent.file_rewind.replace(Some(FileRewind {
            can_rewind: true,
            files: vec![inside("src/a.ts"), "/elsewhere/b.ts".to_owned(), inside("new.ts"), inside("gone.ts")],
            removed: Some(vec![inside("new.ts")]),
            restored: Some(vec![inside("gone.ts")]),
            insertions: Some(12),
            deletions: Some(3),
            error: None,
        }));
        let points = Value::Array(rewind_points(&world, &tab.id).await);
        assert_eq!(pick(&points, &["text", "code"]), value!([["둘째 요청", true], ["첫 요청", true]]));
        let second = text_of(&points[0]["itemID"]);
        assert_eq!(
            preview(&world, &tab.id, &second).await,
            value!({
                "turns": 1, "native": true,
                "changes": [
                    { "path": "src/a.ts", "status": "modified" }, { "path": "/elsewhere/b.ts", "status": "modified" },
                    { "path": "new.ts", "status": "added" }, { "path": "gone.ts", "status": "deleted" },
                ],
                "stat": { "insertions": 12, "deletions": 3 },
            })
        );
        world.call("session.rewind", rewind_args(&tab.id, &second, "code")).await;
        let rewound: Vec<(ForkPoint, bool)> = tab.agent.file_rewinds.borrow().iter().map(|rewind| (rewind.point.clone(), rewind.dry_run)).collect();
        assert_eq!(rewound, [(ForkPoint::Turn(1), true), (ForkPoint::Turn(1), false)]);
        assert!(noticed(&world, &tab.id, "코드를 그 지점으로 되돌렸습니다 · 파일 4개"));
        tab.agent.file_rewind.replace(None);
        assert_contains(&world.refused("session.rewind", rewind_args(&tab.id, &second, "code")).await, "지점이 없습니다");
    });
}

#[test]
fn 백그라운드_작업의_출력은_출력_끝을_읽어_주는_연결에_먼저_묻는다() {
    run(async {
        let world = make_world().await;
        let tab = open_tab_with(&world, "alpha", able("sid-task-output", SessionAbilities { task_output: true, ..Default::default() })).await;
        tab.agent.background_task(BackgroundTaskUpdate {
            id: "b1".to_owned(),
            title: Some("tick".to_owned()),
            state: Some(BackgroundTaskState::Running),
            backgrounded: Some(true),
            ..Default::default()
        });
        let session = world.session(&tab.id);
        until(|| session.controller.snapshot().background.len() == 1).await;
        let asked = value!({ "id": tab.id, "taskID": "b1" });
        tab.agent.task_outputs.borrow_mut().insert("b1".to_owned(), "tick 1\ntick 2\n".to_owned());
        assert_eq!(world.call("session.backgroundOutput", asked.clone()).await, value!({ "text": "tick 1\ntick 2\n" }));
        tab.agent.task_output_truncated.set(true);
        assert_eq!(world.call("session.backgroundOutput", asked.clone()).await, value!({ "text": "tick 1\ntick 2\n", "truncated": true }));
        tab.agent.task_outputs.borrow_mut().clear();
        assert_eq!(world.call("session.backgroundOutput", asked).await, value!({ "text": "" }));
    });
}

#[test]
fn reload_plugins_는_다시_읽기를_알린_연결이면_세션을_내리지_않고_그_자리에서_한다() {
    run(async {
        let world = make_world().await;
        let tab = open_tab_with(&world, "alpha", able("sid-reload", SessionAbilities { reload: true, ..Default::default() })).await;
        world.submit(&tab.id, "/reload-plugins").await;
        until(|| noticed(&world, &tab.id, "플러그인 1개를 다시 읽었습니다")).await;
        assert_eq!(tab.agent.reloads.get(), 1);
        assert_eq!(world.agent_count(), 1);
        let _ = tab.agent.reload_outcome.replace(Err(err!("턴이 도는 중에는 다시 읽지 못합니다.")));
        world.submit(&tab.id, "/reload-plugins").await;
        until(|| noticed(&world, &tab.id, "다시 읽지 못했습니다 · 턴이 도는 중에는 다시 읽지 못합니다.")).await;
    });
}

#[test]
fn 프로젝트_mcp_서버의_승인_거부는_떠_있는_세션에도_바로_건다_못_걸면_다음_세션부터라고_알린다() {
    run(async {
        let world = make_world().await;
        let servers = value!({ "mcpServers": { "probe": { "command": "x" }, "other": { "command": "y" } } });
        fs::write(at(&[&world.folder("alpha"), ".mcp.json"]), json::stringify(&servers)).unwrap();
        let tab = open_tab_with(&world, "alpha", able("sid-mcp-approval", SessionAbilities { mcp_control: true, ..Default::default() })).await;
        let session = world.session(&tab.id);
        let approvals = || {
            let mut pending = array(&json::to_value(&session.controller.snapshot().pending));
            pending.retain(|pending| pending["kind"] == "mcpApproval");
            pending
        };
        until(|| approvals().len() == 2).await;
        let answer = |server: &str, choice: &str| {
            let request_id = approvals().iter().find(|pending| pending["server"] == server).unwrap()["requestID"].clone();
            world.call("session.mcpApproval", value!({ "id": tab.id, "requestID": request_id, "choice": choice }))
        };
        answer("probe", "reject").await;
        until(|| noticed(&world, &tab.id, "「probe」을(를) 사용하지 않도록 거부했습니다. 이 세션에도 바로 적용했습니다.")).await;
        assert_eq!(*tab.agent.mcp_actions.borrow(), [FakeMcpAction { action: McpAction::Disable, server: "probe".to_owned() }]);
        tab.agent.mcp_failing.replace(Some("other".to_owned()));
        answer("other", "use").await;
        until(|| noticed(&world, &tab.id, "「other」을(를) 사용하도록 허용했습니다. 다음 세션부터 적용됩니다.")).await;
    });
}

#[test]
fn mcp_인증이_필요한_서버에는_인증_줄이_서고_고르면_연결이_연_로그인_주소를_브라우저로_연다() {
    run(async {
        let world = make_world().await;
        let tab = open_tab_with(&world, "alpha", able("sid-mcp-signin", SessionAbilities { mcp_control: true, ..Default::default() })).await;
        let state = |name: &str, status: &str, detail: Option<&str>| McpServerState {
            name: name.to_owned(),
            status: status.to_owned(),
            detail: detail.map(str::to_owned),
        };
        tab.agent.mcp_server_states.replace(vec![state("plugin:cf:cf", "needs-auth", Some("plugin")), state("linear", "connected", None)]);
        let sign_in = |url: &str, reconnects: bool| _ = tab.agent.mcp_sign_in.replace(Some(McpSignIn { url: Some(url.to_owned()), reconnects }));
        let panel = value!({ "id": tab.id, "panel": "mcp" });
        let rows = |row: Option<&str>| {
            let mut args = panel.clone();
            if let Some(row) = row {
                args["row"] = value!(row);
            }
            let asked = world.call("session.panel", args);
            async move { asked.await["rows"].clone() }
        };
        let (cf, linear) = (Some("server:plugin%3Acf%3Acf"), Some("server:linear"));
        let listed = array(&pick(&rows(None).await, &["title", "trailing"]));
        assert_eq!(listed[..2], [value!(["plugin:cf:cf", "인증 필요"]), value!(["linear", "연결됨"])]);
        assert_eq!(pick(&rows(cf).await, &["title"]), value!(["다시 연결", "끄기"]));
        sign_in("https://mcp.example.com/authorize?state=s", true);
        assert_eq!(pick(&rows(cf).await, &["title"]), value!(["인증", "다시 연결", "끄기"]));
        assert_eq!(pick(&rows(linear).await, &["title"]), value!(["다시 연결", "끄기"]));
        let choose = || world.call("session.panelAction", value!({ "id": tab.id, "panel": "mcp", "rowID": "signin:plugin%3Acf%3Acf" }));
        assert_eq!(choose().await, value!({ "kind": "openURL", "url": "https://mcp.example.com/authorize?state=s" }));
        assert_eq!(*tab.agent.mcp_sign_ins.borrow(), ["plugin:cf:cf"]);
        assert!(noticed(&world, &tab.id, "MCP 서버 plugin:cf:cf · 브라우저에서 로그인을 마치면 이 세션에 붙습니다."));
        sign_in("http://127.0.0.1:9000/authorize", true);
        assert_eq!(choose().await, value!({ "kind": "copy", "text": "http://127.0.0.1:9000/authorize" }));
        sign_in("https://claude.ai/settings/connectors", false);
        choose().await;
        assert!(noticed(&world, &tab.id, "연결을 마친 뒤 /mcp 에서 「다시 연결」을 고르세요."));
    });
}

fn section(title: &str, row: &str, detail: Option<&str>, trailing: &str) -> Vec<InspectSection> {
    let row = InspectRow { title: row.to_owned(), detail: detail.map(str::to_owned), trailing: Some(trailing.to_owned()) };
    vec![InspectSection { title: title.to_owned(), rows: vec![row] }]
}

#[test]
fn 세션_정보_카드와_권한_훅_패널은_세션이_스스로_아는_줄을_제_줄_뒤에_붙인다() {
    run(async {
        let world = make_world().await;
        let tab = open_tab_with(&world, "alpha", able("sid-inspect", SessionAbilities { inspect: true, ..Default::default() })).await;
        tab.agent.inspected.replace(
            [
                (AgentInspectTopic::Status, section("에이전트가 알린 것", "CLI 판", None, "2.1.332")),
                (AgentInspectTopic::Permissions, section("설정 파일 밖의 규칙", "허용 · Bash(git push:*)", None, "이 세션")),
                (AgentInspectTopic::Hooks, section("플러그인과 세션의 훅", "PostToolUse (Edit)", Some("검증"), "plug")),
            ]
            .into(),
        );
        world.submit(&tab.id, "/status").await;
        let cards = || -> Vec<Value> {
            snapshot_items(&world, &tab.id).iter().filter(|item| item["content"]["kind"] == "card").map(|item| item["content"]["card"].clone()).collect()
        };
        until(|| cards().iter().any(|card| card["loading"] != true)).await;
        let card = cards().remove(0);
        assert_eq!((&card["command"], &card["title"]), (&value!("/status"), &value!("세션 정보")));
        let sections = array(&card["sections"]);
        let headings: Vec<&Value> = sections.iter().map(|section| &section["heading"]).take(2).collect();
        assert_eq!(headings, ["세션", "환경"]);
        let rows_under = |heading: &str| array(&sections.iter().find(|section| section["heading"] == heading).unwrap()["rows"]);
        assert!(rows_under("세션").contains(&value!({ "label": "세션 ID", "value": "sid-inspect", "copy": true })));
        assert_eq!(rows_under("에이전트가 알린 것"), [value!({ "label": "CLI 판", "value": "2.1.332" })]);
        assert_eq!(pick(&sections.last().unwrap()["rows"], &["label"]), value!(["도는 판", "검증한 판"]));
        assert_holds(&card["actions"][0], value!({ "kind": "copy", "label": "세션 정보 복사" }));
        assert!(texts(&tab.agent).is_empty());

        let permissions = array(&world.call("session.panel", value!({ "id": tab.id, "panel": "permissions" })).await["rows"]);
        assert_eq!(
            permissions.iter().find(|row| row["id"] == "seen:agent:0"),
            Some(&value!({ "id": "seen:agent:0", "title": "허용 · Bash(git push:*)", "trailing": "이 세션", "enabled": false }))
        );
        let hooks = array(&world.call("session.panel", value!({ "id": tab.id, "panel": "hooks" })).await["rows"]);
        assert_eq!(
            hooks.last(),
            Some(&value!({ "id": "seen:agent:0", "title": "PostToolUse (Edit)", "detail": "검증", "trailing": "plug", "enabled": false }))
        );
    });
}

#[test]
fn btw_는_도구_없는_런에_대화를_실어_묻고_답을_곁가지_대화에만_남긴다_본_세션에는_아무것도_보내지_않는다() {
    run(async {
        let world = make_world().await;
        let tab = talk(&world, "sid-aside", "배포는 목요일이야").await;
        world.plan(AgentPlan::scripted(script(|fake, input| async move {
            fake.say(&input.session_id, "목요일입니다.");
            Ok(None)
        })));
        let reply = world.submit(&tab.id, "/btw 배포가 언제였지?").await;
        assert_eq!(reply, value!({ "kind": "sideQuestion", "question": "배포가 언제였지?" }));
        until(|| world.agent_count() == 2 && world.agent(1).prompts.borrow().len() == 1).await;
        let asked = prompt_text(&world.agent(1), 0);
        assert_contains(&asked, "## User\n\n배포는 목요일이야");
        assert_contains(&asked, "<side-question>");
        assert_ends(&asked, "배포가 언제였지?\n</side-question>");
        assert!(world.spec(1).no_builtin_tools);
        let session = world.session(&tab.id);
        let asides = || json::to_value(&session.head().asides);
        until(|| asides()[0]["answer"] == "목요일입니다.").await;
        assert_eq!(pick(&asides(), &["question"]), value!(["배포가 언제였지?"]));
        assert!(!has_notice(&snapshot_items(&world, &tab.id), "info", |_| true));
        assert_eq!(texts(&tab.agent), ["배포는 목요일이야"]);
        assert_eq!(user_texts(&items(&world, &tab.id).await), ["배포는 목요일이야"]);
    });
}

#[test]
fn 곁가지_질문을_가진_연결의_btw_는_그_세션에_바로_묻는다_따로_띄우지_않는다() {
    run(async {
        let world = make_world().await;
        let tab = open_tab_with(&world, "alpha", able("sid-aside-native", SessionAbilities { side_question: true, ..Default::default() })).await;
        say(&world, &tab, "배포는 목요일이야", 1).await;
        let session = world.session(&tab.id);
        let answered = |index: usize, answer: &str| json::to_value(&session.head().asides)[index]["answer"] == answer;
        tab.agent.side_answer.replace(Some("목요일입니다.".to_owned()));
        world.submit(&tab.id, "/btw 배포가 언제였지?").await;
        until(|| answered(0, "목요일입니다.")).await;
        assert_eq!(*tab.agent.asked.borrow(), ["배포가 언제였지?"]);
        tab.agent.side_answer.replace(Some("오후 세 시입니다.".to_owned()));
        world.call("session.aside", value!({ "id": tab.id, "question": "몇 시에?" })).await;
        until(|| answered(1, "오후 세 시입니다.")).await;
        assert_eq!(tab.agent.asked.borrow()[1], "Earlier in this side thread:\n\nQ: 배포가 언제였지?\nA: 목요일입니다.\n\nNow answer this follow-up: 몇 시에?");
        world.call("session.aside.clear", value!({ "id": tab.id })).await;
        assert!(session.head().asides.is_none());
        assert_eq!(world.agent_count(), 1);
        assert_eq!(texts(&tab.agent), ["배포는 목요일이야"]);
    });
}

#[test]
fn export_는_대화를_마크다운으로_내보낸다() {
    run(async {
        let world = make_world().await;
        let tab = talk(&world, "sid-export", "내보낼 대화").await;
        assert_eq!(world.submit(&tab.id, "/export").await, value!({ "kind": "panel", "panel": "export" }));
        world.call("session.panelAction", value!({ "id": tab.id, "panel": "export", "rowID": "save" })).await;
        let exported = || snapshot_items(&world, &tab.id).iter().map(|item| notice_text(item).to_owned()).find(|text| text.starts_with("대화를 내보냈습니다"));
        until(|| exported().is_some()).await;
        let notice = exported().unwrap();
        let (_, path) = notice.split_once("· ").unwrap();
        assert_starts(path, &at(&[&world.root, "home", "Downloads"]));
        assert_contains(&fs::read_to_string(path).unwrap(), "## 사람\n\n내보낼 대화");
    });
}
