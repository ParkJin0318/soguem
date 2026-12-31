use std::cell::Cell;
use std::process::Command;
use std::rc::Rc;

use agent_drivers::testing::{FakeAgent, FakeAgentInit, call_http_tool, until_within};
use agent_drivers::{AgentConnection, AgentSessionSpec, SessionOpen};
use jskit::regex::RegexExt;
use jskit::rt::{ready, sleep};
use jskit::{Result, Value, json, re, value};
use server_session::{SessionEngineOptions, SessionShellContext, ShellPlan};
use shared_protocol::SessionListState;
use shared_session::{AgentKind, DEFAULT_SESSION_LIST_VIEW, SESSION_MCP_SERVER};
use xtask::agent_arguments::DelegateArguments;
use xtask::agent_checks::temporary;
use xtask::agent_delegate_check::app::list_rows;
use xtask::agent_delegate_check::check;

use crate::support::{FakeCall, run, server};

#[test]
fn 목록은_줄마다_들여쓰기와_상태를_적는다() {
    let row = |title: &str, more: Value| {
        let mut row = value!({
            "key": title, "target": { "kind": "live", "id": title }, "title": title, "indicator": "none", "statusLabel": "대기", "badge": 0, "actions": [],
        });
        row.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        row
    };
    let list: SessionListState = serde_json::from_value(value!({
        "view": DEFAULT_SESSION_LIST_VIEW, "filtered": false, "pinned": [row("고정", value!({}))],
        "groups": [{ "key": "g", "title": "g", "archivable": 0, "rows": [row("부모", value!({ "meta": "claude" })), row("일꾼", value!({ "parentKey": "부모" }))] }],
    }))
    .unwrap();
    assert_eq!(list_rows(&list), ["고정 [대기]", "부모 (claude) [대기]", "  ↳ 일꾼 [대기]"]);
}

async fn call(agent: &Rc<FakeAgent>, tool: &str, input: Value) -> Result<String> {
    let (id, name) = (format!("call-{}", agent.prompts.borrow().len()), format!("mcp__{SESSION_MCP_SERVER}__{tool}"));
    let call = FakeCall { agent, id: &id, name: &name, input };
    call.started();
    let answer = call_http_tool(server(agent, SESSION_MCP_SERVER).as_ref(), tool, call.input.clone(), None).await?;
    call.ended(if answer.is_error { "failed" } else { "completed" }, &answer.text);
    Ok(answer.text)
}

async fn answered(agent: &Rc<FakeAgent>, text: &str) -> Result<(String, Option<String>)> {
    let quoted = |after: &str| text.split_once(&format!("{after} \"")).and_then(|(_, rest)| rest.split_once('"')).map(|(quoted, _)| quoted.to_owned());
    let waiting = || Ok(("WAITING".to_owned(), None));
    if text.starts_with("Call the delegate tool") {
        let mut input = value!({ "agent": quoted("agent"), "title": quoted("title"), "prompt": quoted("this prompt:") });
        if let Some(isolation) = quoted("isolation") {
            input["isolation"] = value!(isolation);
        }
        call(agent, "delegate", input).await?;
        return waiting();
    }
    if text.starts_with("Call the send_message tool") {
        call(agent, "send_message", value!({ "session_id": quoted("session_id"), "message": quoted("message") })).await?;
        return waiting();
    }
    if text.starts_with("Call the consult tool") {
        return Ok((call(agent, "consult", value!({ "agent": quoted("agent"), "prompt": quoted("this prompt:") })).await?, None));
    }
    if text.starts_with("Call the stop_worker tool") {
        call(agent, "stop_worker", value!({ "session_id": quoted("session_id") })).await?;
        return Ok(("STOPPED-IT".to_owned(), None));
    }
    if text.contains("sleep 100") {
        FakeCall { agent, id: "slow", name: "Bash", input: value!({ "command": "sleep 100" }) }.started();
        until_within(|| agent.cancelled.get() > 0, 60_000).await?;
        return Ok((String::new(), Some("cancelled".to_owned())));
    }
    if let Some(mark) = re!(r"single line (WT-[0-9A-F]+)").group(text, 1) {
        std::fs::write(format!("{}/wt-probe.txt", agent.spec().unwrap().cwd), format!("{mark}\n"))?;
        return Ok(("WT-DONE".to_owned(), None));
    }
    if text.starts_with("Result from worker session") {
        return Ok((format!("PARENT-GOT {text}"), None));
    }
    Ok((re!(r"Reply with exactly: (\S+)").group(text, 1).unwrap_or_default().to_string(), None))
}

