use jskit::text::{len, slice, trim_end, trim_start};
use serde::{Deserialize, Serialize};
use shared_base::{t, trim_whitespaces_and_newlines};

use crate::AgentKind;
use crate::conversation_model::{ConversationContent, ConversationItem};
use crate::tool_presentation::ToolPresentation;

const OPEN: &str = "<previous-conversation>";
const CLOSE: &str = "</previous-conversation>";

const HEAD: &str = "This session continues an earlier conversation that could not be carried over natively. The transcript below is that conversation, oldest first. Treat it as context you already have: do not reply to it or summarize it.";

const OMITTED: &str = "[… earlier turns omitted …]";

pub const HANDOFF_LIMIT: i64 = 120_000;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationHandoff {
    pub prompt: String,
    pub turns: i64,
    pub omitted: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EarlierSession {
    #[serde(rename = "sessionID")]
    pub session_id: String,
    pub agent: AgentKind,
    pub cwd: String,
}

#[derive(Default)]
struct Turns {
    done: Vec<String>,
    lines: Vec<String>,
    assistant_speaks: bool,
}

impl Turns {
    fn flush(&mut self) {
        if !self.lines.is_empty() {
            self.done.push(trim_end(&self.lines.join("\n")).to_owned());
        }
        self.lines.clear();
        self.assistant_speaks = false;
    }

    fn user(&mut self, body: String) {
        self.flush();
        self.lines.extend(["## User".to_owned(), String::new(), body, String::new()]);
    }

    fn assistant(&mut self, line: String) {
        if !self.assistant_speaks {
            self.lines.extend(["## Assistant".to_owned(), String::new()]);
        }
        self.lines.extend([line, String::new()]);
        self.assistant_speaks = true;
    }
}

fn user_body(item: &ConversationItem, text: &str) -> Option<String> {
    let text = trim_whitespaces_and_newlines(text);
    let attached = item.files.iter().flatten().map(|file| format!("@{}", file.path)).collect::<Vec<_>>().join(" ");
    let body = [attached.as_str(), text].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n");
    match (body.is_empty(), item.image_count) {
        (true, 0) => None,
        (true, _) => Some("[image]".to_owned()),
        (false, _) => Some(body),
    }
}

fn turn_blocks<T: AsRef<ConversationItem>>(items: &[T]) -> Vec<String> {
    let mut turns = Turns::default();
    for item in items.iter().map(AsRef::as_ref).filter(|item| item.parent_tool_use_id.is_none()) {
        match &item.content {
            ConversationContent::User { text } => {
                if let Some(body) = user_body(item, text) {
                    turns.user(body);
                }
            }
            ConversationContent::Assistant { text, .. } => {
                let text = trim_whitespaces_and_newlines(text);
                if !text.is_empty() {
                    turns.assistant(text.to_owned());
                }
            }
            ConversationContent::Tool { call } => {
                turns.assistant(format!("> tool · {}", ToolPresentation::one_line(&ToolPresentation::title(&call.name), &call.input, call.facts.as_ref())))
            }
            ConversationContent::Thinking { .. } | ConversationContent::Notice { .. } | ConversationContent::Card { .. } => {}
        }
    }
    turns.flush();
    turns.done
}

pub fn conversation_handoff<T: AsRef<ConversationItem>>(items: &[T], limit: impl Into<Option<i64>>) -> Option<ConversationHandoff> {
    let limit = limit.into().unwrap_or(HANDOFF_LIMIT);
    let turns: Vec<String> = turn_blocks(items).into_iter().filter(|turn| turn.starts_with("## User")).collect();
    let mut size = 0;
    let kept = turns
        .iter()
        .rev()
        .enumerate()
        .take_while(|(index, turn)| {
            size += len(turn) as i64;
            *index == 0 || size <= limit
        })
        .count();
    if kept == 0 {
        return None;
    }
    let omitted = turns.len() - kept;
    let mut body: Vec<String> = if omitted > 0 { vec![OMITTED.to_owned()] } else { Vec::new() };
    body.extend(turns.into_iter().skip(omitted));
    if let Some(newest) = body.last_mut().filter(|turn| len(turn) as i64 > limit) {
        *newest = format!("{}\n[… truncated …]", slice(newest, 0, limit));
    }
    Some(ConversationHandoff { prompt: format!("{OPEN}\n{HEAD}\n\n{}\n{CLOSE}", body.join("\n\n")), turns: kept as i64, omitted: omitted as i64 })
}

fn dropped_note(omitted: i64) -> String {
    if omitted <= 0 {
        return String::new();
    }
    t!(
        " Left out {omitted, plural, one {# older turn} other {# older turns}} because {omitted, plural, one {it was} other {they were}} too long.",
        omitted = omitted
    )
}

pub fn handoff_notice(handoff: &ConversationHandoff) -> String {
    t!(
        "Carried over {turns, plural, one {# earlier turn} other {# earlier turns}} as context. {turns, plural, one {It's} other {They're}} sent with your next message.{dropped}",
        turns = handoff.turns,
        dropped = dropped_note(handoff.omitted)
    )
}

pub fn switch_notice(label: &str, handoff: Option<&ConversationHandoff>) -> String {
    match handoff {
        None => t!("Continuing with {label}.", label = label),
        Some(handoff) => t!(
            "Continuing with {label}. {turns, plural, one {# earlier turn} other {# earlier turns}} will be sent as context with your next message.{dropped}",
            label = label,
            turns = handoff.turns,
            dropped = dropped_note(handoff.omitted)
        ),
    }
}

pub fn is_handoff(text: &str) -> bool {
    text.starts_with(OPEN)
}

pub fn strip_handoff(text: &str) -> String {
    let rest = text.strip_prefix(OPEN).and_then(|_| text.find(CLOSE)).map(|end| trim_start(&text[end + CLOSE.len()..]));
    rest.unwrap_or(text).to_owned()
}
