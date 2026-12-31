use agent_drivers::{AgentDefinition, AgentRoots, ThinkingDisplay};
use serde_json::Value;

use crate::settings_files::settings_value;

pub fn accepts_peer_messages(definition: &dyn AgentDefinition, roots: &AgentRoots) -> bool {
    let files = definition.places().settings_files(roots);
    let inbound = files.iter().rev().find_map(|file| settings_value(&file.path, "crossSessionInbound"));
    inbound.is_none_or(|value| value != "refuse")
}

pub fn thinking_display(definition: &dyn AgentDefinition, roots: &AgentRoots) -> ThinkingDisplay {
    let files = definition.places().settings_files(roots);
    let shows = files.iter().rev().find_map(|file| settings_value(&file.path, "showThinkingSummaries").as_ref().and_then(Value::as_bool));
    if shows == Some(false) { ThinkingDisplay::Omitted } else { ThinkingDisplay::Summarized }
}
