mod support;

use std::rc::Rc;

use serde_json::{Value, json};
use shared_session::*;
use support::*;

fn tool(id: &str, started_at: i64, patch: Value) -> Rc<ConversationItem> {
    let mut call = json!({ "toolUseID": id, "name": "", "input": {}, "partialInput": "", "state": "running" });
    for (key, value) in patch.as_object().unwrap() {
        call[key] = value.clone();
    }
    let content = ConversationContent::Tool { call: Rc::new(read(&call)) };
    Rc::new(ConversationItem { started_at: Some(started_at), ..new_conversation_item(id, content) })
}

#[test]
fn 두_에이전트의_서브에이전트와_백그라운드_작업을_한_목록과_타임라인으로_모은다() {
    korean();
    let mut model = new_conversation_model();
    let claude = tool(
        "sub-claude",
        1_000,
        json!({
            "name": "Agent", "input": { "description": "코드베이스 탐색", "subagent_type": "Explore" },
            "subagent": { "type": "Explore", "task": "코드베이스 탐색" }, "state": "succeeded", "result": "탐색 완료",
        }),
    );
    model.items.push(Rc::new(ConversationItem { finished_at: Some(4_000), ..(*claude).clone() }));
    model.items.push(tool(
        "sub-agy",
        2_000,
        json!({
            "name": "invoke_subagent", "input": { "Role": "Test Runner", "TypeName": "research" },
            "subagent": { "type": "Test Runner", "task": "Test Runner" },
        }),
    ));
    let child = tool("child-1", 2_500, json!({ "name": "Bash", "input": { "command": "bun test" } }));
    model.items.push(Rc::new(ConversationItem { parent_tool_use_id: Some("sub-agy".to_owned()), ..(*child).clone() }));
    model.background = Rc::new(read(&json!([{ "id": "bg-1", "title": "dev server", "state": "running", "backgrounded": true, "startedAt": 1_500 }])));

    let list = background_task_list(&model).unwrap();
    assert_eq!(list.running.len() + list.finished.len(), 3);
    assert_eq!(list.running.len(), 2);
    assert_eq!(running_background_count(&model), 2);

    let layout = background_timeline(&list, 5_000, None).unwrap();
    assert_eq!(layout.bars.len(), 3);
    assert_eq!(layout.seconds, 4.0);

    let view = subagent_view(&model.items, "sub-agy", true, None).unwrap();
    assert_eq!(view.title, "Test Runner");
    assert_eq!(view.items.len(), 1);
    assert!(!view.needs_fetch);
}

#[test]
fn 턴이_끝난_뒤에도_도는_서브에이전트는_끝을_알릴_때까지_실행_중이다() {
    korean();
    let mut model = new_conversation_model();
    let tool = |model: &mut ConversationModel, at: i64, created: bool, mut update: Value| {
        update["toolCallId"] = json!("bg-agent");
        apply_at(model, json!({ "kind": "update", "update": { "kind": "toolCall", "created": created, "update": update } }), at);
    };
    tool(
        &mut model,
        1_000,
        true,
        json!({
            "name": "Agent", "kind": "other", "status": "in_progress",
            "rawInput": { "description": "조사", "subagent_type": "Explore", "run_in_background": true },
            "subagent": { "type": "Explore", "task": "조사" },
        }),
    );
    apply_at(&mut model, json!({ "kind": "turnEnded", "stopReason": "end_turn" }), 2_000);
    let running = background_task_list(&model).unwrap();
    let rows: Vec<_> = running.running.iter().map(|row| (row.id.as_str(), row.state)).collect();
    assert_eq!(rows, [("agent:bg-agent", BackgroundWorkState::Running)]);
    let layout = background_timeline(&running, 6_000, None).unwrap();
    contains(&layout.bars[0], json!({ "state": "running", "duration": "5.0초" }));
    assert_eq!(layout.now, Some(1.0));

    tool(&mut model, 9_000, false, json!({ "status": "completed", "text": "찾았습니다" }));
    let finished = background_task_list(&model).unwrap();
    assert!(finished.running.is_empty());
    contains(&finished.finished[0], json!({ "id": "agent:bg-agent", "state": "done", "span": { "start": 1_000, "end": 9_000 } }));
    let layout = background_timeline(&finished, 60_000, None).unwrap();
    contains(&layout.bars[0], json!({ "state": "done", "duration": "8.0초" }));

    let view = subagent_view(&model.items, "bg-agent", false, Some(&[])).unwrap();
    let shown: Vec<String> = view
        .items
        .iter()
        .map(|item| match &item.content {
            ConversationContent::Assistant { text, .. } => text.clone(),
            other => serde_json::to_value(other).unwrap()["kind"].as_str().unwrap().to_owned(),
        })
        .collect();
    assert_eq!(shown, ["찾았습니다", "notice"]);
}
