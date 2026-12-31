use agent_drivers::AgentKind;
use agent_drivers::testing::{FakeCall, FakeOpenKind, FakeToolStep, planner, ran_command, tool_step, user_input, write_agy_conversation};
use jskit::rt;
use jskit::{Value, value};

use crate::support::*;

fn dormant(world: &World) -> Vec<String> {
    let label = |hit: &Value| format!("{}:{}:{}", text_of(&hit["sessionID"]), text_of(&hit["title"]), text_of(&hit["directoryLabel"]));
    array(&live(world)["dormant"]).iter().map(label).collect()
}

fn archived(world: &World, field: &str) -> Value {
    pick(&live(world)["archived"], &[field])
}

fn row_keys(world: &World) -> Vec<String> {
    let rows = |group: &Value| array(&group["rows"]);
    array(&world.list()["groups"]).iter().flat_map(rows).map(|row| text_of(&row["key"])).collect()
}

fn live_key(tab: &Tab) -> String {
    format!("live:{}", tab.id)
}

async fn make_world_beside(first: &World) -> World {
    make_world_with(WorldInit { store: Some(first.store.clone()), workspace: Some(first.workspace.clone()), ..Default::default() }).await
}

fn kinds(items: &[Value]) -> Vec<String> {
    items.iter().map(|item| text_of(&item["content"]["kind"])).collect()
}

fn loaded(world: &World, session_id: &str) {
    let agent = world.agent(0);
    let opens = agent.opens.borrow();
    let first = &opens[0];
    assert_eq!((first.kind, first.session_id.as_deref(), &first.at), (FakeOpenKind::Load, Some(session_id), &None));
    assert_eq!(first.cwd, Some(world.folder("alpha")));
}

async fn agy_talk() -> (World, String) {
    let world = make_world().await;
    let id = open_agy_tab(&world).await;
    world.submit(&id, "agy 대화").await;
    turns_done(&world, &id, &world.agent(0), 1).await;
    world.module.publish_live();
    let session_id = world.agent(0).session_id();
    (world, session_id)
}

#[test]
fn 열려_있던_세션은_휴면_행으로_돌아오고_닫았던_세션과_빈_세션은_돌아오지_않는다_이어_열면_기록을_받는다() {
    run(async {
        let first = make_world().await;
        talk(&first, "sid-kept", "남길 대화").await;
        let closed = talk(&first, "sid-closed", "닫을 대화").await;
        first.call("sessions.close", value!({ "id": closed.id })).await;
        open_tab(&first).await;
        assert!(dormant(&first).is_empty());

        let second = make_world_on(&first.store).await;
        assert_eq!(dormant(&second), ["sid-kept:남길 대화:alpha"]);
        assert_eq!(second.agent_count(), 0);

        second.plan(AgentPlan::replaying(vec![user_said("남길 대화"), agent_said("네")]));
        let id = id_of(&second.call("sessions.resumePast", value!({ "sessionID": "sid-kept", "cwd": second.folder("alpha") })).await);
        assert!(dormant(&second).is_empty());
        loaded(&second, "sid-kept");
        booted(&second, &id).await;
        assert_eq!(kinds(&items(&second, &id).await), ["user", "assistant"]);
        assert_eq!(dormant(&make_world_on(&second.store).await).len(), 1);
    });
}

#[test]
fn 저장소가_읽지_못한_휴면_세션의_대화는_이어_열지_않고_읽는다_에이전트를_맨몸으로_잠깐_띄워_기록을_받고_내린다() {
    run(async {
        let first = make_world().await;
        talk(&first, "sid-read", "읽을 대화").await;
        let second = make_world_on(&first.store).await;
        second.plan(AgentPlan::replaying(vec![user_said("읽을 대화"), agent_said("네")]));
        let asked = value!({ "sessionID": "sid-read", "cwd": second.folder("alpha") });
        let read = second.call("sessions.transcript", asked.clone()).await;
        assert_eq!(kinds(&array(&read["items"])), ["user", "assistant"]);
        assert_eq!(read["head"]["phase"]["kind"], "exited");
        assert_eq!(read["head"]["title"], "읽을 대화");
        let reader = second.agent(0);
        loaded(&second, "sid-read");
        let spec = second.spec(0);
        assert!(spec.bare && spec.packs.is_empty() && spec.mcp_servers.is_empty());
        assert!(texts(&reader).is_empty());
        until(|| !running(&reader)).await;
        assert_eq!(live(&second)["sessions"], value!([]));
        assert_eq!(dormant(&second).len(), 1);
        second.call("sessions.transcript", asked).await;
        assert_eq!(second.agent_count(), 1);
    });
}

