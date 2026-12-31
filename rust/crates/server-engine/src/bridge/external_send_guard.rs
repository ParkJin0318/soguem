use serde::{Deserialize, Serialize};
use shared_base::t;

use super::browser_shell::has_browser_action;
use super::desktop_shell::has_desktop_action;
use super::gh_send::has_gh_send;
use super::pre_tool_use::{PreToolUseDecision, PreToolUseHookOutput, pre_tool_use_output};
use super::soguem_send::{ConfirmedCall, confirmed_soguem_call};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GuardDecision {
    Ask { reason: String },
    Allow { reason: String },
    DefaultRules,
}

type NamedLists = &'static [(&'static str, &'static [&'static str])];

#[derive(Clone, Copy, Debug)]
pub struct ExternalSendGuard {
    pub direct_patterns: &'static [&'static str],
    pub write_verbs_by_object: NamedLists,
    pub in_process_tool_prefixes: &'static [&'static str],
    pub bash_send_patterns: &'static [&'static str],
    pub action_gated_tools: NamedLists,
}

impl Default for ExternalSendGuard {
    fn default() -> Self {
        Self::DEFAULT
    }
}

fn ask(reason: String) -> GuardDecision {
    GuardDecision::Ask { reason }
}

impl ExternalSendGuard {
    pub const DEFAULT: ExternalSendGuard = ExternalSendGuard {
        direct_patterns: &["send", "schedule_message", "reply", "approve", "merge_pull", "mergepull"],
        write_verbs_by_object: &[
            ("comment", &["add", "create", "update", "post"]),
            ("page", &["create", "update", "edit"]),
            ("canvas", &["create", "update", "edit"]),
            ("issue", &["edit", "update"]),
            ("review", &["create", "submit", "write"]),
        ],
        in_process_tool_prefixes: &["mcp__session__", "mcp__turn__", "mcp__preview__", "mcp__browser__", "mcp__genui__", "mcp__device__", "mcp__knowledge__"],
        bash_send_patterns: &[
            "gh pr comment",
            "gh pr review",
            "gh pr merge",
            "gh pr close",
            "gh pr reopen",
            "gh issue comment",
            "gh issue close",
            "gh issue reopen",
            "gh release create",
            "gh release edit",
            "gh gist create",
            "gh gist edit",
        ],
        action_gated_tools: &[("artifactcomments", &["reply", "resolve"]), ("artifact", &["reply", "resolve"])],
    };

    pub fn decision(&self, tool_name: &str, command: Option<&str>, action: Option<&str>) -> GuardDecision {
        let lowered = tool_name.to_lowercase();
        if lowered == "bash" || lowered == "monitor" {
            return match command.and_then(|command| self.send_reason(command)) {
                Some(reason) => ask(reason),
                None if lowered == "bash" => GuardDecision::Allow { reason: t!("Shell commands in a session are allowed automatically.") },
                None => GuardDecision::DefaultRules,
            };
        }
        if lowered.starts_with("mcp__") {
            return if self.tool_sends(&lowered) {
                ask(t!("A tool that sends something out. A person needs to confirm it."))
            } else {
                GuardDecision::Allow { reason: t!("MCP tools in a session are allowed automatically.") }
            };
        }
        let gated = self.action_gated_tools.iter().find(|(tool, _)| *tool == lowered);
        match (gated, action) {
            (Some((_, actions)), Some(action)) if actions.contains(&action.to_lowercase().as_str()) => {
                ask(t!("An action that sends something out. A person needs to confirm it."))
            }
            _ => GuardDecision::DefaultRules,
        }
    }

    fn send_reason(&self, command: &str) -> Option<String> {
        let lowered = command.to_lowercase();
        let flattened = lowered.split([' ', '\n']).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
        if self.bash_send_patterns.iter().any(|pattern| flattened.contains(pattern)) || has_gh_send(command) {
            return Some(t!("A command that sends something out. A person needs to confirm it."));
        }
        if confirmed_soguem_call(command) == Some(ConfirmedCall::External) {
            return Some(t!("A command that sends something out (--confirm). A person needs to confirm it."));
        }
        if has_desktop_action(command) {
            return Some(t!("A command that operates a desktop app (agent-desktop). A person needs to confirm it."));
        }
        has_browser_action(command).then(|| {
            t!("A command that operates a browser (agent-browser). It bypasses the app's built-in browser tools (browser_*), so a person needs to confirm it.")
        })
    }

    fn tool_sends(&self, lowered: &str) -> bool {
        !self.in_process_tool_prefixes.iter().any(|prefix| lowered.starts_with(prefix))
            && (self.direct_patterns.iter().any(|pattern| lowered.contains(pattern))
                || self.write_verbs_by_object.iter().any(|(object, verbs)| lowered.contains(object) && verbs.iter().any(|verb| lowered.contains(verb))))
    }

    pub fn hook_output(&self, tool_name: &str, command: Option<&str>, action: Option<&str>) -> Option<PreToolUseHookOutput> {
        match self.decision(tool_name, command, action) {
            GuardDecision::Ask { reason } => Some(pre_tool_use_output(PreToolUseDecision::Ask, &reason)),
            GuardDecision::Allow { reason } => Some(pre_tool_use_output(PreToolUseDecision::Allow, &reason)),
            GuardDecision::DefaultRules => None,
        }
    }
}

pub fn fail_closed_output() -> PreToolUseHookOutput {
    pre_tool_use_output(PreToolUseDecision::Ask, &t!("Couldn't check the send guard. Review the command yourself."))
}
