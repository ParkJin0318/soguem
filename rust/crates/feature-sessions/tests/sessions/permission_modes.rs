use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::testing::{FakeAgentInit, FakeModes};
use jskit::{Value, value};

use crate::support::*;

fn mode(world: &World, id: &str) -> Value {
    head(world, id)["status"]["permissionMode"].clone()
}

fn pending(world: &World, id: &str) -> Vec<Value> {
    array(&head(world, id)["pending"])
}

#[test]
fn 계획_승인은_에이전트가_준_선택지_그대로_답한다() {
    run(async {
        let world = make_world().await;
        let outcome: Rc<RefCell<Vec<Value>>> = Rc::default();
        let asks = answered_request(
            |session_id| {
                let request = value!({
                    "sessionId": session_id,
                    "toolCall": { "toolCallId": "plan-1", "name": "ExitPlanMode", "title": "Ready to code?", "kind": "switch_mode", "rawInput": { "plan": "1. 고친다" } },
                    "options": [
                        { "optionId": "acceptEdits", "name": "Yes, and auto-accept edits", "kind": "allow_always" },
                        { "optionId": "default", "name": "Yes, and manually approve edits", "kind": "allow_once" },
                        { "optionId": "plan", "name": "No, keep planning", "kind": "reject_once" },
                    ],
                });
                ("session/request_permission", request)
            },
            &outcome,
        );
        let Tab { id, .. } = open_tab_with(&world, "alpha", AgentPlan::scripted(asks)).await;
        world.submit(&id, "계획 세워 줘").await;
        until(|| pending(&world, &id).len() == 1).await;
        let asked = pending(&world, &id).remove(0);
        assert_eq!(asked["kind"], "permission");
        assert_eq!(pick(&asked["request"]["options"], &["optionId"]), value!(["acceptEdits", "default", "plan"]));
        let choose = |option: &str| {
            world.call("session.respond", value!({ "id": id, "requestID": asked["requestID"], "answer": { "kind": "option", "optionId": option } }))
        };
        choose("nope").await;
        assert!(outcome.borrow().is_empty());
        choose("acceptEdits").await;
        until(|| !outcome.borrow().is_empty()).await;
        assert_eq!(*outcome.borrow(), [value!({ "outcome": { "outcome": "selected", "optionId": "acceptEdits" } })]);
    });
}

#[test]
fn 사람이_고른_권한_모드는_그_폴더의_다음_세션이_이어받는다_계획_모드는_남기지_않는다() {
    run(async {
        let world = make_world().await;
        let first = open_tab(&world).await;
        for value in ["acceptEdits", "plan"] {
            world.call("session.setPermissionMode", value!({ "id": first.id, "value": value })).await;
            until(|| mode(&world, &first.id) == value).await;
        }
        let same = open_tab(&world).await;
        assert_eq!(config_changes(&same.agent), [changed("mode", "acceptEdits")]);
        let other = open_tab_in(&world, "soguem").await;
        assert!(config_changes(&other.agent).is_empty());
    });
}

#[test]
fn plan_은_턴으로_보내지_않고_계획_모드로_바꾼다_요청이_딸리면_그_뒤에_요청만_보낸다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        assert_eq!(world.submit(&id, "/plan").await, Value::Null);
        until(|| mode(&world, &id) == "plan").await;
        assert_eq!(config_changes(&agent), [changed("mode", "plan")]);
        assert!(texts(&agent).is_empty());

        world.submit(&id, "/plan 목록 정렬을 고쳐 줘").await;
        turns_done(&world, &id, &agent, 1).await;
        assert_eq!(config_changes(&agent).len(), 1);
        assert_eq!(texts(&agent), ["목록 정렬을 고쳐 줘"]);
        assert_eq!(world.session(&id).previous_mode().as_deref(), Some("default"));
    });
}

#[test]
fn plan_요청은_모드_전환을_요청보다_먼저_쓴다() {
    run(async {
        let world = make_world().await;
        let Tab { id, agent } = open_tab(&world).await;
        world.submit(&id, "/plan 목록 정렬을 고쳐 줘").await;
        turns_done(&world, &id, &agent, 1).await;
        let calls = agent.calls.borrow().clone();
        assert_eq!(calls.iter().filter(|call| ["config", "prompt"].contains(&call.as_str())).collect::<Vec<_>>(), ["config", "prompt"]);
        assert_eq!(texts(&agent), ["목록 정렬을 고쳐 줘"]);
    });
}

#[test]
fn 계획_모드가_없는_에이전트면_알리고_요청만_보낸다() {
    run(async {
        let world = make_world().await;
        let modes = Some(FakeModes::new("default", &["default", "acceptEdits"]));
        let plan = AgentPlan::with(FakeAgentInit { modes, ..Default::default() });
        let Tab { id, agent } = open_tab_with(&world, "alpha", plan).await;
        world.submit(&id, "/plan 고쳐 줘").await;
        turns_done(&world, &id, &agent, 1).await;
        assert!(config_changes(&agent).is_empty());
        assert_eq!(texts(&agent), ["고쳐 줘"]);
        assert_contains(&Value::Array(items(&world, &id).await).to_string(), "이 에이전트에는 계획 모드가 없습니다.");
    });
}

#[test]
fn elicitation_폼의_필수_칸이_비면_답하지_않고_그_칸을_알린다() {
    run(async {
        let world = make_world().await;
        let answers: Rc<RefCell<Vec<Value>>> = Rc::default();
        let asks = answered_request(
            |session_id| {
                let request = value!({
                    "sessionId": session_id, "mode": "form", "message": "이름을 적으십시오",
                    "requestedSchema": { "type": "object", "properties": { "name": { "type": "string", "title": "이름" } }, "required": ["name"] },
                });
                ("elicitation/create", request)
            },
            &answers,
        );
        let Tab { id, .. } = open_tab_with(&world, "alpha", AgentPlan::scripted(asks)).await;
        world.submit(&id, "물어 봐").await;
        until(|| pending(&world, &id).len() == 1).await;
        let request = pending(&world, &id)[0]["requestID"].clone();
        let accept = |values: Value| value!({ "id": id, "requestID": request, "answer": { "action": "accept", "values": values } });
        assert_contains(&world.refused("session.answer", accept(value!({}))).await, "「이름」 칸을 채워 주십시오.");
        world.call("session.answer", accept(value!({ "name": "홍길동" }))).await;
        until(|| !answers.borrow().is_empty()).await;
        assert_eq!(*answers.borrow(), [value!({ "action": "accept", "content": { "name": "홍길동" } })]);
    });
}
