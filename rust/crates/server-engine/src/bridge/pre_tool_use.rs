use serde::{Deserialize, Serialize};
use serde_json::Value;

jskit::string_enum! {
    pub enum PreToolUseDecision { Ask = "ask", Allow = "allow", Deny = "deny" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreToolUseHookSpecificOutput {
    pub hook_event_name: String,
    pub permission_decision: PreToolUseDecision,
    pub permission_decision_reason: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreToolUseHookOutput {
    pub hook_specific_output: PreToolUseHookSpecificOutput,
}

pub fn pre_tool_use_output(decision: PreToolUseDecision, reason: &str) -> PreToolUseHookOutput {
    PreToolUseHookOutput {
        hook_specific_output: PreToolUseHookSpecificOutput {
            hook_event_name: "PreToolUse".to_owned(),
            permission_decision: decision,
            permission_decision_reason: reason.to_owned(),
        },
    }
}

pub fn hook_field<'a>(input: &'a Value, path: &[&str]) -> Option<&'a str> {
    path.iter().try_fold(input, |value, key| value.get(key))?.as_str()
}
