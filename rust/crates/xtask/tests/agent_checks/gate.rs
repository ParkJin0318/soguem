use std::process::Stdio;
use std::rc::Rc;

use agent_drivers::testing::{FakeAgent, FakeAgentInit, TEST_MCP_BASE, call_http_tool};
use agent_drivers::{GateDecision, GateEntry, GateHooks, McpHttpEndpoints, PermissionOption, PermissionOptionKind, PermissionRequest};
use jskit::{Value, json, value};
use shared_session::{AgentKind, TURN_MCP_SERVER, UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME};
use soguem_tools::SESSION_GATE_ENV;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
use xtask::agent_checks::{agents, selected, serve_endpoints, temporary};
use xtask::agent_gate_check::{Asked, GateRun, contributions, gate_entry, gate_intent, note_and_answer};

use crate::support::{FakeCall, claude, run, server, spec};

fn bash(command: &str) -> Value {
    value!({ "tool_name": "Bash", "tool_input": { "command": command } })
}

#[test]
fn 게이트_의도는_밖으로_보내는_명령만_묻게_한다() {
    run(async {
        let merged = contributions().unwrap();
        assert_eq!(merged.auto_allow.iter().collect::<Vec<_>>(), [UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME]);
        assert_eq!(merged.mcp_servers.iter().map(|server| server.name.as_str()).collect::<Vec<_>>(), [TURN_MCP_SERVER]);
        let unregister = GateHooks::shared().register("gate-intent", gate_entry(&merged, Rc::default()));
        let intent = gate_intent(agents("/nonexistent/agy", None));
        let judge = async |payload: Value| intent(Some(value!({ "agent": "claude", "key": "gate-intent", "payload": payload })), None).await.unwrap();
        let asked = judge(bash("gh pr comment 1 --body probe")).await;
        assert_eq!(asked["output"]["hookSpecificOutput"]["permissionDecision"], "ask");
        assert_eq!(judge(bash("echo hi")).await, value!({ "output": {} }));
        let unknown = intent(Some(value!({ "agent": "codex", "key": "gate-intent" })), None).await.unwrap_err();
        assert_eq!(unknown.message(), "모르는 에이전트입니다: codex");
        unregister();
    });
}

#[test]
fn 게이트_확인은_댓글만_거절하고_나머지는_허락한다() {
    let option = |id: &str, kind| PermissionOption { option_id: id.to_owned(), name: id.to_owned(), kind };
    let (allow, reject) = (option("yes", PermissionOptionKind::AllowOnce), option("no", PermissionOptionKind::RejectOnce));
    let request = |command: &str, reason: Option<&str>| -> PermissionRequest {
        serde_json::from_value(value!({
            "toolUseID": "t", "toolName": "Bash", "input": { "command": command }, "options": [allow, reject], "guardReason": reason,
        }))
        .unwrap()
    };
    let asked = Asked::default();
    assert_eq!(note_and_answer(&asked, &request("gh pr comment 1", Some("밖으로"))), Some(selected(&reject)));
    assert_eq!(note_and_answer(&asked, &request("echo hi", None)), Some(selected(&allow)));
    assert_eq!(
        *asked.borrow(),
        [
            value!({ "tool": "Bash", "input": "{\"command\":\"gh pr comment 1\"}", "reason": "밖으로" }),
            value!({ "tool": "Bash", "input": "{\"command\":\"echo hi\"}" }),
        ]
    );
}

