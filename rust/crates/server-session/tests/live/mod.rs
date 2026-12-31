#![allow(dead_code)]

use std::rc::Rc;

use agent_drivers::testing::{self, FakeAgent, FakeAgentInit};
use agent_drivers::{
    AgentError, AgentErrorCode, AgentKind, AgentSessionSpec, ClaudeAgentOptions, SessionAbilities, SessionClaims, SessionOpen, SessionUpdate, agent_error_code,
    claude_agent,
};
use jskit::Result;
use jskit::rt;
use serde_json::{Value, json};
use server_session::{AgentSessionStart, LiveSessionController, LiveSessionControllerInit};
use shared_session::{ConversationContent, ConversationItem, ConversationModel, Notice, NoticeKind, ToolCall};

pub fn spec() -> AgentSessionSpec {
    AgentSessionSpec::new(AgentKind::Claude, "/tmp/repo", "/bin/claude")
}

pub fn controller_with(agent: &Rc<FakeAgent>, assemble: impl FnOnce(&mut LiveSessionControllerInit)) -> Rc<LiveSessionController> {
    let mut start = AgentSessionStart::new(claude_agent(ClaudeAgentOptions::default()), spec());
    start.connection = Some(agent.clone());
    let mut init = LiveSessionControllerInit::new("c1", start);
    init.claims = Some(SessionClaims::new(|_| Ok(false)));
    assemble(&mut init);
    if let Some(open) = &init.start.open {
        agent.opening.replace(open.clone());
    }
    LiveSessionController::new(init)
}

pub fn controller(agent: &Rc<FakeAgent>) -> Rc<LiveSessionController> {
    controller_with(agent, |_| {})
}

pub fn fake() -> Rc<FakeAgent> {
    FakeAgent::new(FakeAgentInit::default())
}

pub fn able(abilities: SessionAbilities) -> Rc<FakeAgent> {
    FakeAgent::new(FakeAgentInit { abilities, ..Default::default() })
}

pub fn resume(session_id: &str) -> SessionOpen {
    SessionOpen::Resume { session_id: session_id.into(), replay: true }
}

#[track_caller]
pub fn until(condition: impl Fn() -> bool) -> impl Future<Output = ()> {
    let at = std::panic::Location::caller();
    async move {
        if let Err(error) = testing::until(condition).await {
            panic!("{error} ({at})");
        }
    }
}

pub fn started(live: &LiveSessionController) -> bool {
    let status = live.status();
    status.session_id.is_some() && status.is_starting != Some(true)
}

pub async fn booted(live: &Rc<LiveSessionController>) {
    live.start(None, None, None).unwrap();
    until(|| started(live)).await;
    rt::sleep(1).await;
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Line {
    User,
    Assistant,
    Thinking,
}

pub fn texts(model: &ConversationModel, line: Line) -> Vec<String> {
    let found = model.items.iter().filter_map(|item| match &item.content {
        ConversationContent::User { text } if line == Line::User => Some(text.clone()),
        ConversationContent::Assistant { text, .. } if line == Line::Assistant => Some(text.clone()),
        ConversationContent::Thinking { text, .. } if line == Line::Thinking => Some(text.clone()),
        _ => None,
    });
    found.collect()
}

pub fn user_texts(live: &LiveSessionController) -> Vec<String> {
    texts(&live.snapshot(), Line::User)
}

pub fn kind(item: &ConversationItem) -> &'static str {
    match item.content {
        ConversationContent::User { .. } => "user",
        ConversationContent::Assistant { .. } => "assistant",
        ConversationContent::Thinking { .. } => "thinking",
        ConversationContent::Tool { .. } => "tool",
        ConversationContent::Notice { .. } => "notice",
        ConversationContent::Card { .. } => "card",
    }
}

pub fn notices(live: &LiveSessionController) -> Vec<Notice> {
    let model = live.snapshot();
    let found = model.items.iter().filter_map(|item| match &item.content {
        ConversationContent::Notice { notice } => Some(notice.clone()),
        _ => None,
    });
    found.collect()
}

pub fn noticed(live: &LiveSessionController, text: &str) -> bool {
    notices(live).iter().any(|notice| notice.text.contains(text))
}

pub fn has_notice(live: &LiveSessionController, kind: NoticeKind) -> bool {
    notices(live).iter().any(|notice| notice.kind == kind)
}

pub fn has(live: &LiveSessionController, wanted: &str) -> bool {
    live.snapshot().items.iter().any(|item| kind(item) == wanted)
}

pub fn first_call(model: &ConversationModel) -> Option<Rc<ToolCall>> {
    model.items.iter().find_map(|item| item.call().cloned())
}

pub fn idle(live: &LiveSessionController) -> bool {
    !live.status().is_turn_active
}

pub fn prompted(agent: &FakeAgent) -> Vec<String> {
    agent.prompts.borrow().iter().map(|prompt| prompt.text.clone()).collect()
}

pub fn answers(agent: &Rc<FakeAgent>, text: &'static str) {
    agent.set_script(move |fake, input| async move {
        fake.say(&input.session_id, text);
        Ok(None)
    });
}

pub fn update(value: Value) -> SessionUpdate {
    serde_json::from_value(value).unwrap()
}

pub fn permission(session_id: &str, call: Value, options: &[(&str, &str, &str)]) -> Value {
    let options: Vec<Value> = options.iter().map(|(id, name, kind)| json!({ "optionId": id, "name": name, "kind": kind })).collect();
    json!({ "sessionId": session_id, "toolCall": call, "options": options })
}

#[track_caller]
pub fn refused<T>(result: Result<T>, text: &str) {
    let Err(error) = result else { panic!("거절하지 않았습니다: {text}") };
    assert!(error.message().contains(text), "{error}");
}

#[track_caller]
pub fn unsupported<T>(result: Result<T>) {
    let Err(error) = result else { panic!("거절하지 않았습니다") };
    assert_eq!(agent_error_code(&error), Some(AgentErrorCode::Unsupported), "{error}");
}

pub fn agent_error(code: AgentErrorCode, message: &str) -> jskit::Error {
    AgentError::new(code, message)
}
