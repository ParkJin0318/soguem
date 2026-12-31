use agent_drivers::AgentKind;
use agent_drivers::testing::{FakeAgentInit, FakeOpenKind, FakeSessionError, planner, user_input, write_agy_conversation};
use jskit::{Value, value};
use shared_session::EarlierSession;

use crate::support::*;

fn dormant(world: &World) -> Value {
    pick(&live(world)["dormant"], &["sessionID", "agent"])
}

async fn only_agent(world: &World, agent: &str) -> String {
    until(|| sessions(world).len() == 1 && sessions(world)[0]["agent"] == agent).await;
    let next = id_of(&sessions(world)[0]);
    booted(world, &next).await;
    next
}

#[test]
fn 다른_에이전트의_모델을_고르면_그_에이전트로_갈아탄다_대화가_없던_세션은_닫고_치던_글을_넘긴다() {
    run(async {
        let world = make_world().await;
        let Tab { id, .. } = open_tab(&world).await;
        observe_agy(&world);
        world.plan(AgentPlan::configs(vec![agy_model()]));
        world.call("session.setModel", value!({ "id": id, "value": "agy:gemini-3.8-flash", "carry": { "draft": "치던 글" } })).await;
        let next = only_agent(&world, "agy").await;
        assert!(world.engine.session(&id).is_none());
        assert_eq!(live(&world)["focusedSessionID"], value!(next));
        let spec = world.spec(1);
        assert_eq!(spec.agent, AgentKind::Agy);
        assert_eq!(spec.cwd, world.folder("alpha"));
        assert_eq!(spec.executable, world.host.settings().agy_executable);
        assert_eq!(world.agent(1).spec().unwrap().system_prompt_append, spec.system_prompt_append);
        assert_eq!(config_changes(&world.agent(1)), [changed("model", "gemini-3.8-flash")]);
        assert_holds(&head(&world, &next), value!({ "agent": "agy", "capabilities": { "ultrathinkKeyword": false } }));
        world.call("session.items", value!({ "id": next })).await;
        until(|| world.composer(&next).len() == 1).await;
        assert_eq!(world.composer(&next), [value!({ "draft": "치던 글" })]);
        world.plan(AgentPlan::configs(vec![agy_model()]));
        open_tab_in(&world, "soguem").await;
        assert_eq!(world.spec(2).agent, AgentKind::Agy);
    });
}

#[test]
fn 대화가_있는_세션에서_다른_에이전트의_모델을_고르면_같은_자리에서_갈아탄다_앞_대화를_화면에_잇고_모델에는_글로_넘겨준다() {
    run(async {
        let world = make_world().await;
        let Tab { id, .. } = talk(&world, "sid-keep", "남길 대화").await;
        observe_agy(&world);
        until(|| array(&head(&world, &id)["models"]["groups"]).len() == 2).await;
        world.call("session.setPermissionMode", value!({ "id": id, "value": "plan" })).await;
        until(|| head(&world, &id)["status"]["permissionMode"] == "plan").await;
        let title = head(&world, &id)["title"].clone();
        let before = world.engine.activity(&id);
        let next = switch_to_agy_with(&world, &id, Switch { draft: Some("치던 글"), ..Default::default() }).await;
        assert!(world.engine.session(&id).is_none());
        until(|| !running(&world.agent(0))).await;
        assert_eq!(live(&world)["focusedSessionID"], value!(next));
        assert_holds(&head(&world, &next), value!({ "agent": "agy", "title": title }));
        assert_eq!(world.engine.activity(&next), before);
        assert!(config_changes(&world.agent(1)).contains(&changed("mode", "plan")));
        let carried = items(&world, &next).await;
        assert_eq!(shown_users(&carried), [said("남길 대화", true)]);
        assert_holds(
            &carried.last().unwrap()["content"],
            value!({
                "kind": "notice",
                "notice": { "kind": "info", "text": "Gemini 4 Neon 모델로 이어 갑니다. 앞 대화 1턴은 다음 메시지와 함께 맥락으로 전달됩니다." },
            }),
        );
        assert!(!has_notice(&carried, "ended", |_| true));
        until(|| world.composer(&next).len() == 1).await;
        assert_eq!(world.composer(&next), [value!({ "draft": "치던 글" })]);
        world.submit(&next, "이어서 해 줘").await;
        let agent = world.agent(1);
        turns_done(&world, &next, &agent, 1).await;
        let prompt = prompt_text(&agent, 0);
        assert!(prompt.starts_with("<previous-conversation>"));
        assert_contains(&prompt, "## User\n\n남길 대화");
        assert!(prompt.ends_with("이어서 해 줘"));
        assert_eq!(shown_users(&items(&world, &next).await), [said("남길 대화", true), said("이어서 해 줘", false)]);
        world.submit(&next, "하나 더").await;
        turns_done(&world, &next, &agent, 2).await;
        assert_eq!(prompt_text(&agent, 1), "하나 더");
    });
}

