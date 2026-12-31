mod workspace;

use std::rc::Rc;

use agent_drivers::{AppToolServer, GateKind, create_tool_server};
use indexmap::IndexMap;
use jskit::{Result, bail};
use serde_json::json;
use server_session::{AutoAllowWhen, GateCall, GateDecision, SessionContribution, SessionGate, merge_contributions, run_gates};
use workspace::korean;

fn server(name: &str) -> AppToolServer {
    create_tool_server(name, Vec::new())
}

fn names(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn prompting(prompt: &str) -> SessionContribution {
    SessionContribution { system_prompt: Some(prompt.to_owned()), ..Default::default() }
}

fn serving(key: &str, name: &str) -> SessionContribution {
    SessionContribution { mcp_servers: IndexMap::from([(key.to_owned(), server(name))]), ..Default::default() }
}

fn setting(name: &str, value: &str) -> SessionContribution {
    SessionContribution { environment: IndexMap::from([(name.to_owned(), value.to_owned())]), ..Default::default() }
}

#[track_caller]
fn refused(contributions: [SessionContribution; 2], reason: &str) {
    korean();
    let error = merge_contributions(contributions).err().expect("던져야 한다").to_string();
    assert!(error.contains(reason), "{error}");
}

#[test]
fn 시스템_프롬프트는_꽂은_순서대로_모으고_빈_글은_버린다() {
    let given = [prompting("첫째 도구 규칙"), SessionContribution::default(), prompting("  둘째 도구 규칙\n"), prompting("  ")];
    assert_eq!(merge_contributions(given).unwrap().system_prompt, ["첫째 도구 규칙", "둘째 도구 규칙"]);
}

#[test]
fn 묻지_않고_쓰는_도구는_합치고_플러그인_폴더는_한_번씩_잇는다() {
    let when: AutoAllowWhen = Rc::new(|_, _| true);
    let merged = merge_contributions([
        SessionContribution { auto_allow: names(&["mcp__turn__wrap_up", "mcp__turn__update_plan"]), plugin_dirs: names(&["/p/a"]), ..Default::default() },
        SessionContribution {
            auto_allow: names(&["mcp__turn__wrap_up"]),
            plugin_dirs: names(&["/p/a", "/p/b"]),
            auto_allow_when: Some(when.clone()),
            ..Default::default()
        },
        SessionContribution::default(),
    ])
    .unwrap();
    assert_eq!(merged.auto_allow.iter().collect::<Vec<_>>(), ["mcp__turn__wrap_up", "mcp__turn__update_plan"]);
    assert_eq!(merged.plugin_dirs, ["/p/a", "/p/b"]);
    assert_eq!(merged.auto_allow_when.len(), 1);
    assert!(Rc::ptr_eq(&merged.auto_allow_when[0], &when));
}

#[test]
fn mcp_서버는_이름이_겹치거나_열쇠와_서버_이름이_다르면_던진다() {
    let merged = merge_contributions([serving("turn", "turn"), serving("genui", "genui")]).unwrap();
    assert_eq!(merged.mcp_servers.iter().map(|server| server.name.as_str()).collect::<Vec<_>>(), ["turn", "genui"]);
    refused([serving("turn", "turn"), serving("turn", "turn")], "turn");
    refused([serving("turn", "genui"), SessionContribution::default()], "맞지 않습니다");
}

#[test]
fn 세션_env_는_얹고_이름이_겹치면_던진다() {
    let merged = merge_contributions([setting("A", "1"), setting("B", "2")]).unwrap();
    assert_eq!(merged.environment, IndexMap::from([("A".to_owned(), "1".to_owned()), ("B".to_owned(), "2".to_owned())]));
    refused([setting("A", "1"), setting("A", "2")], "A");
}

struct Gate(Result<Option<GateDecision>>);

impl SessionGate for Gate {
    fn decide(&self, _call: &GateCall) -> Result<Option<GateDecision>> {
        match &self.0 {
            Ok(decision) => Ok(decision.clone()),
            Err(error) => bail!("{error}"),
        }
    }
}

fn gate(decision: Option<GateDecision>) -> Rc<dyn SessionGate> {
    Rc::new(Gate(Ok(decision)))
}

fn call() -> GateCall {
    GateCall { tool_name: "Bash".to_owned(), input: json!({ "command": "ls" }).as_object().unwrap().clone(), ..Default::default() }
}

#[test]
fn 막는_것이_묻는_것을_이기고_묻는_것은_먼저_물은_사유를_쓴다() {
    let first = gate(Some(GateDecision::ask("하나")));
    let second = gate(Some(GateDecision::ask("둘")));
    let deny = gate(Some(GateDecision::deny("막음")));
    let pass = gate(None);
    assert_eq!(run_gates(&[pass.clone(), first.clone(), second.clone()], &call()), Some(GateDecision::ask("하나")));
    assert_eq!(run_gates(&[first, deny, second], &call()), Some(GateDecision::deny("막음")));
    assert_eq!(run_gates(&[pass.clone(), pass], &call()), None);
    assert_eq!(run_gates(&[], &call()), None);
}

#[test]
fn 관문이_던지면_묻는다_열린_채로_두지_않는다() {
    korean();
    let broken: Rc<dyn SessionGate> = Rc::new(Gate(Err(jskit::err!("boom"))));
    assert_eq!(run_gates(std::slice::from_ref(&broken), &call()).map(|decision| decision.kind), Some(GateKind::Ask));
    let deny = gate(Some(GateDecision::deny("막음")));
    assert_eq!(run_gates(&[broken, deny], &call()).map(|decision| decision.kind), Some(GateKind::Deny));
}
