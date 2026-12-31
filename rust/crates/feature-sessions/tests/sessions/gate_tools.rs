use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::testing::{FakeAgentInit, call_http_tool};
use agent_drivers::{AgentKind, SessionAbilities};
use jskit::{Value, value};
use soguem_tools::SESSION_GATE_ENV;

use crate::support::*;

fn bash(command: &str) -> Value {
    value!({ "toolCallId": "t1", "name": "Bash", "title": command, "kind": "execute", "rawInput": { "command": command } })
}

#[test]
fn 발신은_묻고_그_밖은_끼어들지_않는다_관문이_물은_호출의_권한_카드는_그_사유를_단다() {
    run(async {
        let world = make_world().await;
        let command = "gh pr comment 1 --body 고쳤습니다";
        let outcome: Rc<RefCell<Vec<Value>>> = Rc::default();
        let asks = asking(&outcome, bash(command));
        let plan = AgentPlan::scripted(script(move |fake, input| {
            let asks = asks.clone();
            async move { if input.text == "보내 줘" { asks(fake, input).await } else { Ok(None) } }
        }));
        let Tab { id, agent } = open_tab_with(&world, "alpha", plan).await;
        let key = world.spec(0).env[SESSION_GATE_ENV].clone();
        let judged = |command: &str| gate(&world, &key, AgentKind::Claude, value!({ "tool_name": "Bash", "tool_input": { "command": command }, "cwd": "/" }));
        assert_eq!(judged("ls"), value!({}));
        let asked = judged(command);
        let reason = text_of(&asked["hookSpecificOutput"]["permissionDecisionReason"]);
        assert_eq!(asked, value!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "ask", "permissionDecisionReason": reason } }));
        assert_contains(&reason, "외부 발신");
        let unknown = gate(&world, "nope", AgentKind::Agy, value!({ "toolCall": { "name": "run_command", "args": { "CommandLine": "ls" } } }));
        assert_holds(&unknown, value!({ "decision": "force_ask" }));

        world.submit(&id, "보내 줘").await;
        until(|| array(&head(&world, &id)["pending"]).len() == 1).await;
        let shown = head(&world, &id);
        let pending = &shown["pending"][0];
        assert_eq!(pending["kind"], "permission");
        assert_eq!(pending["request"]["toolName"], "Bash");
        assert_eq!(pending["request"]["guardReason"], value!(reason));
        assert_eq!(shown["phase"], value!({ "kind": "awaitingDecision" }));
        assert_holds(&live(&world)["sessions"][0], value!({ "pendingCount": 1, "phaseLabel": "응답 대기" }));

        let answer = value!({ "id": id, "requestID": pending["requestID"], "answer": { "kind": "deny", "feedback": "보내지 마십시오" } });
        world.call("session.respond", answer).await;
        until(|| !outcome.borrow().is_empty()).await;
        assert_eq!(*outcome.borrow(), [value!({ "outcome": { "outcome": "selected", "optionId": "reject" } })]);
        turns_done(&world, &id, &agent, 2).await;
        assert_eq!(prompt_text(&agent, 1), "방금 거부한 도구 호출에 대해 이렇게 진행해 주세요:\n보내지 마십시오");
        assert_eq!(head(&world, &id)["pending"], value!([]));
        assert_eq!(live(&world)["sessions"][0]["pendingCount"], 0);
    });
}

#[test]
fn 거절에_사유를_실을_수_있는_연결에는_그_답에_싣는다_다음_프롬프트로_따로_보내지_않는다() {
    run(async {
        let world = make_world().await;
        let init = FakeAgentInit { abilities: SessionAbilities { deny_feedback: true, ..Default::default() }, ..Default::default() };
        let plan = AgentPlan::with(init).script(asking(&Rc::default(), bash("rm -rf build")));
        let Tab { id, agent } = open_tab_with(&world, "alpha", plan).await;
        world.submit(&id, "지워 줘").await;
        until(|| array(&head(&world, &id)["pending"]).len() == 1).await;
        let request = head(&world, &id)["pending"][0]["requestID"].clone();
        let answer = value!({ "kind": "deny", "feedback": "dist 만 지워 주십시오" });
        world.call("session.respond", value!({ "id": id, "requestID": request, "answer": answer })).await;
        turns_done(&world, &id, &agent, 1).await;
        let decisions = jskit::json::to_value(&*agent.decisions.borrow());
        assert_eq!(decisions, value!([{ "kind": "selected", "optionId": "reject", "feedback": "dist 만 지워 주십시오" }]));
        assert_eq!(texts(&agent), ["지워 줘"]);
    });
}

