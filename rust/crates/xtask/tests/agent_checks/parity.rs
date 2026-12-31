use std::rc::Rc;

use agent_drivers::testing::{FakeUpdate, call_tool};
use agent_drivers::{PermissionDecision, PermissionWant, SessionOpen, option_of};
use jskit::{bail, err, value};
use shared_session::AgentKind;
use xtask::agent_parity_check::drive::Drive;
use xtask::agent_parity_check::trace::{Trace, cell, compare, step};
use xtask::agent_parity_check::wired::echo_server;

use crate::support::{FakeCall, controller, fake, run, update};

fn trace(entries: &[(&str, &str)]) -> Trace {
    let trace = Trace::default();
    entries.iter().for_each(|(name, value)| trace.same.put(name, value));
    trace
}

#[test]
fn 견줌은_칸마다_같은지_적고_다른_것을_다_보인다() {
    let long = "가".repeat(120);
    let traces =
        [(AgentKind::Claude, trace(&[("turn1", "ok"), ("edit", &long)])), (AgentKind::Agy, trace(&[("turn1", "ok"), ("edit", "오류 — 못 고쳤습니다")]))];
    traces[1].1.noted.put("model", "flash");
    let comparison = compare(&traces);
    assert_eq!(
        (comparison.different.as_slice(), comparison.failed.as_slice(), comparison.passed),
        (["edit".to_owned()].as_slice(), ["edit".to_owned()].as_slice(), false)
    );
    assert!(comparison.text.contains(&format!("다름 edit claude: \"{long}\"")));
    assert!(comparison.text.contains("다름 edit agy: \"오류 — 못 고쳤습니다\""));
    assert!(comparison.text.contains("agy {\"model\":\"flash\"}"));
    assert!(comparison.text.ends_with("\n다름 — edit"));
    let (head, rows) = comparison.text.split_once("turn1").unwrap();
    assert!(head.contains("claude") && head.contains("agy") && head.contains("같은가"));
    assert!(rows.lines().next().unwrap().contains("같음"));
    assert_eq!(cell(&long), format!("{}…", "가".repeat(96)));
    assert_eq!(cell("짧다"), "짧다");
}

#[test]
fn 견줌은_다_같을_때만_통과하고_한_에이전트는_견주지_않는다() {
    let same = compare(&[(AgentKind::Claude, trace(&[("a", "1")])), (AgentKind::Agy, trace(&[("a", "1")]))]);
    assert!(same.passed && same.text.ends_with("\n같음 — 견준 1가지가 두 에이전트에서 같습니다"), "{}", same.text);
    let absent = compare(&[(AgentKind::Claude, trace(&[("a", "1")])), (AgentKind::Agy, trace(&[]))]);
    assert!(!absent.passed && absent.text.contains("다름 a agy: undefined"), "{}", absent.text);
    let alone = compare(&[(AgentKind::Claude, trace(&[("a", "오류 — 시한")]))]);
    assert!(!alone.passed && alone.text.ends_with("\n한 에이전트만 돌렸습니다 — 견주지 않았습니다(1가지, 오류 1)"), "{}", alone.text);
}

#[test]
fn 한_단계의_오류는_그_칸에_적고_넘어간다() {
    run(async {
        let trace = Trace::default();
        step(&trace.same, "edit", async { bail!("시간 초과") }).await;
        step(&trace.same, "queue", async {
            trace.same.put("queue", 2);
            Ok(())
        })
        .await;
        assert_eq!((trace.same.text("edit"), trace.same.text("queue")), ("\"오류 — 시간 초과\"".to_owned(), "2".to_owned()));
        assert_eq!(trace.same.text("없다"), "undefined");
    });
}

#[test]
fn 한_세션을_몰며_허락과_턴과_답을_센다() {
    run(async {
        let agent = fake();
        agent.set_script(|agent, input| async move {
            if input.text == "틀려라" {
                return Err(err!("한도에 닿았습니다"));
            }
            let call = FakeCall { agent: &agent, id: &input.text, name: "Bash", input: value!({ "command": input.text }) };
            call.started();
            let allowed = call.allowed().await?;
            call.ended(if allowed { "completed" } else { "failed" }, "PARITY-1");
            agent.say(&input.session_id, if allowed { " DONE-1 " } else { "DENIED-OK" });
            Ok(None)
        });
        let live = Drive::new(AgentKind::Claude, controller(&agent));
        live.begin("echo PARITY-1").await.unwrap();
        assert_eq!(live.shown(), ["user", "tool:execute:echo PARITY-1:succeeded", "assistant"]);
        assert_eq!((live.last_answer().as_str(), live.users(), live.counters.asked.get(), live.counters.ended.get()), ("DONE-1", 1, 1, 1));

        live.decide_with(Rc::new(|request| {
            let option_id = option_of(&request.options, PermissionWant::Reject)?.option_id.clone();
            Some(PermissionDecision::Selected { option_id, feedback: Some("안 됩니다".to_owned()) })
        }));
        live.ask("touch parity-denied.txt").await.unwrap();
        assert_eq!(live.shown()[4], "tool:execute:touch parity-denied.txt:failed");
        assert_eq!((live.last_answer().as_str(), live.counters.asked.get()), ("DENIED-OK", 2));
        assert_eq!(live.answers(), " DONE-1 \nDENIED-OK");
        assert_eq!(*live.counters.stops.borrow(), ["end_turn", "end_turn"]);

        let failed = live.ask("틀려라").await.unwrap_err();
        assert_eq!(failed.message(), "claude: 한도에 닿았습니다");
        assert_eq!(live.counters.failed.get(), 1);
    });
}

#[test]
fn 이어_연_세션은_재생이_잦아든_뒤에_견준다() {
    run(async {
        let agent = fake();
        agent.opening.replace(SessionOpen::Resume { session_id: "s1".into(), replay: true });
        let replay = [value!({ "kind": "userText", "text": "빌드해" }), value!({ "kind": "agentText", "text": "됐습니다" })];
        agent.replay.replace(replay.into_iter().map(|entry| FakeUpdate::from(update(entry))).collect());
        let live = Drive::new(AgentKind::Agy, controller(&agent));
        live.resume().await.unwrap();
        assert_eq!(live.shown(), ["user", "assistant"]);
        assert_eq!(live.last_answer(), "됐습니다");
    });
}

#[test]
fn 견줌의_메아리_도구는_받은_글을_적는다() {
    run(async {
        let echoed = Rc::default();
        let server = echo_server(&echoed);
        let answer = call_tool(Some(&server), "echo", value!({ "text": "hi-parity" })).await.unwrap();
        assert_eq!((answer.text.as_str(), answer.is_error), ("echo:hi-parity", false));
        assert_eq!(*echoed.borrow(), ["hi-parity"]);
    });
}
