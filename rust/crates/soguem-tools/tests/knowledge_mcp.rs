use std::cell::RefCell;
use std::rc::Rc;

use jskit::{Map, Value, bail, json, value};
use soguem_tools::app::client::{AppTransport, in_process_transport};
use soguem_tools::app::invoke::InvokeScope;
use soguem_tools::app::knowledge_text::{
    FRAME_HEADINGS_DESCRIPTION, FRAME_TYPES_DESCRIPTION, GET_DESCRIPTION, LINKS_DESCRIPTION, QUERY_DESCRIPTION, SEARCH_DESCRIPTION, WITHIN_DESCRIPTION,
    search_text,
};
use soguem_tools::app::mcp::{ToolReply, answer_mcp, call_tool, tool_definitions};
use soguem_tools::app::protocol::APP_OPERATIONS;
use soguem_tools::commands::knowledge::{KNOWLEDGE_MCP_NAME, KnowledgeMcpEnvironment, knowledge_namespace, knowledge_stdio_server};
use soguem_tools::core::errors::wt_error;

type Calls = Rc<RefCell<Vec<Value>>>;

fn search_result() -> Value {
    value!({
        "mode": "hybrid", "reranked": true,
        "hits": [{
            "rank": 1, "id": "meeting:m1", "source": "meeting", "sourceLabel": "미팅", "title": "주간 회의", "heading": "주간 회의 > 결정",
            "snippet": "로그인 기기는 셋까지", "text": "로그인 기기는 셋까지로 정했다", "location": "soguem meeting show m1",
        }],
    })
}

fn transport(calls: &Calls) -> AppTransport {
    let calls = calls.clone();
    in_process_transport(move |operation, args, _| {
        calls.borrow_mut().push(value!({ "operation": operation, "args": args }));
        async move {
            Ok(match operation.as_str() {
                name if name == APP_OPERATIONS.knowledge_status => value!({
                    "sources": [{ "name": "wiki", "label": "위키", "documents": 3 }], "chunks": 3, "denseChunks": 3, "embeddedChunks": 3,
                    "embedding": true, "rerank": true, "indexing": { "running": false },
                }),
                name if name == APP_OPERATIONS.knowledge_links => value!({
                    "id": "wiki:a.html", "title": "A", "outgoing": [{ "id": "wiki:b.html", "title": "B", "rel": "contradicts" }], "incoming": [], "near": [],
                }),
                name if name == APP_OPERATIONS.knowledge_search => search_result(),
                name if name == APP_OPERATIONS.knowledge_get => {
                    let id = args["id"].as_str().unwrap();
                    return Err(wt_error(&format!("색인에 없는 문서입니다: {id}"), Some("search 결과의 id 를 그대로 넘긴다.")));
                }
                _ => bail!("모르는 연산 {operation}"),
            })
        }
    })
}

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => panic!("객체가 아니다"),
    }
}

fn call(name: &str, args: Value, calls: &Calls) -> ToolReply {
    let scope = InvokeScope { transport: Some(transport(calls)), ..InvokeScope::default() };
    jskit::rt::run(async move { call_tool(&knowledge_namespace(), name, &object(args), scope).await }).unwrap()
}

#[test]
fn 커맨드_선언에서_지은_스키마가_손으로_짜던_것과_같다_세션이_받는_도구_계약이_그대로다() {
    assert_eq!(
        json::to_value(tool_definitions(&knowledge_namespace()).unwrap()),
        value!([
            {
                "name": "search", "description": SEARCH_DESCRIPTION,
                "inputSchema": {
                    "type": "object", "required": ["query"],
                    "properties": {
                        "query": { "type": "string", "description": QUERY_DESCRIPTION },
                        "sources": {
                            "type": "array", "items": { "type": "string", "enum": ["wiki", "meeting", "session", "library"] },
                            "description": "찾을 소스 — 없으면 wiki·meeting. 지난 세션은 session 을 줄 때만 찾는다",
                        },
                        "within": { "type": "string", "description": WITHIN_DESCRIPTION },
                        "k": { "type": "integer", "minimum": 1, "maximum": 30, "description": "결과 수(기본 10)" },
                    },
                },
            },
            {
                "name": "get", "description": GET_DESCRIPTION,
                "inputSchema": {
                    "type": "object", "required": ["id"],
                    "properties": {
                        "id": { "type": "string", "description": "search 결과의 id(`<소스>:<열쇠>`)" },
                        "offset": { "type": "integer", "minimum": 0, "description": "앞 답의 next" },
                    },
                },
            },
            {
                "name": "links", "description": LINKS_DESCRIPTION,
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "id": { "type": "string", "description": "search 결과의 id·vault 상대 경로(`wiki/concepts/x.html`)·slug" },
                        "file": { "type": "string", "description": "색인 밖의 위키 파일 절대 경로 — worktree 에서 방금 쓴 쪽" },
                        "k": { "type": "integer", "minimum": 1, "maximum": 30, "description": "가까운 쪽 수(기본 5)" },
                        "frameHeadings": { "type": "array", "items": { "type": "string" }, "description": FRAME_HEADINGS_DESCRIPTION },
                        "frameHeadTypes": { "type": "array", "items": { "type": "string" }, "description": FRAME_TYPES_DESCRIPTION },
                    },
                },
            },
        ])
    );
}

