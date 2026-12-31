mod support;

use serde_json::json;
use shared_session::*;
use support::*;

fn listed(model: &ConversationModel) -> Vec<String> {
    let usage = model.status.context_usage.as_ref().unwrap();
    listed_categories(usage).iter().map(|category| category.name.clone()).collect()
}

#[test]
fn 나눈_것이_실린_갱신은_통째로_받고_총량만_실린_갱신은_총량만_바꾼다() {
    korean();
    let mut model = new_conversation_model();
    let breakdown = context_usage_from_response(&json!({
        "totalTokens": 1200, "maxTokens": 200_000, "isAutoCompactEnabled": true, "autoCompactThreshold": 180_000,
        "categories": [
            { "name": "System prompt", "tokens": 900, "kind": "used" },
            { "name": "Messages", "tokens": 300, "kind": "used" },
            { "name": "MCP tools (deferred)", "tokens": 0, "isDeferred": true },
        ],
    }))
    .unwrap();
    update(&mut model, json!({ "kind": "usage", "used": 1200, "size": 200_000, "breakdown": breakdown }));
    assert_eq!(listed(&model), ["System prompt", "Messages"]);

    update(&mut model, json!({ "kind": "usage", "used": 5400, "size": 200_000 }));
    contains(&model.status.context_usage, json!({ "totalTokens": 5400, "maxTokens": 200_000, "isAutoCompactEnabled": true, "autoCompactThreshold": 180_000 }));
    assert_eq!(listed(&model), ["System prompt", "Messages"]);
}

#[test]
fn 나눠_알리지_않는_에이전트의_갱신은_총량만_선다() {
    korean();
    let mut model = new_conversation_model();
    update(&mut model, json!({ "kind": "usage", "used": 800, "size": 1_000_000 }));
    assert_eq!(
        serde_json::to_value(&model.status.context_usage).unwrap(),
        json!({ "categories": [], "totalTokens": 800, "maxTokens": 1_000_000, "isAutoCompactEnabled": false })
    );
}