#[test]
fn 휴면_행은_그_세션의_에이전트로_이어_연다() {
    run(async {
        let (first, session_id) = agy_talk().await;
        let second = make_world_on(&first.store).await;
        second.call("sessions.resumePast", value!({ "sessionID": session_id, "cwd": second.folder("alpha") })).await;
        assert_eq!(second.spec(0).agent, AgentKind::Agy);
    });
}

#[test]
fn 디스크의_기록이_읽히는_휴면_세션은_에이전트를_띄우지_않고_읽는다_저장소가_그_에이전트의_기록을_옮긴다() {
    run(async {
        let (first, session_id) = agy_talk().await;
        let second = make_world_on(&first.store).await;
        let call = FakeCall::new("call-1", "run_command", value!({ "CommandLine": "bun test" }));
        write_agy_conversation(
            &at(&[&second.root, "home", ".gemini", "antigravity-cli"]),
            &session_id,
            &[
                user_input("agy 대화"),
                planner(Some("돌려 본다"), Some("돌려 보겠습니다")),
                tool_step(&call, FakeToolStep { result: Some("3 pass".to_owned()), payload: Some(ran_command(0)), ..Default::default() }),
            ],
        );
        let read = second.call("sessions.transcript", value!({ "sessionID": session_id, "cwd": second.folder("alpha") })).await;
        assert_eq!(kinds(&array(&read["items"])), ["user", "thinking", "assistant", "tool"]);
        assert_holds(
            &read["items"][3]["content"]["call"],
            value!({ "name": "run_command", "kind": "execute", "state": "succeeded", "facts": { "command": "bun test" }, "result": "3 pass" }),
        );
        assert_eq!(read["head"]["phase"]["kind"], "exited");
        assert_eq!(second.agent_count(), 0);
        assert!(second.specs.borrow().is_empty());
        assert_eq!(dormant(&second).len(), 1);
    });
}

#[test]
fn 보관하면_프로세스를_내리고_보관함에_남는다_다음_실행에도_보관함이고_풀면_휴면으로_돌아간다() {
    run(async {
        let first = make_world().await;
        let Tab { id, agent } = talk(&first, "sid-archive", "보관할 대화").await;
        first.call("sessions.archive", value!({ "id": id })).await;
        until(|| !running(&agent)).await;
        assert_eq!(live(&first)["sessions"], value!([]));
        assert_eq!(archived(&first, "sessionID"), value!(["sid-archive"]));

        let second = make_world_on(&first.store).await;
        assert!(dormant(&second).is_empty());
        assert_eq!(archived(&second, "title"), value!(["보관할 대화"]));
        second.call("sessions.unarchive", value!({ "sessionID": "sid-archive" })).await;
        assert_eq!(dormant(&second), ["sid-archive:보관할 대화:alpha"]);
        assert_eq!(live(&second)["archived"], value!([]));
    });
}

