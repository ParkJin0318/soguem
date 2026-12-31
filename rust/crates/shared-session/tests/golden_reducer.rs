mod support;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Once;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use indexmap::IndexSet;
use serde_json::{Map, Value, json};
use shared_session::*;
use support::*;

fn encoded(images: &[ImageAttachment]) -> Vec<Value> {
    images.iter().map(|image| json!({ "id": image.id, "mediaType": image.media_type, "data": STANDARD.encode(&image.data) })).collect()
}

fn state(model: &ConversationModel) -> Map<String, Value> {
    let queued: Vec<Value> = model.queued.iter().map(|message| json!({ "id": message.id, "text": message.text, "images": encoded(&message.images) })).collect();
    let state = json!({
        "revision": model.revision,
        "streamingItemID": model.streaming_item_id,
        "streamingMessageID": model.streaming_message_id,
        "streamingParentID": model.streaming_parent_id,
        "compactionID": model.compaction_id,
        "replaying": model.replaying,
        "pending": model.pending,
        "tasks": model.tasks,
        "background": model.background,
        "queued": queued,
        "images": model.images.borrow().iter().map(|(id, image)| json!([id, image])).collect::<Vec<_>>(),
        "askedToolIDs": model.asked_tool_ids,
        "turnToolIDs": model.turn_tool_ids,
        "index": model.index_by_id.iter().map(|(id, index)| json!([id, index])).collect::<Vec<_>>(),
        "status": model.status,
        "items": model.items,
    });
    let Value::Object(state) = state else { unreachable!() };
    state
}

fn derived_index(items: &[Value]) -> Value {
    let index: indexmap::IndexMap<&str, usize> = items.iter().enumerate().map(|(index, item)| (item["id"].as_str().unwrap(), index)).collect();
    index.iter().map(|(id, index)| json!([id, index])).collect()
}

fn patch_status(status: &mut Value, patch: &Value) {
    let status = status.as_object_mut().unwrap();
    for (key, value) in patch.as_object().unwrap() {
        match value {
            Value::Null => status.remove(key),
            value => status.insert(key.clone(), value.clone()),
        };
    }
}

fn patch_items(place: &str, items: &[Value], patch: &Value, before: &[Rc<ConversationItem>], after: &[Rc<ConversationItem>]) -> Vec<Value> {
    let mut patched = Vec::new();
    for part in patch.as_array().unwrap() {
        let Value::Array(run) = part else {
            patched.push(part.clone());
            continue;
        };
        let (from, count) = (run[0].as_u64().unwrap() as usize, run[1].as_u64().unwrap() as usize);
        for index in from..from + count {
            let same = after.get(patched.len()).is_some_and(|item| Rc::ptr_eq(item, &before[index]));
            assert!(same, "{place}: 바뀌지 않은 항목 {index} 가 새 참조가 됐다");
            patched.push(items[index].clone());
        }
    }
    patched
}

fn differ(place: &str, key: &str, actual: &Value, expected: &Value) {
    if actual == expected {
        return;
    }
    if let (Value::Array(actual), Value::Array(expected)) = (actual, expected)
        && actual.len() == expected.len()
    {
        for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
            assert!(actual == expected, "{place} {key}[{index}]\n  러스트 {actual}\n  원본   {expected}");
        }
    }
    panic!("{place} {key}\n  러스트 {actual}\n  원본   {expected}");
}

fn row_view(row: &TranscriptRow) -> Value {
    match row {
        TranscriptRow::Item { group, .. } => json!([row_id(row), group]),
        TranscriptRow::ToolGroup { group } => {
            let mut view = serde_json::to_value(group).unwrap();
            view["id"] = row_id(row).into();
            view["items"] = group.items.iter().map(|item| item.id.as_str()).collect();
            view
        }
        TranscriptRow::EditSummary { summary } => {
            let file = |file: &EditSummaryFile| {
                let calls: Vec<&str> = file.calls.iter().map(|call| call.tool_use_id.as_str()).collect();
                json!({ "path": file.path, "added": file.added, "removed": file.removed, "calls": calls, "name": file_name(file) })
            };
            json!({
                "id": row_id(row),
                "added": edit_summary_added(summary),
                "removed": edit_summary_removed(summary),
                "files": summary.files.iter().map(file).collect::<Vec<_>>(),
            })
        }
    }
}

fn subagents(model: &ConversationModel, calls: &[&Rc<ToolCall>]) -> Vec<Value> {
    let seen = |call: &&Rc<ToolCall>| subagent_view(&model.items, &call.tool_use_id, call.state == ToolCallState::Running, None);
    let shown = |item: &Rc<ConversationItem>| if item.id.contains(':') { json!(item) } else { json!([item.id, item.parent_tool_use_id]) };
    let view = |view: SubagentView| {
        let items: Vec<Value> = view.items.iter().map(shown).collect();
        let mut value = json!({ "title": view.title, "items": items, "needsFetch": view.needs_fetch });
        if let Some(subtitle) = view.subtitle {
            value["subtitle"] = subtitle.into();
        }
        value
    };
    calls.iter().filter_map(seen).map(view).collect()
}