#[test]
fn 턴이_도는_중에는_다른_에이전트의_모델로_갈아타지_않는다_도는_턴을_말없이_끊지_않는다() {
    run(async {
        let world = make_world().await;
        let held = held_turns();
        let Tab { id, agent } = open_tab_with(&world, "alpha", AgentPlan::scripted(held.script.clone())).await;
        observe_agy(&world);
        world.submit(&id, "오래 걸리는 일").await;
        until(|| held.open() == 1).await;
        world.call("session.setModel", value!({ "id": id, "value": "agy:gemini-4-neon" })).await;
        until(|| snapshot_items(&world, &id).iter().any(|item| notice_text(item).starts_with("응답이 끝난 뒤에 이 모델로 바꿀 수 있습니다"))).await;
        assert_eq!(pick(&live(&world)["sessions"], &["agent"]), value!(["claude"]));
        assert_eq!(agent.cancelled.get(), 0);
        held.release();
        turns_done(&world, &id, &agent, 1).await;
    });
}

#[test]
fn 갈아탄_에이전트가_뜨지_못하면_앞_세션을_되살린다_그_대화를_이어_열고_까닭을_남긴다() {
    run(async {
        let world = make_world().await;
        let Tab { id, .. } = talk(&world, "sid-revert", "지킬 대화").await;
        observe_agy(&world);
        world.plan(AgentPlan::with(FakeAgentInit {
            config_options: Some(vec![agy_model()]),
            new_session_error: Some(FakeSessionError { code: -32000, message: "auth required".to_owned() }),
            ..Default::default()
        }));
        world.plan(AgentPlan::replaying(vec![user_said("지킬 대화"), agent_said("네")]));
        world.call("session.setModel", value!({ "id": id, "value": "agy:gemini-4-neon", "carry": { "draft": "치던 글" } })).await;
        until(|| world.agent_count() == 3 && sessions(&world).len() == 1 && sessions(&world)[0]["agent"] == "claude").await;
        let restored = id_of(&sessions(&world)[0]);
        booted(&world, &restored).await;
        assert_ne!(restored, id);
        {
            let agent = world.agent(2);
            let opens = agent.opens.borrow();
            assert_eq!((opens[0].kind, opens[0].session_id.as_deref()), (FakeOpenKind::Load, Some("sid-revert")));
        }
        assert_eq!(live(&world)["focusedSessionID"], value!(restored));
        let shown = items(&world, &restored).await;
        assert_eq!(shown_users(&shown), [said("지킬 대화", false)]);
        assert!(has_notice(&shown, "error", |text| text.starts_with("Gemini 4 Neon 모델로 세션을 띄우지 못해 앞 세션으로 돌아왔습니다 · ")));
        world.module.publish_live();
        assert_eq!(dormant(&make_world_on(&world.store).await), value!([["sid-revert", "claude"]]));
    });
}

#[test]
fn 갈아탄_세션의_행_말을_걸기_전에는_앞_세션의_행을_딛고_서고_말을_걸면_새_세션의_행이_그_자리를_잇는다() {
    run(async {
        let first = make_world().await;
        let Tab { id, .. } = talk(&first, "sid-row", "고정한 대화").await;
        first.call("sessions.pin", value!({ "sessionID": "sid-row", "pinned": true })).await;
        let next = switch_to_agy(&first, &id).await;
        let pinned = first.list()["pinned"].clone();
        assert_eq!(pick(&pinned, &["key", "sessionID"]), value!([[format!("live:{next}"), "sid-row"]]));
        let actions = array(&pinned[0]["actions"]);
        assert!(actions.contains(&value!("unpin")) && actions.contains(&value!("archive")));
        let restarted = make_world_on(&first.store).await;
        assert_eq!(dormant(&restarted), value!([["sid-row", "claude"]]));
        assert_eq!(pick(&restarted.list()["pinned"], &["key"]), value!(["past:sid-row"]));
        first.submit(&next, "이어서").await;
        turns_done(&first, &next, &first.agent(1), 1).await;
        first.module.publish_live();
        let session_id = first.agent(1).session_id();
        assert_eq!(pick(&first.list()["pinned"], &["key", "sessionID"]), value!([[format!("live:{next}"), session_id]]));
        let later = make_world_on(&first.store).await;
        assert_eq!(dormant(&later), value!([[session_id, "agy"]]));
        assert_eq!(pick(&later.list()["pinned"], &["key"]), value!([format!("past:{session_id}")]));
    });
}