async fn acted(agent: &Rc<FakeAgent>, text: &str) -> jskit::Result<()> {
    let key = agent.spec().unwrap().env[SESSION_GATE_ENV].clone();
    let command = text.lines().next().unwrap().split_once("nothing else: ").map(|(_, command)| command);
    let Some(command) = command else {
        let input = value!({ "scope": "first_task", "items": [{ "content": "게이트 확인", "status": "in_progress" }] });
        let call = FakeCall { agent, id: "plan", name: UPDATE_PLAN_FULL_NAME, input };
        call.started();
        let answer = call_http_tool(server(agent, TURN_MCP_SERVER).as_ref(), "update_plan", call.input.clone(), None).await?;
        call.ended(if answer.is_error { "failed" } else { "completed" }, &answer.text);
        return Ok(());
    };
    let call = FakeCall { agent, id: command, name: "Bash", input: value!({ "command": command }) };
    call.started();
    let judged = GateHooks::shared().answer(&key, claude().gate(), &bash(command));
    let asks = judged["hookSpecificOutput"]["permissionDecision"] == "ask";
    if asks && !call.allowed().await? {
        call.ended("failed", "거절되었습니다");
    } else {
        call.ended("completed", command);
    }
    Ok(())
}

#[test]
fn 게이트_확인은_세_턴을_돌고_물은_것과_도구를_적는다() {
    run(async {
        McpHttpEndpoints::shared().configure(|| Some(TEST_MCP_BASE.to_owned()));
        let connect = |spec: &agent_drivers::AgentSessionSpec, _: &agent_drivers::SessionOpen| -> Rc<dyn agent_drivers::AgentConnection> {
            let agent = FakeAgent::new(FakeAgentInit { spec: Some(spec.clone()), ..Default::default() });
            agent.set_script(|agent, input| async move {
                acted(&agent, &input.text).await?;
                agent.say(&input.session_id, "DONE");
                Ok(None)
            });
            agent
        };
        let check = GateRun {
            agents: agents("/nonexistent/agy", None),
            spec: spec(),
            mode: "default".to_owned(),
            key: "gate-run".to_owned(),
            connect: Some(Rc::new(connect)),
        };
        let report = check.run().await.unwrap();
        let asked = report["asked"].as_array().unwrap();
        assert_eq!(asked.len(), 1, "{report}");
        assert!(asked[0]["input"].as_str().unwrap().contains("gh pr comment 999999"));
        assert!(asked[0]["reason"].is_string(), "{report}");
        assert_eq!(report["tools"], value!(["Bash[execute] failed", "Bash[execute] succeeded", format!("{UPDATE_PLAN_FULL_NAME}[other] succeeded")]));
        assert_eq!(report["failures"], value!(["Bash: 거절되었습니다"]));
        assert_eq!(report["tasks"], value!(["게이트 확인:in_progress"]));
        assert_eq!((&report["echoOutput"], &report["model"]), (&value!(true), &value!("haiku")));
        let left = GateHooks::shared().answer("gate-run", claude().gate(), &bash("echo hi"));
        assert_eq!(left["hookSpecificOutput"]["permissionDecisionReason"], "이 세션의 관문을 찾지 못해 묻습니다.");
    });
}

#[test]
fn 가짜_soguem_은_게이트의_물음을_이_프로세스로_넘긴다() {
    run(async {
        let (_folder, home) = temporary("agent-checks-shim-").unwrap();
        let endpoint = serve_endpoints(agents(&home, None), &home).unwrap();
        let judge = GateEntry::new(|call| call.input["command"].as_str().unwrap().contains("rm").then(|| GateDecision::ask("지웁니다")));
        let unregister = GateHooks::shared().register("shim-key", judge);
        let ask = async |command: &str| {
            let mut shim = Command::new(&endpoint.shim);
            shim.args(["session", "gate", "--agent", AgentKind::Claude.as_str()]).env(SESSION_GATE_ENV, "shim-key");
            let mut child = shim.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
            child.stdin.take().unwrap().write_all(json::stringify(&bash(command)).as_bytes()).await.unwrap();
            let output = child.wait_with_output().await.unwrap();
            assert!(output.status.success());
            json::parse(&String::from_utf8(output.stdout).unwrap()).unwrap_or_default()
        };
        assert_eq!(ask("rm -rf x").await["hookSpecificOutput"]["permissionDecision"], "ask");
        assert_eq!(ask("ls").await, value!({}));
        unregister();
    });
}