#[test]
fn search_는_서버의_연산으로_가고_cli_의_compact_글을_그대로_돌려준다_하이픈으로_시작하는_질의도_질의다() {
    let calls = Calls::default();
    let reply = call("search", value!({ "query": "-로그인 기기", "sources": ["meeting"], "k": 3 }), &calls);
    assert_eq!(
        *calls.borrow(),
        [value!({ "operation": APP_OPERATIONS.knowledge_search, "args": { "query": "-로그인 기기", "sources": ["meeting"], "k": 3 } })]
    );
    let text = search_text("-로그인 기기", &serde_json::from_value(search_result()).unwrap());
    assert_eq!(reply, ToolReply { text, is_error: false });
}

#[test]
fn 선언이_받지_않는_값은_커맨드가_돌기_전에_끊고_까닭을_오류_글로_돌려준다_서버에_닿지_않는다() {
    let calls = Calls::default();
    let reply = call("search", value!({ "query": "x", "sources": ["nope"] }), &calls);
    assert!(reply.is_error);
    assert!(reply.text.contains("알 수 없는 --source: nope"));
    assert!(calls.borrow().is_empty());
}

#[test]
fn 서버의_실패는_오류와_안내를_함께_싣는다() {
    let reply = call("get", value!({ "id": "wiki:없음.html", "offset": 20000 }), &Calls::default());
    let text = "error: 색인에 없는 문서입니다: wiki:없음.html\nhint:  search 결과의 id 를 그대로 넘긴다.".to_owned();
    assert_eq!(reply, ToolReply { text, is_error: true });
}

#[test]
fn 배열_인자는_원소마다_플래그가_되고_선언에_없는_인자는_버린다() {
    let calls = Calls::default();
    call("links", value!({ "file": "/vault/wiki/a.html", "frameHeadings": ["한계", "이어진 쪽"], "extra": 1 }), &calls);
    assert_eq!(
        *calls.borrow(),
        [value!({ "operation": APP_OPERATIONS.knowledge_links, "args": { "file": "/vault/wiki/a.html", "frameHeadings": ["한계", "이어진 쪽"] } })]
    );
}

#[test]
fn 도구가_아닌_커맨드는_부를_수_없다() {
    assert_eq!(call("sync", value!({}), &Calls::default()), ToolReply { text: "모르는 도구입니다: sync".to_owned(), is_error: true });
}

fn answer(app_session: bool, calls: &Calls, message: Value) -> Option<Value> {
    let server = knowledge_stdio_server(KnowledgeMcpEnvironment { app_session, transport: Some(transport(calls)) });
    jskit::rt::run(async move { answer_mcp(server.as_ref(), &message).await }).unwrap()
}

#[test]
fn 터미널_세션은_search_get_links_를_앱_세션과_같은_이름으로_받는다_서버가_띄운_세션에는_도구가_없다() {
    let calls = Calls::default();
    let tools = answer(false, &calls, value!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).unwrap();
    let listed = tools["result"]["tools"].as_array().unwrap();
    assert_eq!(listed.iter().map(|tool| tool["name"].as_str().unwrap()).collect::<Vec<_>>(), ["search", "get", "links"]);
    assert!(listed.iter().all(|tool| tool["_meta"]["anthropic/alwaysLoad"] == true));
    let in_app = answer(true, &calls, value!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap();
    assert_eq!(in_app["result"]["tools"], value!([]));
    let init = answer(false, &calls, value!({ "jsonrpc": "2.0", "id": 3, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } })).unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], KNOWLEDGE_MCP_NAME);
    assert!(init["result"]["instructions"].as_str().unwrap().contains("위키 3건"));
    assert_eq!(answer(false, &calls, value!({ "jsonrpc": "2.0", "method": "notifications/initialized" })), None);
}

#[test]
fn links_는_서버의_연산으로_가고_rel_을_글에_싣는다() {
    let calls = Calls::default();
    let message = value!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": "links", "arguments": { "id": "a" } } });
    let reply = answer(false, &calls, message).unwrap();
    assert_eq!(calls.borrow().last(), Some(&value!({ "operation": APP_OPERATIONS.knowledge_links, "args": { "id": "a" } })));
    assert_eq!(reply["result"]["isError"], false);
    assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("rel=contradicts"));
}