fn views(model: &ConversationModel, at: i64) -> Value {
    let (status, items) = (&model.status, &model.items);
    let calls: Vec<&Rc<ToolCall>> = items.iter().filter_map(|item| item.call()).collect();
    let ids = items.iter().map(|item| item.id.clone()).chain(items.iter().map(|item| format!("sub:{}", item.id)));
    let expanded: IndexSet<String> = ids.step_by(2).collect();
    let rows = TranscriptLayout::rows(items, &expanded, status.is_turn_active);
    let closed = TranscriptLayout::rows(items, &IndexSet::new(), false);
    let phase = phase(model);
    let markdown = conversation_markdown(&ConversationExportInput { title: "대화", cwd: status.cwd.as_deref(), exported_at: at, items });
    let found = ["안녕", "HELLO", " ls ", "aB́", "없는말", ""]
        .map(|query| json!([TranscriptLayout::find_rows(&rows, query, false), TranscriptLayout::find_rows(&rows, query, true)]));
    let views = [
        ("phase", json!(phase)),
        ("phaseName", json!(phase_display_name(phase))),
        ("title", json!(display_title(model, "새 세션"))),
        ("display", display_items(model).iter().map(|item| item.id.as_str()).collect()),
        ("window", json!(context_window_label(status))),
        ("fraction", json!(context_fraction(status).map(jskit::Num))),
        ("compact", json!(auto_compact_warning(status))),
        ("limit", json!(rate_limit_warning(status, 1_766_000_000_000))),
        ("cost", json!(cost_label(status))),
        ("progress", json!(turn_progress(items, status.turn_started_at))),
        ("context", json!(context_label(status))),
        ("models", json!(model_choices(status))),
        ("efforts", json!(effort_choices(status))),
        ("modes", json!(mode_choices(status))),
        ("model", json!(model_label(status))),
        ("levels", json!(effort_levels(status))),
        ("effort", json!(effort_label(status))),
        ("mode", json!(permission_mode_label(status))),
        ("nextMode", json!(LiveSessionChoices::next_permission_mode(status))),
        ("tasks", json!(task_progress_label(model))),
        ("runs", calls.iter().map(|call| json!(tool_run_state(call))).collect()),
        ("exited", json!(has_exited(status))),
        ("own", json!(has_own_user_turn(items))),
        ("durations", items.iter().map(|item| json!(item_duration(item).map(jskit::Num))).collect()),
        ("markdown", json!(markdown)),
        ("replies", json!([1, 2, 3].map(|back| last_reply_text(items, back)))),
        ("rows", rows.iter().map(row_view).collect()),
        ("closed", closed.iter().map(row_id).collect()),
        ("found", json!(found)),
        ("shown", calls.iter().map(|call| json!(ToolCatalog::display(call))).collect()),
        ("subagents", json!(subagents(model, &calls))),
        ("handoff", json!(conversation_handoff(items, 700))),
        ("side", json!(jskit::text::len(&side_question_prompt(items, "지금 뭐 해?")))),
    ];
    Value::Object(views.into_iter().filter(|(_, value)| !value.is_null()).map(|(key, value)| (key.to_owned(), value)).collect())
}

fn play(sequence: &Value) {
    let mut model = new_conversation_model();
    let mut expected = state(&model);
    for (step, line) in sequence["steps"].as_array().unwrap().iter().enumerate() {
        let (at, patch) = (line["at"].as_i64().unwrap(), &line["patch"]);
        let place = format!("{} {step} {}", sequence["name"], line["event"]);
        let before = clone_model(&model);
        apply_at(&mut model, line["event"].clone(), at);

        let mut derived = expected.get("derived").is_none_or(|derived| derived == true);
        for (key, value) in patch.as_object().unwrap() {
            match key.as_str() {
                "items" => {
                    let patched = patch_items(&place, expected["items"].as_array().unwrap(), value, &before.items, &model.items);
                    expected.insert("items".to_owned(), patched.into());
                }
                "status" => patch_status(&mut expected["status"], value),
                "sameBackground" => assert!(Rc::ptr_eq(&before.background, &model.background), "{place}: 백그라운드 목록이 새 참조가 됐다"),
                "index" => {
                    derived = value.is_null();
                    expected.insert(key.clone(), value.clone());
                }
                _ => {
                    expected.insert(key.clone(), value.clone());
                }
            }
        }
        if derived {
            let index = derived_index(expected["items"].as_array().unwrap());
            expected.insert("index".to_owned(), index);
        }
        expected.insert("derived".to_owned(), derived.into());
        for (key, actual) in state(&model) {
            differ(&place, &key, &actual, &expected[&key]);
        }
        if let Some(shown) = line.get("views") {
            let actual = views(&model, at);
            let keys: IndexSet<&String> = shown.as_object().unwrap().keys().chain(actual.as_object().unwrap().keys()).collect();
            for key in keys {
                differ(&place, key, &actual[key], &shown[key]);
            }
        }
    }
}

fn golden_folder() -> PathBuf {
    std::env::var_os("GOLDEN_DIR").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden"), PathBuf::from)
}

fn replay_file(name: &str) {
    static ZONE: Once = Once::new();
    korean();
    let path = golden_folder().join(name);
    let golden: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    ZONE.call_once(|| unsafe { std::env::set_var("TZ", golden["zone"].as_str().unwrap()) });
    golden["sequences"].as_array().unwrap().iter().for_each(play);
}

#[test]
fn 뒤섞인_사건을_원본과_같은_상태로_접는다_1() {
    replay_file("reducer-1.json");
}

#[test]
fn 뒤섞인_사건을_원본과_같은_상태로_접는다_2() {
    replay_file("reducer-2.json");
}

#[test]
fn 뒤섞인_사건을_원본과_같은_상태로_접는다_3() {
    replay_file("reducer-3.json");
}
