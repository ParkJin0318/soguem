mod support;

use serde_json::{Value, json};
use shared_session::*;
use support::*;

fn done(id: &str) -> Value {
    json!({ "kind": "toolCall", "created": false, "update": { "toolCallId": id, "status": "completed" } })
}

fn tool_call(id: &str, name: &str, input: Value) -> Value {
    json!({ "kind": "toolCall", "created": true, "update": { "toolCallId": id, "name": name, "status": "pending", "rawInput": input } })
}

fn statuses(tasks: &[TaskEntry]) -> Vec<TaskStatus> {
    tasks.iter().map(|task| task.status).collect()
}

#[test]
fn items_로_세우고_advance_done_start_로_옮긴다() {
    korean();
    let mut tasks = Vec::new();
    let steps = json!({ "items": [
        { "content": "살펴보기", "status": "in_progress" }, { "content": "고치기", "status": "pending" }, { "content": "확인", "status": "pending" },
    ] });
    assert_eq!(apply_plan_update(&mut tasks, &steps).as_deref(), Ok("Plan shown (3 steps)."));
    assert_eq!(apply_plan_update(&mut tasks, &json!({ "advance": true })).as_deref(), Ok("Plan updated: step 2 of 3 is in progress."));
    assert!(apply_plan_update(&mut tasks, &json!({ "done": [2], "start": 3 })).is_ok());
    assert_eq!(statuses(&tasks), [TaskStatus::Completed, TaskStatus::Completed, TaskStatus::InProgress]);
    assert!(apply_plan_update(&mut tasks, &json!({ "done": [9] })).is_err());
    assert!(apply_plan_update(&mut tasks, &json!({})).is_err());
}

#[test]
fn 리듀서는_끝난_호출만_한_번씩_적용하고_wrap_up_은_목록을_끝낸다() {
    korean();
    let mut model = new_conversation_model();
    let first = json!({
        "scope": "first_task", "items": [{ "content": "하나", "status": "in_progress" }, { "content": "둘", "status": "pending" }],
    });
    update(&mut model, tool_call("t1", UPDATE_PLAN_FULL_NAME, first));
    update(&mut model, done("t1"));
    update(&mut model, tool_call("t2", UPDATE_PLAN_FULL_NAME, json!({ "advance": true })));
    assert_eq!(statuses(&model.tasks), [TaskStatus::InProgress, TaskStatus::Pending]);
    update(&mut model, done("t2"));
    update(&mut model, done("t2"));
    let shown: Vec<_> = model.tasks.iter().map(|task| (task.subject.as_str(), task.status)).collect();
    assert_eq!(shown, [("하나", TaskStatus::Completed), ("둘", TaskStatus::InProgress)]);
    update(&mut model, tool_call("t4", &canonical_tool_name("mcp_turn_wrap_up"), json!({ "recap": "다 했습니다." })));
    update(&mut model, done("t4"));
    assert_eq!(WRAP_UP_FULL_NAME, "mcp__turn__wrap_up");
    assert!(model.tasks.iter().all(|task| task.status == TaskStatus::Completed));
}

#[test]
fn 요약이_없으면_상자도_없고_질문이_없으면_단추를_버린다() {
    korean();
    let content = |input: Value| wrap_up_content(&input).map(|content| serde_json::to_value(content).unwrap());
    assert_eq!(content(json!({ "ask": "할까요?" })), None);
    assert_eq!(content(json!({ "recap": "고쳤습니다.", "actions": [{ "label": "네" }] })), Some(json!({ "recap": "고쳤습니다.", "actions": [] })));
    assert_eq!(
        content(json!({
            "recap": "고쳤습니다.", "ask": "커밋할까요?", "blocked": true,
            "actions": [
                { "action": "commit" }, { "label": "아직", "message": "커밋하지 말고 기다려 주십시오" }, { "label": "셋째" }, { "action": "deploy" },
            ],
        })),
        Some(json!({
            "recap": "고쳤습니다.", "ask": "커밋할까요?", "blocked": true,
            "actions": [{ "kind": "app", "action": "commit" }, { "kind": "reply", "label": "아직", "message": "커밋하지 말고 기다려 주십시오" }],
        }))
    );
}
