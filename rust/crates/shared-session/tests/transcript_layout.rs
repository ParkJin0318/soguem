mod support;

use std::rc::Rc;

use indexmap::IndexSet;
use shared_session::*;
use support::*;

fn tool(id: &str, name: &str, kind: ToolKind, parent: Option<&str>) -> Rc<ConversationItem> {
    let call = ToolCall { kind: Some(kind), state: ToolCallState::Succeeded, ..new_tool_call(id, name) };
    Rc::new(ConversationItem { parent_tool_use_id: parent.map(str::to_owned), ..new_conversation_item(id, ConversationContent::Tool { call: Rc::new(call) }) })
}

fn assistant(id: &str, text: &str, parent: Option<&str>) -> Rc<ConversationItem> {
    Rc::new(ConversationItem {
        parent_tool_use_id: parent.map(str::to_owned),
        ..new_conversation_item(id, ConversationContent::Assistant { text: text.to_owned(), is_streaming: false })
    })
}

fn user() -> Rc<ConversationItem> {
    Rc::new(new_conversation_item("u1", ConversationContent::User { text: "찾아 줘".to_owned() }))
}

fn answer() -> Rc<ConversationItem> {
    assistant("a1", "끝", None)
}

fn child_text() -> Rc<ConversationItem> {
    assistant("c3", "하위 답", Some("agent"))
}

fn items() -> Vec<Rc<ConversationItem>> {
    vec![
        user(),
        tool("agent", "Agent", ToolKind::Other, None),
        tool("c1", "Read", ToolKind::Read, Some("agent")),
        tool("c2", "Bash", ToolKind::Execute, Some("agent")),
        child_text(),
        answer(),
    ]
}

fn ids(rows: &[TranscriptRow]) -> Vec<String> {
    rows.iter().map(row_id).collect()
}

fn summary(row: &TranscriptRow) -> &str {
    match row {
        TranscriptRow::ToolGroup { group } => &group.summary,
        _ => "",
    }
}

#[test]
fn 안쪽_항목은_본_대화에_서지_않고_띄운_호출_아래_한_줄로_접힌다() {
    korean();
    let rows = TranscriptLayout::rows(&items(), &IndexSet::new(), false);
    assert_eq!(ids(&rows), ["u1", "agent", &format!("group:{}", subagent_group_id("agent")), "a1"]);
    assert_eq!(summary(&rows[2]), "하위 에이전트 · 파일 1개 읽음 · 명령 1개 실행");
}

#[test]
fn 펼치면_안쪽_대화가_그_줄_아래에_선다() {
    korean();
    let group_id = subagent_group_id("agent");
    let rows = TranscriptLayout::rows(&items(), &IndexSet::from([group_id.clone()]), false);
    assert_eq!(ids(&rows), ["u1", "agent", &format!("group:{group_id}"), "c1", "c2", "c3", "a1"]);
    assert!(rows[3..6].iter().all(|row| matches!(row, TranscriptRow::Item { group: Some(group), .. } if *group == group_id)));
}

#[test]
fn 띄운_호출이_대화에_없으면_본_대화에_그대로_둔다() {
    korean();
    let rows = TranscriptLayout::rows(&[user(), child_text(), answer()], &IndexSet::new(), false);
    assert_eq!(ids(&rows), ["u1", "c3", "a1"]);
}

#[test]
fn 도구_없이_답만_낸_하위_에이전트() {
    korean();
    let rows = TranscriptLayout::rows(&[user(), tool("agent", "Agent", ToolKind::Other, None), child_text()], &IndexSet::new(), false);
    assert_eq!(summary(&rows[2]), "하위 에이전트의 답");
}
