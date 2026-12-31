mod support;

use serde_json::json;
use shared_session::*;
use support::korean;

#[test]
fn 도구_실행_전_알림을_읽는다() {
    let event = hook_event_from_input(
        HookEventName::PreToolUse,
        &json!({
            "session_id": "s-1", "cwd": "/wt/a", "hook_event_name": "PreToolUse",
            "transcript_path": "/Users/me/.claude/projects/p/s-1.jsonl",
            "tool_name": "Bash", "tool_input": { "command": "npm test", "description": "테스트 실행" },
        }),
    );
    assert_eq!(event.session_id.as_deref(), Some("s-1"));
    assert_eq!(event.cwd.as_deref(), Some("/wt/a"));
    assert_eq!(event.transcript_path.as_deref(), Some("/Users/me/.claude/projects/p/s-1.jsonl"));
    assert_eq!(event.tool_name.as_deref(), Some("Bash"));
    assert_eq!(event.tool_input_summary.as_deref(), Some("테스트 실행"));
    assert_eq!(hook_event_display_detail(&event), "Bash — 테스트 실행");
}

#[test]
fn 동작으로_가르는_도구의_동작을_읽는다() {
    let input = json!({ "tool_name": "ArtifactComments", "tool_input": { "action": "reply", "thread_id": "t1" } });
    let event = hook_event_from_input(HookEventName::PreToolUse, &input);
    assert_eq!(event.tool_name.as_deref(), Some("ArtifactComments"));
    assert_eq!(event.tool_action.as_deref(), Some("reply"));
    let input = json!({ "tool_name": "Read", "tool_input": { "file_path": "/a" } });
    assert_eq!(hook_event_from_input(HookEventName::PreToolUse, &input).tool_action, None);
}

#[test]
fn 세션_시작의_까닭을_읽는다() {
    let event = hook_event_from_input(HookEventName::SessionStart, &json!({ "session_id": "s-2", "source": "resume" }));
    assert_eq!(event.source.as_deref(), Some("resume"));
    assert_eq!(hook_event_display_detail(&event), "SessionStart (resume)");
}

#[test]
fn 멈춤과_프롬프트와_알림을_읽는다() {
    korean();
    let stop = hook_event_from_input(HookEventName::Stop, &json!({ "session_id": "s" }));
    assert_eq!(stop.session_id.as_deref(), Some("s"));
    let prompt = hook_event_from_input(HookEventName::UserPromptSubmit, &json!({ "prompt": "PR 만들어줘" }));
    assert_eq!(hook_event_display_detail(&prompt), "PR 만들어줘");
    let notification = hook_event_from_input(HookEventName::Notification, &json!({ "message": "Claude needs your permission to use Bash" }));
    assert!(notification.message.unwrap().contains("permission"));
}

#[test]
fn 오브젝트가_아닌_입력도_사건이_된다() {
    let event = hook_event_from_input(HookEventName::Stop, &json!("{broken"));
    assert_eq!(event.name, HookEventName::Stop);
    assert_eq!(event.session_id, None);
}

#[test]
fn 긴_도구_입력은_자른다() {
    let input = json!({ "command": "x".repeat(200) });
    let summary = summarize_tool_input(input.as_object()).unwrap();
    assert_eq!(summary.chars().count(), 80);
    assert!(summary.ends_with('…'));
}