thread_local! {
    static SESSIONS: Cell<usize> = const { Cell::new(0) };
}

fn connect(spec: &AgentSessionSpec, open: &SessionOpen) -> Rc<dyn AgentConnection> {
    SESSIONS.set(SESSIONS.get() + 1);
    let session_id = Some(format!("fake-{}", SESSIONS.get()));
    let models = ["haiku", "gemini-3.8-flash"].map(|model| value!({ "value": model, "name": model }));
    let options = value!({ "id": "model", "name": "Model", "category": "model", "type": "select", "currentValue": "first", "options": models });
    let init = FakeAgentInit { session_id, config_options: Some(vec![options]), spec: Some(spec.clone()), open: Some(open.clone()), ..Default::default() };
    let agent = FakeAgent::new(init);
    agent.set_script(|agent, input| async move {
        let (said, stop) = answered(&agent, &input.text).await?;
        if !said.is_empty() {
            agent.say(&input.session_id, &said);
        }
        sleep(25).await;
        Ok(stop)
    });
    agent
}

fn fakes(home: &str) -> SessionEngineOptions {
    let plan = || ShellPlan { shell: "/bin/sh".to_owned(), environment: [("PATH".to_owned(), "/usr/bin:/bin".to_owned())].into_iter().collect() };
    SessionEngineOptions {
        make_connection: Some(Rc::new(connect)),
        resolve_executable: Some(Rc::new(|name, _| Some(format!("/nonexistent/{name}")))),
        shell: Some(Rc::new(SessionShellContext::with(Rc::new(|_, _, _, _| ready(None)), plan, home))),
        resume_delay_ms: Some(0),
        publish_interval_ms: Some(2),
        ..Default::default()
    }
}

fn repository(folder: &str) {
    let git = |args: &[&str]| {
        let identity = ["-c", "user.name=check", "-c", "user.email=check@example.invalid"];
        assert!(Command::new("git").arg("-C").arg(folder).args(identity).args(args).status().unwrap().success(), "{args:?}");
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "처음"]);
}

#[test]
fn 맡기기_확인은_가짜_에이전트로_여섯_단계를_다_지난다() {
    run(async {
        let (_folder, home) = temporary("soguem-delegate-check-").unwrap();
        let (_work, cwd) = temporary("agent-checks-repo-").unwrap();
        let cwd = std::fs::canonicalize(cwd).unwrap().to_string_lossy().into_owned();
        repository(&cwd);
        let arguments = DelegateArguments { parent: AgentKind::Claude, worker: AgentKind::Agy, cwd, serve: false };
        let place = home.clone();
        let checked = check(arguments, home, Rc::new(move || fakes(&place))).await.unwrap();
        let report = &checked.report;
        checked.app.stop().await;
        assert!(checked.passed, "{}", json::pretty(report));
        assert_eq!(report["passed"], value!(["1 맡기기", "2 다시 말 걸기", "3 묻기", "4 worktree 격리", "5 멈추기", "6 다시 켠 뒤"]));
        assert_eq!(report["models"], value!({ "parent": "haiku", "worker": "gemini-3.8-flash" }));
        let has = |tools: &Value, name: &str| tools.as_array().unwrap().iter().any(|tool| tool == name);
        assert!(has(&report["parentTools"], "delegate") && !has(&report["workerTools"], "delegate"), "{}", json::pretty(report));
        assert_eq!(report["worktree"]["kind"], "worktree");
        assert_eq!((&report["stop"]["waitingBefore"], &report["stop"]["waitingAfter"]), (&value!(1), &value!(0)));
        assert_eq!(report["asked"], value!([]));
    });
}