#[test]
fn 갈아탄_뒤_말을_걸지_않고_닫으면_앞_세션의_행도_지운다_보관하면_앞_세션의_행으로_보관한다() {
    run(async {
        let closing = make_world().await;
        let before = talk(&closing, "sid-close", "닫을 대화").await;
        let closed = switch_to_agy(&closing, &before.id).await;
        closing.call("sessions.close", value!({ "id": closed })).await;
        assert_eq!(dormant(&make_world_on(&closing.store).await), value!([]));

        let archiving = make_world().await;
        let before = talk(&archiving, "sid-shelf", "보관할 대화").await;
        let archived = switch_to_agy(&archiving, &before.id).await;
        assert_eq!(archiving.call("sessions.archive", value!({ "id": archived })).await, Value::Null);
        assert_eq!(live(&archiving)["sessions"], value!([]));
        assert_eq!(pick(&live(&archiving)["archived"], &["sessionID", "agent"]), value!([["sid-shelf", "claude"]]));
    });
}

#[test]
fn 갈아탄_세션을_다시_열면_넘겨받은_앞_세션의_대화부터_잇는다_그_에이전트의_저장소에서_읽는다() {
    run(async {
        let first = make_world().await;
        let id = open_agy_tab(&first).await;
        first.submit(&id, "agy 대화").await;
        turns_done(&first, &id, &first.agent(0), 1).await;
        let agy_session = first.agent(0).session_id();
        first.plan(AgentPlan::id("sid-after"));
        first.call("session.setModel", value!({ "id": id, "value": "claude:haiku" })).await;
        let next = only_agent(&first, "claude").await;
        first.submit(&next, "claude 로 이어서").await;
        turns_done(&first, &next, &first.agent(1), 1).await;
        first.module.publish_live();

        let second = make_world_on(&first.store).await;
        assert_eq!(dormant(&second), value!([["sid-after", "claude"]]));
        write_agy_conversation(
            &at(&[&second.root, "home", ".gemini", "antigravity-cli"]),
            &agy_session,
            &[user_input("agy 대화"), planner(None, Some("agy 의 답"))],
        );
        let cwd = second.folder("alpha");
        second.plan(AgentPlan::replaying(vec![user_said("claude 로 이어서"), agent_said("claude 의 답")]));
        let resumed = id_of(&second.call("sessions.resumePast", value!({ "sessionID": "sid-after", "cwd": cwd })).await);
        booted(&second, &resumed).await;
        until(|| shown_users(&snapshot_items(&second, &resumed)).len() == 2).await;
        synced(&second, &resumed).await;
        let shown = items(&second, &resumed).await;
        let spoken: Vec<(String, bool)> = shown
            .iter()
            .filter(|item| item["content"]["kind"] == "user" || item["content"]["kind"] == "assistant")
            .map(|item| (text_of(&item["content"]["text"]), item["carried"] == true))
            .collect();
        assert_eq!(spoken, [said("agy 대화", true), said("agy 의 답", true), said("claude 로 이어서", false), said("claude 의 답", false)]);
        assert_eq!(second.spec(0).agent, AgentKind::Claude);
        second.call("sessions.archive", value!({ "id": resumed })).await;
        second.plan(AgentPlan::replaying(vec![user_said("claude 로 이어서")]));
        let read = second.call("sessions.transcript", value!({ "sessionID": "sid-after", "cwd": cwd, "agent": "claude" })).await;
        assert_eq!(shown_users(&array(&read["items"])), [said("agy 대화", true), said("claude 로 이어서", false)]);
    });
}

#[test]
fn 말을_걸기_전에_또_갈아타도_앞_대화는_한_번만_넘어간다_넘겨받고_보내지_못한_글을_그대로_넘긴다() {
    run(async {
        let world = make_world().await;
        let Tab { id, .. } = talk(&world, "sid-twice", "처음 대화").await;
        let agy = switch_to_agy(&world, &id).await;
        world.plan(AgentPlan::id("sid-back"));
        world.call("session.setModel", value!({ "id": agy, "value": "claude:haiku" })).await;
        let back = only_agent(&world, "claude").await;
        assert_eq!(shown_users(&items(&world, &back).await), [said("처음 대화", true)]);
        world.submit(&back, "돌아와서 이어서").await;
        turns_done(&world, &back, &world.agent(2), 1).await;
        let prompt = prompt_text(&world.agent(2), 0);
        assert_eq!(prompt.split("<previous-conversation>").count(), 2);
        assert_contains(&prompt, "## User\n\n처음 대화");
        assert!(prompt.ends_with("돌아와서 이어서"));
        world.module.publish_live();
        assert_eq!(world.session(&back).earlier, [EarlierSession { session_id: "sid-twice".to_owned(), agent: AgentKind::Claude, cwd: world.folder("alpha") }]);
        assert_eq!(pick(&live(&make_world_on(&world.store).await)["dormant"], &["sessionID"]), value!(["sid-back"]));
    });
}