#[test]
fn 목록은_탭_휴면_세션을_폴더로_묶어_낸다_행이_할_수_있는_것도_싣는다() {
    run(async {
        let first = make_world().await;
        talk(&first, "sid-dormant", "지난 대화").await;
        let second = make_world_beside(&first).await;
        let Tab { id, .. } = talk(&second, "sid-open", "지금 대화").await;
        let state = second.list();
        assert_eq!(state["view"], value!({ "groupBy": "folder", "sortBy": "activity", "status": "active" }));
        assert_eq!(pick(&state["groups"], &["title", "directory"]), value!([["alpha", server_data::sys::real_path(&second.folder("alpha")).unwrap()]]));
        let rows = &state["groups"][0]["rows"];
        assert_eq!(pick(rows, &["key"]), value!([format!("live:{id}"), "past:sid-dormant"]));
        assert_holds(
            &rows[0],
            value!({ "target": { "kind": "live", "id": id }, "sessionID": "sid-open", "indicator": "none", "statusLabel": "대기", "liveID": id }),
        );
        assert_eq!(rows[0]["actions"], value!(["rename", "pin", "markUnread", "fork", "reveal", "archive", "close"]));
        assert_holds(&rows[1], value!({ "target": { "kind": "past" }, "statusLabel": "휴면", "actions": ["pin", "reveal", "archive", "close"] }));
    });
}

#[test]
fn 최근_활동은_턴을_시작할_때만_줄을_바꾼다_일하는_세션의_글로는_자리가_움직이지_않는다() {
    run(async {
        let world = make_world().await;
        let older = talk(&world, "sid-older", "먼저 연 대화").await;
        rt::sleep(5).await;
        let newer = talk(&world, "sid-newer", "나중에 연 대화").await;
        assert_eq!(row_keys(&world), [live_key(&newer), live_key(&older)]);
        for tab in [&older, &newer] {
            tab.agent.set_script(|_, _| async {
                working().await;
                Ok(None)
            });
        }

        world.submit(&older.id, "다음 질문").await;
        until(|| row_keys(&world).first() == Some(&live_key(&older))).await;
        rt::sleep(5).await;
        world.submit(&newer.id, "다른 질문").await;
        until(|| row_keys(&world).first() == Some(&live_key(&newer))).await;

        turns_done(&world, &older.id, &older.agent, 2).await;
        let item_count = head(&world, &older.id)["itemCount"].as_i64().unwrap();
        older.agent.say("sid-older", "파일을 읽는 중입니다");
        older.agent.update("sid-older", value!({ "sessionUpdate": "agent_thought_chunk", "content": { "type": "text", "text": "이어서 고친다" } }));
        until(|| head(&world, &older.id)["itemCount"].as_i64().unwrap() > item_count).await;
        settle().await;
        assert_eq!(row_keys(&world), [live_key(&newer), live_key(&older)]);
    });
}

#[test]
fn 고정하면_고정_묶음에_서고_다음_실행에도_고정이다_보관하면_풀린다() {
    run(async {
        let first = make_world().await;
        let tab = talk(&first, "sid-pin", "고정할 대화").await;
        first.call("sessions.pin", value!({ "sessionID": "sid-pin", "pinned": true })).await;
        let pinned = first.list()["pinned"].clone();
        assert_eq!(pick(&pinned, &["key"]), value!([live_key(&tab)]));
        assert!(array(&pinned[0]["actions"]).contains(&value!("unpin")));
        assert!(row_keys(&first).is_empty());
        first.call("session.rename", value!({ "id": tab.id, "title": "고친 제목" })).await;
        until(|| first.list()["pinned"][0]["title"] == "고친 제목").await;

        let second = make_world_beside(&first).await;
        assert_eq!(pick(&second.list()["pinned"], &["key"]), value!(["past:sid-pin"]));
        assert_eq!(second.call("sessions.archive", value!({ "sessionID": "sid-pin" })).await, Value::Null);
        assert_eq!(second.list()["pinned"], value!([]));
        second.call("sessions.unarchive", value!({ "sessionID": "sid-pin" })).await;
        assert_eq!(second.list()["pinned"], value!([]));
        assert_eq!(row_keys(&second), ["past:sid-pin"]);
    });
}

