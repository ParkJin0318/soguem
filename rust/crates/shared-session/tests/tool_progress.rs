mod support;

use serde_json::json;
use shared_session::*;
use support::*;

fn call(model: &ConversationModel) -> &ToolCall {
    find(model, "t1")
}

#[test]
fn 진행_갱신은_도는_호출의_줄에_한마디로_서고_끝난_호출에는_보이지_않는다() {
    korean();
    let mut model = new_conversation_model();
    update(
        &mut model,
        json!({
            "kind": "toolCall", "created": true,
            "update": { "toolCallId": "t1", "name": "Agent", "status": "in_progress", "rawInput": { "prompt": "찾아라" } },
        }),
    );
    assert_eq!(tool_run_state(call(&model)), ToolRunState::Running { detail: None });
    update(
        &mut model,
        json!({
            "kind": "toolCall", "created": false,
            "update": { "toolCallId": "t1", "progress": { "activity": "Running tests", "toolUses": 3, "tokens": 22_212 } },
        }),
    );
    assert_eq!(call(&model).input, json!({ "prompt": "찾아라" }));
    assert_eq!(tool_run_state(call(&model)), ToolRunState::Running { detail: Some("Running tests · 도구 3번 · 22k 토큰".to_owned()) });
    update(&mut model, json!({ "kind": "toolCall", "created": false, "update": { "toolCallId": "t1", "status": "completed", "text": "끝" } }));
    assert_eq!(tool_run_state(call(&model)), ToolRunState::Done);
}

#[test]
fn 처음_보는_호출의_진행은_줄을_세우지_않는다() {
    korean();
    let mut model = new_conversation_model();
    update(&mut model, json!({ "kind": "toolCall", "created": false, "update": { "toolCallId": "ghost", "progress": { "toolUses": 1 } } }));
    assert_eq!(model.items.len(), 0);
}

#[test]
fn 한마디는_실린_것만_잇고_긴_글은_줄인다() {
    korean();
    let label = |progress| tool_progress_label(&read(&progress));
    assert_eq!(label(json!({})), None);
    assert_eq!(label(json!({ "toolUses": 0, "tokens": 0 })), None);
    assert_eq!(label(json!({ "toolUses": 2 })).as_deref(), Some("도구 2번"));
    assert_eq!(label(json!({ "activity": format!("{}\n둘째 줄", "가".repeat(80)) })), Some(format!("{}…", "가".repeat(59))));
}

#[test]
fn 너무_깊은_입력과_결과는_글로_남아_화면이_대화를_읽는다() {
    korean();
    let deep = (0..120).fold(json!("바닥"), |inner, _| json!({ "안": inner }));
    let mut model = new_conversation_model();
    update(
        &mut model,
        json!({
            "kind": "toolCall", "created": true,
            "update": { "toolCallId": "t1", "name": "Agent", "status": "in_progress", "rawInput": deep.clone() },
        }),
    );
    update(&mut model, json!({ "kind": "toolCall", "created": false, "update": { "toolCallId": "t1", "status": "completed", "rawOutput": deep.clone() } }));
    let call = call(&model);
    assert_eq!(call.input, json!({ "arguments": deep.to_string() }));
    assert_eq!(call.result, Some(deep.to_string()));
    let sent = serde_json::to_string(&json!({ "state": { "sessions": [{ "model": { "items": [call] } }] } })).unwrap();
    assert!(serde_json::from_str::<serde_json::Value>(&sent).is_ok());
}
