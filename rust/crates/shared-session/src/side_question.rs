use serde::{Deserialize, Serialize};

use crate::conversation_model::ConversationItem;
use crate::handoff::conversation_handoff;

pub const SIDE_QUESTION_CONTEXT_LIMIT: i64 = 60_000;

const INSTRUCTIONS: &str = "Answer the side question below briefly. \
It is asked on the side of the conversation above: use that conversation as context, but your answer is not added to it. \
You have no tools here, so answer from the context and what you already know, and say so when that is not enough. \
Answer in the language of the question.";

pub fn side_question_prompt<T: AsRef<ConversationItem>>(items: &[T], question: &str) -> String {
    let context = conversation_handoff(items, SIDE_QUESTION_CONTEXT_LIMIT).map(|handoff| format!("{}\n\n", handoff.prompt)).unwrap_or_default();
    format!("{context}<side-question>\n{INSTRUCTIONS}\n\n{question}\n</side-question>")
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SideExchange {
    pub id: String,
    pub question: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    pub asked_at: i64,
}

const SIDE_THREAD_LIMIT: usize = 6;

pub fn side_thread_question(previous: &[SideExchange], question: &str) -> String {
    let answered: Vec<String> = previous.iter().filter_map(|exchange| Some(format!("Q: {}\nA: {}", exchange.question, exchange.answer.as_ref()?))).collect();
    if answered.is_empty() {
        return question.to_owned();
    }
    let thread = answered[answered.len().saturating_sub(SIDE_THREAD_LIMIT)..].join("\n\n");
    format!("Earlier in this side thread:\n\n{thread}\n\nNow answer this follow-up: {question}")
}