#[test]
fn 앱의_턴_도구는_묻지_않고_허용하고_http_로는_그_세션의_흐름에_나온_호출만_받는다() {
    run(async {
        let world = make_world().await;
        let outcome: Rc<RefCell<Vec<Value>>> = Rc::default();
        let asks = asking(&outcome, value!({ "toolCallId": "p1", "name": "mcp__turn__update_plan", "rawInput": {} }));
        let plan = AgentPlan::scripted(script(move |fake, input| {
            let called = value!({ "sessionUpdate": "tool_call", "toolCallId": "p1", "name": "mcp__turn__update_plan", "status": "pending", "rawInput": {} });
            fake.update(&input.session_id, called);
            asks(fake, input)
        }));
        let Tab { id, agent } = open_tab_with(&world, "alpha", plan).await;
        world.submit(&id, "계획").await;
        turns_done(&world, &id, &agent, 1).await;
        assert_eq!(*outcome.borrow(), [value!({ "outcome": { "outcome": "selected", "optionId": "allow" } })]);
        assert_eq!(head(&world, &id)["pending"], value!([]));
        let spec = world.spec(0);
        let turn = spec.mcp_servers.iter().find(|server| server.name == "turn");
        let plan = value!({ "scope": "first_task", "items": [{ "content": "살펴보기", "status": "in_progress" }] });
        let called = call_http_tool(turn, "update_plan", plan, None).await.unwrap();
        assert_eq!((called.text.as_str(), called.is_error), ("Plan shown (1 steps).", false));
        world.call("sessions.close", value!({ "id": id })).await;
        until(|| !running(&agent)).await;
        let payload = value!({ "tool_name": "Bash", "tool_input": { "command": "ls" } });
        until(|| gate(&world, &id, AgentKind::Claude, payload.clone()).to_string().contains("찾지 못해")).await;
    });
}

#[test]
fn agy_의_훅은_agy_의_꼴로_답한다_묻기는_force_ask_끼어들지_않으면_빈_출력이고_물은_사유는_agy_의_권한_카드에_달린다() {
    run(async {
        let world = make_world().await;
        let command = "gh pr comment 1 -b hi";
        let call = value!({ "toolCallId": "c1", "name": "run_command", "title": command, "kind": "execute", "rawInput": { "CommandLine": command } });
        world.plan(AgentPlan::scripted(asking(&Rc::default(), call)));
        let id = open_agy_tab(&world).await;
        let hook = value!({ "toolCall": { "name": "run_command", "args": { "CommandLine": command, "toolSummary": "x" } }, "cwd": "/" });
        let ask = gate(&world, &id, AgentKind::Agy, hook);
        assert_eq!(ask, value!({ "decision": "force_ask", "reason": ask["reason"] }));
        assert_contains(&text_of(&ask["reason"]), "외부 발신");
        let viewed = gate(&world, &id, AgentKind::Agy, value!({ "toolCall": { "name": "view_file", "args": { "AbsolutePath": "/a" } } }));
        assert_eq!(viewed, Value::Null);

        world.submit(&id, "보내 줘").await;
        until(|| array(&head(&world, &id)["pending"]).len() == 1).await;
        let pending = head(&world, &id)["pending"][0].clone();
        assert_eq!(pending["kind"], "permission");
        assert_eq!(pending["request"]["guardReason"], ask["reason"]);
    });
}
