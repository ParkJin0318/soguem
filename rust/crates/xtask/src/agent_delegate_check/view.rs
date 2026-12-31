use std::rc::Rc;

use agent_drivers::McpHttpEndpoints;
use httpkit::{HeaderMap, HeaderName, Method, Request, header_value};
use jskit::regex::RegexExt;
use jskit::{Result, Value, json, re, text, value};
use server_session::LiveSession;
use shared_session::{ConversationContent, ConversationItem, DELEGATE_FULL_NAME, SESSION_MCP_SERVER, ToolCall, delegated_task, delegated_worker_id};

use crate::agent_checks::{compact, tool_calls};

fn main_texts(session: &LiveSession, text_of: impl Fn(&ConversationContent) -> Option<String>) -> Vec<String> {
    let model = session.model();
    let main = model.items.iter().filter(|item: &&Rc<ConversationItem>| item.parent_tool_use_id.is_none());
    main.filter_map(|item| text_of(&item.content)).collect()
}

pub fn users(session: &LiveSession) -> Vec<String> {
    main_texts(session, |content| match content {
        ConversationContent::User { text, .. } => Some(text.to_string()),
        _ => None,
    })
}

pub fn replies(session: &LiveSession) -> Vec<String> {
    main_texts(session, |content| match content {
        ConversationContent::Assistant { text, .. } => Some(text::trim(text).to_owned()),
        _ => None,
    })
}

pub fn calls(session: &LiveSession) -> Vec<Rc<ToolCall>> {
    tool_calls(&session.model().items).cloned().collect()
}

pub fn tools_used(session: &LiveSession) -> Vec<String> {
    let used = |call: &Rc<ToolCall>| {
        let result = re!(r"\s+").replace_with(call.result.as_deref().unwrap_or(""), |_| " ".to_owned());
        format!("{} {}: {}", call.name, call.state, text::slice(&result, 0, 120))
    };
    calls(session).iter().map(used).collect()
}

pub fn notices(session: &LiveSession) -> Vec<String> {
    let model = session.model();
    let notice = |item: &Rc<ConversationItem>| match &item.content {
        ConversationContent::Notice { notice } => Some(text::slice(&format!("{}: {}", notice.kind, notice.text), 0, 200).to_owned()),
        _ => None,
    };
    model.items.iter().filter_map(notice).collect()
}

pub fn idle(session: &LiveSession) -> bool {
    let status = &session.model().status;
    status.session_id.is_some() && !status.is_turn_active && status.is_starting != Some(true)
}

pub fn worker_of(parent: &LiveSession, title: &str) -> Option<String> {
    let asked = |call: &Rc<ToolCall>| call.name == DELEGATE_FULL_NAME && delegated_task(&call.input).is_some_and(|task| task.title == title);
    calls(parent).iter().filter(|call| asked(call)).find_map(|call| delegated_worker_id(call.result.as_deref()))
}

pub fn result_turns(parent: &LiveSession, title: &str) -> Vec<String> {
    let start = format!("↩ {title} ");
    users(parent).into_iter().filter(|text| text.starts_with(&start)).collect()
}

pub async fn session_tools(session: &LiveSession) -> Result<Vec<String>> {
    let Some(server) = session.controller.spec.mcp_servers.iter().find(|server| server.name == SESSION_MCP_SERVER) else { return Ok(Vec::new()) };
    let mut headers = HeaderMap::new();
    for header in &server.headers {
        headers.insert(HeaderName::try_from(header.name.as_str()).map_err(std::io::Error::other)?, header_value(&header.value)?);
    }
    let body = json::stringify(&value!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }));
    let answer = McpHttpEndpoints::shared().handle(Request::new(Method::POST, &server.url, headers, body)?).await.read_text().await?;
    let listed = json::parse(&answer).unwrap_or_default();
    let tools = listed["result"]["tools"].as_array().cloned().unwrap_or_default();
    Ok(tools.iter().filter_map(|tool| Some(tool["name"].as_str()?.to_owned())).collect())
}

pub fn session_report(session: &Rc<LiveSession>) -> Value {
    let cut = |texts: Vec<String>, limit: i64| texts.iter().map(|text| text::slice(text, 0, limit).to_owned()).collect::<Vec<_>>();
    compact(value!({
        "title": session.title(),
        "agent": session.agent(),
        "startError": session.start_error(),
        "users": cut(users(session), 160),
        "replies": cut(replies(session), 200),
        "tools": tools_used(session),
        "notices": notices(session),
    }))
}
