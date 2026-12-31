use std::rc::Rc;

use shared_base::{first_line_code_points, t, tc};
use shared_protocol::{SessionHead, SessionNotificationKind};
use shared_session::{
    ConversationContent, ConversationItem, LiveSessionPhase, PendingInteraction, ToolKind, WRAP_UP_FULL_NAME, last_reply_text, wrap_up_content,
};

use crate::{AttentionRequest, LiveSession};

pub fn attention_request(session: &Rc<LiveSession>, head: &SessionHead, previous: LiveSessionPhase) -> Option<AttentionRequest> {
    let base = |kind, detail: Rc<dyn Fn() -> String>| AttentionRequest {
        kind,
        session_id: session.id.clone(),
        session_title: head.title.clone(),
        title: None,
        detail,
        summary: None,
        still_waiting: None,
    };
    if head.phase == LiveSessionPhase::AwaitingDecision {
        let pending = head.pending.first()?.clone();
        let kind = match &*pending {
            PendingInteraction::Elicitation { .. } => SessionNotificationKind::Question,
            _ => SessionNotificationKind::Permission,
        };
        return Some(base(kind, Rc::new(move || pending_detail(&pending))));
    }
    if head.phase != LiveSessionPhase::Ready || previous != LiveSessionPhase::Working || !head.queued.is_empty() {
        return None;
    }
    let detail = {
        let session = session.clone();
        move || {
            let model = session.model();
            match last_wrap_up_recap(&model.items).or_else(|| last_reply_text(&model.items, 1)) {
                Some(text) => first_line_code_points(&text, 120).to_owned(),
                None => t!("Finished responding"),
            }
        }
    };
    let waiting = session.clone();
    Some(AttentionRequest {
        summary: Some(Rc::new(|| None)),
        still_waiting: Some(Rc::new(move || waiting.phase() == LiveSessionPhase::Ready)),
        ..base(SessionNotificationKind::Idle, Rc::new(detail))
    })
}

fn last_wrap_up_recap(items: &[Rc<ConversationItem>]) -> Option<String> {
    for item in items.iter().rev() {
        match &item.content {
            ConversationContent::User { .. } => return None,
            ConversationContent::Tool { call } if call.name == WRAP_UP_FULL_NAME => return wrap_up_content(&call.input).map(|content| content.recap),
            _ => {}
        }
    }
    None
}

fn pending_detail(pending: &PendingInteraction) -> String {
    match pending {
        PendingInteraction::Permission(pending) if pending.request.kind == Some(ToolKind::SwitchMode) => t!("Approve the plan"),
        PendingInteraction::Permission(pending) => {
            t!("Allow {title}", title = pending.request.title.as_ref().unwrap_or(&pending.request.tool_name))
        }
        PendingInteraction::Elicitation { .. } => tc!("attention-request", "Waiting for your answer"),
        PendingInteraction::McpApproval { server, .. } => t!("Confirm using the project MCP server {server}", server = server),
    }
}
