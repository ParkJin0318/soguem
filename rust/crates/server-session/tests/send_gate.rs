mod workspace;

use agent_drivers::{AgentDefinition, AgyAgentOptions, ClaudeAgentOptions, GateEntry, GateHooks, agy_agent, claude_agent};
use serde_json::{Value, json};
use server_session::{run_gates, send_gate};
use workspace::korean;

const KEY: &str = "send-gate-test";

fn answered(definition: &dyn AgentDefinition, payload: &Value) -> Value {
    korean();
    let _held = GateHooks::shared().register(KEY, GateEntry::new(|call| run_gates(&[send_gate()], call)));
    GateHooks::shared().answer(KEY, definition.gate(), payload)
}

fn claude(tool: &str, input: Value, mode: Option<&str>) -> Value {
    let mut payload = json!({ "hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input });
    if let Some(mode) = mode {
        payload["permission_mode"] = json!(mode);
    }
    answered(&*claude_agent(ClaudeAgentOptions::default()), &payload)
}

fn agy(command: &str) -> Value {
    let payload = json!({ "hookEventName": "PreToolUse", "toolCall": { "name": "run_command", "args": { "CommandLine": command } } });
    answered(&*agy_agent(AgyAgentOptions::default()), &payload)
}

fn sending() -> Value {
    json!({ "command": "gh pr comment 12 --body-file -" })
}

#[test]
fn 발신_명령은_권한_창으로_묻는다() {
    for mode in [Some("default"), Some("acceptEdits"), Some("auto"), Some("plan"), None] {
        let output = claude("Bash", sending(), mode);
        assert_eq!(output["hookSpecificOutput"]["permissionDecision"], "ask", "{mode:?}");
    }
}

#[test]
fn 권한_건너뛰기에서는_끼어들지_않는다() {
    let bypass = Some("bypassPermissions");
    assert_eq!(claude("Bash", sending(), bypass), json!({}));
    assert_eq!(claude("mcp__slack__send_message", json!({}), bypass), json!({}));
    assert_eq!(claude("ArtifactComments", json!({ "action": "reply" }), bypass), json!({}));
}

#[test]
fn 발신이_아닌_호출은_어느_모드에서도_끼어들지_않는다() {
    assert_eq!(claude("Bash", json!({ "command": "git status" }), Some("default")), json!({}));
}

#[test]
fn agy_의_발신은_늘_묻고_끼어들지_않을_때는_빈_출력이다() {
    assert_eq!(agy("gh pr comment 12 --body x")["decision"], "force_ask");
    assert_eq!(agy("git status"), Value::Null);
}
