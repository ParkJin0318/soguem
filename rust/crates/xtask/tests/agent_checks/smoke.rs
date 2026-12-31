use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::testing::{FakeUpdate, TEST_MCP_BASE, call_http_tool};
use agent_drivers::{McpHttpEndpoints, PermissionDecision};
use jskit::{Value, value};
use shared_session::{AgentKind, ConversationContent, new_conversation_item};
use xtask::agent_mcp_wait_check::{WaitRun, WaitTimes, wait_server};
use xtask::agent_replay_check::{ReplayCheck, Replayed, first_difference, shown};
use xtask::agent_smoke::smoke;

use crate::support::{FakeCall, claude, controller, fake, run, spec, update};

#[test]
fn 스모크는_허락을_한_번_내주고_한_턴의_항목을_적는다() {
    run(async {
        let agent = fake();
        agent.set_script(|agent, input| async move {
            let call = FakeCall { agent: &agent, id: "t1", name: "Bash", input: value!({ "command": "echo hi" }) };
            call.started();
            let state = if call.allowed().await? { "completed" } else { "failed" };
            call.ended(state, "hi");
            agent.say(&input.session_id, "SMOKE-OK");
            Ok(None)
        });
        let lines: Rc<RefCell<Vec<String>>> = Rc::default();
        let printed = lines.clone();
        smoke(&controller(&agent), "안녕", Rc::new(move |line| printed.borrow_mut().push(line))).await.unwrap();
        let lines = lines.borrow();
        assert_eq!(lines[0], "PENDING permission Bash");
        let status: Value = serde_json::from_str(&lines[1]).unwrap();
        assert_eq!((&status["sessionID"], &status["model"], &status["mode"]), (&value!("fake-session-1"), &value!("sonnet"), &value!("default")));
        assert_eq!(status["config"], value!(["model:model", "effort:thought_level", "mode:mode"]));
        assert_eq!(&lines[2..5], ["ITEM user \"안녕\"", "ITEM tool Bash kind=execute state=succeeded title=undefined", "ITEM assistant \"SMOKE-OK\""]);
        assert!(lines[5].starts_with("ITEM notice {\"kind\":\"turnStats\""), "{}", lines[5]);
        assert_eq!(lines.last().unwrap(), "closed");
        assert_eq!(*agent.decisions.borrow(), [PermissionDecision::Selected { option_id: "yes".into(), feedback: None }]);
        assert_eq!(*agent.discards.borrow(), [false]);
    });
}

fn recorded(result: &str) -> Vec<Value> {
    vec![
        value!({ "kind": "userText", "text": "빌드해" }),
        value!({ "kind": "toolCall", "created": true, "update": { "toolCallId": "t1", "name": "Bash", "kind": "execute", "rawInput": { "command": "make" } } }),
        value!({ "kind": "toolCall", "created": false, "update": { "toolCallId": "t1", "status": "completed", "text": result } }),
        value!({ "kind": "agentText", "text": "됐습니다" }),
    ]
}

#[test]
fn 재생_확인은_저장소와_다시_흘려_받은_것을_견준다() {
    run(async {
        let compare = async |stored: &str, replayed: &str| {
            let agent = fake();
            agent.replay.replace(recorded(replayed).into_iter().map(|entry| FakeUpdate::from(update(entry))).collect());
            agent.opening.replace(agent_drivers::SessionOpen::Resume { session_id: "s1".into(), replay: true });
            let check = ReplayCheck { definition: claude(), spec: spec(), connection: Some(agent) };
            let stored: Vec<_> = recorded(stored).into_iter().map(update).collect();
            check.compare("s1", &stored).await.unwrap()
        };
        assert_eq!(compare("ok", "ok").await, Replayed::Same(3));
        assert_eq!(compare("ok", "다른 답").await, Replayed::Different("#1 tool(Bash) — 다른 칸: result".into()));
    });
}

#[test]
fn 재생_확인의_다름은_수와_칸을_가리킨다() {
    let row = |text: &str| value!({ "kind": "assistant", "text": text });
    assert_eq!(first_difference(&[row("a")], &[]).unwrap(), "항목 수 — 저장소 1, 다시 흘려 받은 것 0");
    assert_eq!(first_difference(&[row("a"), row("b")], &[row("a"), row("c")]).unwrap(), "#1 assistant — 다른 칸: text");
    assert_eq!(first_difference(&[row("a")], &[value!({ "kind": "assistant", "text": "a", "parent": "p" })]).unwrap(), "#0 assistant — 다른 칸: parent");
    assert_eq!(first_difference(&[row("a")], &[row("a")]), None);
    let item = new_conversation_item("i1", ConversationContent::User { text: "안녕".into() });
    assert_eq!(shown(&[Rc::new(item)]), [value!({ "kind": "user", "text": "안녕" })]);
}

#[test]
fn 기다림_확인은_도구가_기다린_값과_답을_적는다() {
    run(async {
        McpHttpEndpoints::shared().configure(|| Some(TEST_MCP_BASE.to_owned()));
        let times = Rc::new(WaitTimes::default());
        let servers = McpHttpEndpoints::shared().register("wait-test", &[wait_server(0.05, false, &times)], None);
        let agent = fake();
        let probe = servers[0].clone();
        agent.set_script(move |agent, input| {
            let probe = probe.clone();
            async move {
                assert!(input.text.contains("exactly once with seconds 0.05."), "{}", input.text);
                let call = FakeCall { agent: &agent, id: "w1", name: "mcp__probe__wait", input: value!({ "seconds": 0.05 }) };
                call.started();
                let answer = call_http_tool(Some(&probe), "wait", call.input.clone(), None).await?;
                call.ended("completed", &answer.text);
                agent.say(&input.session_id, &answer.text);
                Ok(None)
            }
        });
        let live = controller(&agent);
        let report = WaitRun { agent: AgentKind::Claude, seconds: 0.05, stream: false, times: &times }.report(&live).await.unwrap();
        McpHttpEndpoints::shared().unregister("wait-test");
        for (name, expected) in [
            ("seconds", value!(0.05)),
            ("timedOut", value!(false)),
            ("toolState", value!("succeeded")),
            ("toolResult", value!("WAITED-0.05")),
            ("reply", value!("WAITED-0.05")),
            ("notices", value!([])),
        ] {
            assert_eq!(report[name], expected, "{name}");
        }
        assert!(report["serverCalledAfter"].is_number() && report["serverAnsweredAfter"].is_number(), "{report}");
        assert!(report.get("exitCode").is_none());
    });
}
