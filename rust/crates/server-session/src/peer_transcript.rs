use jskit::text;
use shared_base::t;
use shared_session::{AttachedSnippet, ConversationContent, LiveSessionPhase};

use crate::live_session::LiveSession;

const TRANSCRIPT_LINE_LIMIT: usize = 1200;
const MENTION_TAIL: usize = 8;

pub fn peer_state(session: &LiveSession) -> &'static str {
    match session.phase() {
        LiveSessionPhase::Working => "working",
        LiveSessionPhase::AwaitingDecision => "waiting on the user",
        _ => "idle",
    }
}

fn shortened(line: String) -> String {
    if line.chars().count() <= TRANSCRIPT_LINE_LIMIT {
        return line;
    }
    line.chars().take(TRANSCRIPT_LINE_LIMIT - 1).chain(['…']).collect()
}

pub fn peer_transcript(session: &LiveSession, last: usize) -> String {
    let model = session.model();
    let said = model.items.iter().rev().filter(|item| item.parent_tool_use_id.is_none()).filter_map(|item| {
        let (speaker, text) = match &item.content {
            ConversationContent::User { text, .. } => ("User", text),
            ConversationContent::Assistant { text, .. } => ("Assistant", text),
            _ => return None,
        };
        Some(text::trim(text)).filter(|text| !text.is_empty()).map(|text| shortened(format!("{speaker}: {text}")))
    });
    let mut lines: Vec<String> = said.take(last).collect();
    if lines.is_empty() {
        return "(no messages yet)".to_owned();
    }
    lines.reverse();
    lines.join("\n\n")
}

pub fn peer_mention_snippet(session: &LiveSession) -> AttachedSnippet {
    let title = session.title();
    let text = [
        format!(
            r#"Another session in this app: "{title}" (session_id: {}, folder: {}, {})."#,
            session.id,
            session.launch_target.directory,
            peer_state(session)
        ),
        "Its recent messages:".to_owned(),
        peer_transcript(session, MENTION_TAIL),
        "To read more of it, call the session tool read_session with that session_id.".to_owned(),
    ];
    AttachedSnippet { label: Some(t!("Session · {title}", title = title)), text: text.join("\n\n") }
}
