mod support;

use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::{GateCall, tool_listing};
use jskit::rt::{LocalFuture, ready};
use jskit::{Result, Value, bail, err, json, value};
use server_knowledge::{
    KnowledgeGateContext, KnowledgeToolBackend, KnowledgeVia, knowledge_denial, knowledge_gate, knowledge_mcp_server, library_chunks, page_anchor,
};
use shared_protocol::{CliCall, KnowledgeIndexStatus};
use soguem_tools::{KnowledgeMcpEnvironment, answer_mcp, in_process_transport, knowledge_stdio_server, wt_error};

fn golden(name: &str) -> Value {
    support::korean();
    let path = format!("{}/tests/golden/{name}.json", env!("CARGO_MANIFEST_DIR"));
    json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn rows(value: &Value) -> &[Value] {
    value.as_array().unwrap()
}

fn context(value: &Value) -> KnowledgeGateContext {
    KnowledgeGateContext {
        roots: serde_json::from_value(value["roots"].clone()).unwrap(),
        has_wiki: value["hasWiki"] == true,
        has_meeting: value["hasMeeting"].as_bool(),
        via: value["via"].as_str().map(|via| if via == "cli" { KnowledgeVia::Cli } else { KnowledgeVia::Mcp }),
    }
}

#[test]
fn 관문의_판정이_원본과_같다() {
    let golden = golden("gate");
    let contexts: Vec<_> = rows(&golden["contexts"]).iter().map(context).collect();
    let mut wrong = Vec::new();
    for row in rows(&golden["denials"]) {
        let input = row["input"].as_object().unwrap();
        for (context, answer) in contexts.iter().zip(rows(&row["answers"])) {
            let expected = usize::try_from(answer.as_i64().unwrap()).ok().map(|at| golden["reasons"][at].as_str().unwrap().to_owned());
            let actual = knowledge_denial(row["tool"].as_str().unwrap(), input, row["cwd"].as_str(), false, context);
            if actual != expected {
                wrong.push(format!("{row}\n  {context:?}\n  원본 {expected:?}\n  여기 {actual:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}개가 다르다\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn 관문을_여는_명령이_원본과_같다() {
    let golden = golden("gate");
    let wiki = context(&golden["contexts"][0]);
    for row in rows(&golden["opens"]) {
        let wiki = wiki.clone();
        let gate = knowledge_gate(move || wiki.clone());
        let call = |tool: &str, input: Value| GateCall { tool_name: tool.to_owned(), input: input.as_object().unwrap().clone(), ..GateCall::default() };
        gate.decide(&call("Bash", value!({ "command": row["command"].clone() }))).unwrap();
        let open = gate.decide(&call("Grep", value!({ "pattern": "x", "path": "/no-other" }))).unwrap().is_none();
        assert_eq!(Value::from(open), row["open"], "{row}");
    }
}

#[test]
fn 문서를_자르는_결과가_원본과_같다() {
    let golden = golden("library");
    for row in rows(&golden["anchors"]) {
        assert_eq!(json::to_value(page_anchor(row["heading"].as_str())), row["anchor"], "{row}");
    }
    for row in rows(&golden["documents"]) {
        let made = library_chunks(row["text"].as_str().unwrap(), row["title"].as_str().unwrap(), row["markdown"] == true);
        assert_eq!(value!({ "title": made.title, "chunks": json::to_value(&made.chunks) }), row["value"], "{:?}", row["text"]);
    }
}

struct Backend {
    status: Option<Value>,
    reply: Value,
    sent: Rc<RefCell<Vec<Value>>>,
}

impl KnowledgeToolBackend for Backend {
    fn status(&self) -> Result<KnowledgeIndexStatus> {
        match &self.status {
            Some(status) => Ok(serde_json::from_value(status.clone())?),
            None => bail!("서버가 없다"),
        }
    }

    fn call_cli(&self, operation: &str, args: Value, _call: CliCall) -> LocalFuture<Result<Value>> {
        self.sent.borrow_mut().push(value!({ "operation": operation, "args": args }));
        ready(answer(&self.reply))
    }
}

fn answer(reply: &Value) -> Result<Value> {
    match (reply["error"].as_str(), reply["hint"].as_str()) {
        (Some(error), Some(hint)) => Err(wt_error(error, Some(hint))),
        (Some(error), None) => bail!("{error}"),
        _ => Ok(reply["value"].clone()),
    }
}

fn status(value: &Value) -> Option<Value> {
    (!value.is_null()).then(|| value.clone())
}

fn differ(wrong: &[String]) {
    assert!(wrong.is_empty(), "{}개가 다르다\n{}", wrong.len(), wrong.iter().take(10).cloned().collect::<Vec<_>>().join("\n"));
}

#[test]
fn 앱_세션의_지식_도구가_내는_정의와_글이_원본과_같다() {
    let golden = golden("mcp");
    let known = status(&golden["instructions"][3]["status"]);
    let server = |reply: Value, sent: &Rc<RefCell<Vec<Value>>>| {
        knowledge_mcp_server(Rc::new(Backend { status: known.clone(), reply, sent: sent.clone() }), Some("/no-vault/work".to_owned()))
    };
    let listing: Value = server(Value::Null, &Rc::default()).tools.iter().map(tool_listing).collect();
    assert_eq!(json::stringify(&listing), golden["listing"].as_str().unwrap());
    let kept = |at: &Value| golden["texts"][usize::try_from(at.as_u64().unwrap()).unwrap()].as_str().unwrap();
    let mut wrong = Vec::new();
    for row in rows(&golden["rows"]) {
        let name = row["name"].as_str().unwrap();
        let reply = row.get("reply").cloned().unwrap_or_else(|| value!({ "value": golden["defaults"][name].clone() }));
        let sent = Rc::default();
        let tool = server(reply, &sent).tools.into_iter().find(|tool| tool.name == name).unwrap();
        let result = json::stringify(&support::run(tool.call(row["args"].clone())).unwrap());
        let asked = json::stringify(&*sent.borrow());
        if result != kept(&row["result"]) || asked != kept(&row["sent"]) {
            wrong.push(format!("{name} {}\n  원본 {} {}\n  여기 {asked} {result}", row["args"], kept(&row["sent"]), kept(&row["result"])));
        }
    }
    differ(&wrong);
}

#[test]
fn 터미널_mcp_의_답이_원본과_글자까지_같다() {
    let golden = golden("mcp");
    let stdio = |status: &Value, app_session: bool| {
        let (status, search, links) = (status.clone(), golden["searches"][0].clone(), golden["links"][1].clone());
        let transport = in_process_transport(move |operation, _, _| {
            ready(match operation.as_str() {
                "knowledge.status" if status.is_null() => Err(err!("서버가 없다")),
                "knowledge.status" => Ok(status.clone()),
                "knowledge.search" => Ok(search.clone()),
                "knowledge.get" => Err(wt_error("색인에 없는 문서입니다: x", Some("안내"))),
                _ => Ok(links.clone()),
            })
        });
        knowledge_stdio_server(KnowledgeMcpEnvironment { app_session, transport: Some(transport) })
    };
    let ask = |status: &Value, app_session: bool, message: Value| {
        let server = stdio(status, app_session);
        support::run(async move { answer_mcp(server.as_ref(), &message).await }).unwrap().map(|reply| json::stringify(&reply))
    };
    let mut wrong = Vec::new();
    let mut same = |what: &dyn std::fmt::Display, found: Option<String>, wanted: &Value| {
        if found.as_deref() != wanted.as_str() {
            wrong.push(format!("{what}\n  원본 {wanted}\n  여기 {found:?}"));
        }
    };
    for row in rows(&golden["instructions"]) {
        let known = &row["status"];
        let inside = knowledge_mcp_server(Rc::new(Backend { status: status(known), reply: Value::Null, sent: Rc::default() }), None);
        assert_eq!(value!([inside.name, inside.version]), row["head"]);
        same(known, inside.instructions, &row["inside"]);
        let initialize = value!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } });
        same(known, ask(known, false, initialize.clone()), &row["terminal"]);
        same(known, ask(known, true, initialize), &row["session"]);
    }
    for row in rows(&golden["answers"]) {
        same(&row["message"], ask(&golden["instructions"][3]["status"], false, row["message"].clone()), &row["reply"]);
    }
    differ(&wrong);
}