#[test]
fn 읽지_않음으로_표시하면_그_세션이_확인하지_않은_것으로_선다_다시_보면_풀린다() {
    run(async {
        let world = make_world().await;
        let Tab { id, .. } = talk(&world, "sid-unread", "읽을 대화").await;
        let unseen = || world.engine.attention.state().unseen.contains(&id);
        world.engine.attention.focus(true);
        world.engine.attention.view("screen", Some(&id));
        assert!(!unseen());
        world.engine.attention.view("screen", None);
        world.call("sessions.markUnread", value!({ "id": id })).await;
        assert!(unseen());
        world.engine.attention.view("screen", Some(&id));
        assert!(!unseen());
    });
}

#[test]
fn 대화가_시작되기_전의_탭은_고정할_수_없다() {
    run(async {
        let world = make_world().await;
        let tab = open_tab(&world).await;
        assert_eq!(world.list()["groups"][0]["rows"][0]["actions"], value!(["rename", "reveal", "close"]));
        assert_contains(&world.refused("sessions.pin", value!({ "sessionID": "nope", "pinned": true })).await, "대화를 시작한 세션만");
        assert_eq!(world.list()["groups"][0]["rows"][0]["key"], value!(live_key(&tab)));
    });
}

#[test]
fn 보기는_사람마다_하나이고_다음_실행에도_남는다_reset_이면_기본값() {
    run(async {
        let first = make_world().await;
        talk(&first, "sid-view", "보기").await;
        first.call("sessions.list.view", value!({ "view": { "groupBy": "state" } })).await;
        first.call("sessions.list.view", value!({ "view": { "sortBy": "name" } })).await;
        assert_holds(&first.list(), value!({ "view": { "groupBy": "state", "sortBy": "name", "status": "active" }, "filtered": true }));
        assert_eq!(pick(&first.list()["groups"], &["title"]), value!(["검토 대기"]));

        let second = make_world_beside(&first).await;
        assert_eq!(second.list()["view"], value!({ "groupBy": "state", "sortBy": "name", "status": "active" }));
        assert_eq!(pick(&second.list()["groups"], &["title"]), value!(["완료"]));
        second.call("sessions.list.view", value!({ "reset": true })).await;
        assert_holds(&second.list(), value!({ "view": { "groupBy": "folder", "sortBy": "activity", "status": "active" }, "filtered": false }));
        second.call("sessions.list.view", value!({ "view": { "status": "archived" } })).await;
        assert_eq!(second.list()["groups"], value!([]));
    });
}

#[test]
fn 묶음을_통째로_보관한다_고정한_세션은_그대로다() {
    run(async {
        let first = make_world().await;
        talk(&first, "sid-a", "하나").await;
        talk(&first, "sid-b", "둘").await;
        talk(&first, "sid-kept", "고정").await;
        first.call("sessions.pin", value!({ "sessionID": "sid-kept", "pinned": true })).await;
        let group = first.list()["groups"][0].clone();
        assert_eq!(group["archivable"], 2);
        assert_eq!(first.call("sessions.archiveGroup", value!({ "groupKey": group["key"] })).await, value!({ "archived": 2 }));
        assert!(row_keys(&first).is_empty());
        assert_eq!(pick(&first.list()["pinned"], &["sessionID"]), value!(["sid-kept"]));
        let mut shelf: Vec<String> = array(&archived(&first, "sessionID")).iter().map(text_of).collect();
        shelf.sort();
        assert_eq!(shelf, ["sid-a", "sid-b"]);
        assert_contains(&first.refused("sessions.archiveGroup", value!({ "groupKey": "folder:/nowhere" })).await, "묶음을 찾지 못했습니다");
    });
}

#[test]
fn 휴면_행을_치우면_다음_실행에도_돌아오지_않는다() {
    run(async {
        let first = make_world().await;
        talk(&first, "sid-kept", "남길 대화").await;
        let second = make_world_on(&first.store).await;
        second.call("sessions.dormant.dismiss", value!({ "sessionID": "sid-kept" })).await;
        assert!(dormant(&second).is_empty());
        assert!(dormant(&make_world_on(&second.store).await).is_empty());
    });
}
