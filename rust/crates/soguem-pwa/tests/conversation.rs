use std::collections::HashSet;
use std::rc::Rc;

use serde_json::{Value, json};
use shared_protocol::{LiveSessionsState, SessionHead, SessionListState};
use shared_session::{
    CommandCard, CommandEntry, ConversationItem, DiffLine, ElicitationField, FieldValue, PendingInteraction, PermissionRequest, RewindPreview, RewindScope,
    TaskEntry,
};
use soguem_pwa::components::chat::{closed_past, find_past, folder_name, rewind_options, task_card_title};
use soguem_pwa::components::chat_list::{child_counts, elapsed_seconds, group_positions, live_box, visible_items};
use soguem_pwa::components::composer::{matching_commands, quote_line, session_facts};
use soguem_pwa::components::items::{GroupPosition, card_body, diff_text, duration_label};
use soguem_pwa::components::pending_cards::{card_title, is_https, permission_detail, toggled_value};

fn read<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).unwrap()
}

fn item(id: &str, content: Value) -> Rc<ConversationItem> {
    read(json!({ "id": id, "content": content, "imageCount": 0 }))
}

fn user(id: &str) -> Rc<ConversationItem> {
    item(id, json!({ "kind": "user", "text": "질문" }))
}

fn thinking(id: &str, text: &str, is_streaming: bool) -> Rc<ConversationItem> {
    item(id, json!({ "kind": "thinking", "text": text, "isStreaming": is_streaming }))
}

fn tool(id: &str, name: &str, parent: Option<&str>) -> Rc<ConversationItem> {
    let mut value = json!({
        "id": id, "imageCount": 0,
        "content": { "kind": "tool", "call": { "toolUseID": id, "name": name, "input": {}, "partialInput": "", "state": "succeeded" } },
    });
    if let Some(parent) = parent {
        value["parentToolUseID"] = json!(parent);
    }
    read(value)
}

fn ids(items: &[Rc<ConversationItem>]) -> Vec<&str> {
    items.iter().map(|item| item.id.as_str()).collect()
}

#[test]
fn 하위_작업은_펼쳤을_때만_보인다() {
    let items = [user("u"), tool("task", "Task", None), tool("a", "Read", Some("task")), tool("b", "Read", Some("task")), tool("c", "Read", Some("b"))];
    assert_eq!(ids(&visible_items(&items, &HashSet::new())), ["u", "task"]);
    assert_eq!(ids(&visible_items(&items, &HashSet::from(["task".to_owned()]))), ["u", "task", "a", "b"]);
    let counts = child_counts(&items);
    assert_eq!(counts.get("task"), Some(&2));
    assert_eq!(counts.get("b"), Some(&1));
    assert_eq!(counts.get("a"), None);
}

#[test]
fn 계획_갱신과_빈_생각은_숨긴다() {
    let items = [
        thinking("빈", "", false),
        thinking("흐름", "", true),
        thinking("글", "생각", false),
        tool("plan", "mcp__turn__update_plan", None),
        tool("wrap", "mcp__turn__wrap_up", None),
    ];
    assert_eq!(ids(&visible_items(&items, &HashSet::new())), ["흐름", "글", "wrap"]);
}

#[test]
fn 마지막_턴의_마무리_상자만_누를_수_있다() {
    let wrap = |id| tool(id, "mcp__turn__wrap_up", None);
    assert_eq!(live_box(&[user("u"), wrap("w1"), thinking("t", "", false)]), Some("w1"));
    assert_eq!(live_box(&[wrap("w1"), user("u")]), None);
    assert_eq!(live_box(&[user("u"), wrap("w1"), wrap("w2")]), Some("w2"));
    assert_eq!(live_box(&[user("u"), tool("w", "mcp__turn__wrap_up", Some("task"))]), None);
    assert_eq!(live_box(&[]), None);
}

#[test]
fn 이어진_도구는_한_묶음이_된다() {
    use GroupPosition::{First, Last, Middle, Solo};
    let items = [
        tool("a", "Read", None),
        tool("b", "Read", None),
        tool("c", "Read", None),
        user("u"),
        tool("d", "Bash", None),
        tool("w", "mcp__turn__wrap_up", None),
        tool("e", "Task", None),
        tool("f", "Read", Some("e")),
        tool("g", "Read", Some("e")),
        tool("h", "Read", None),
        tool("i", "Read", None),
    ];
    assert_eq!(group_positions(&items), [First, Middle, Last, Solo, Solo, Solo, Solo, First, Last, First, Last]);
}

#[test]
fn 일한_시간을_초로_센다() {
    assert_eq!(elapsed_seconds(10_000, 9_000), 0);
    assert_eq!(elapsed_seconds(10_000, 10_499), 0);
    assert_eq!(elapsed_seconds(10_000, 10_500), 1);
    assert_eq!(elapsed_seconds(10_000, 75_000), 65);
    assert_eq!(duration_label(None), None);
    assert_eq!(duration_label(Some(0.99)), None);
    assert_eq!(duration_label(Some(1.0)).as_deref(), Some("1.0s"));
    assert_eq!(duration_label(Some(9.94)).as_deref(), Some("9.9s"));
    assert_eq!(duration_label(Some(10.5)).as_deref(), Some("11s"));
    assert_eq!(duration_label(Some(61.4)).as_deref(), Some("1m 1s"));
}

#[test]
fn 바뀐_줄의_앞에_표시를_붙인다() {
    let line = |kind: &str| diff_text(&read::<DiffLine>(json!({ "id": 0, "kind": kind, "text": "값" })));
    assert_eq!([line("added"), line("removed"), line("gap"), line("context")], ["+ 값", "− 값", "⋯ 값", "  값"]);
}

#[test]
fn 카드의_본문은_첫_줄을_뺀_나머지다() {
    let card: CommandCard =
        read(json!({ "command": "/usage", "title": "Usage", "sections": [{ "heading": "Week", "rows": [{ "label": "Used", "value": "10%" }] }] }));
    let body = card_body(&card);
    assert!(!body.contains("Usage"));
    assert!(body.starts_with("Week"));
    let empty: CommandCard = read(json!({ "command": "/usage", "title": "Usage", "sections": [] }));
    assert_eq!(card_body(&empty), "");
}

fn permission(extra: Value) -> PermissionRequest {
    let mut request = json!({ "toolUseID": "t", "toolName": "Bash", "input": {}, "options": [] });
    request.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    read(request)
}

fn asked(extra: Value) -> PendingInteraction {
    let request = serde_json::to_value(permission(extra)).unwrap();
    read(json!({ "kind": "permission", "requestID": "p", "request": request }))
}

#[test]
fn 카드의_제목은_무엇을_묻는지_말한다() {
    assert_eq!(card_title(&asked(json!({ "guardReason": "밖으로 나갑니다" }))), "Confirm before sending out");
    assert_eq!(card_title(&asked(json!({ "kind": "switch_mode" }))), "Approve plan");
    assert!(card_title(&asked(json!({ "kind": "execute", "guardReason": "" }))).starts_with("Permission request: "));
    let question = |mode: &str| {
        read::<PendingInteraction>(json!({ "kind": "elicitation", "requestID": "e", "elicitation": { "message": "?", "mode": mode }, "fields": [] }))
    };
    assert_eq!(card_title(&question("form")), "Question");
    assert_eq!(card_title(&question("url")), "Confirm in browser");
    assert_eq!(card_title(&read(json!({ "kind": "mcpApproval", "requestID": "m", "server": "figma" }))), "Project MCP server");
}

#[test]
fn 허락할_일의_내용을_보여준다() {
    let command = permission_detail(&permission(json!({ "input": { "command": "ls -la" }, "facts": { "command": "ls -la" } })));
    assert_eq!((command.summary.as_deref(), command.mono, command.raw), (Some("$ ls -la"), true, None));
    let edit = permission_detail(&permission(
        json!({ "toolName": "Edit", "kind": "edit", "input": { "file_path": "/w/a.txt" }, "diffs": [{ "path": "/w/a.txt", "oldText": "하나\n", "newText": "둘\n" }] }),
    ));
    assert_eq!((edit.mono, edit.raw.as_deref()), (false, Some("− 하나\n+ 둘")));
    let other = permission_detail(&permission(json!({ "toolName": "mcp__figma__open", "input": { "node": 1 } })));
    assert_eq!(other.raw.as_deref(), Some("{\n  \"node\": 1\n}"));
    assert_eq!(permission_detail(&permission(json!({ "toolName": "mcp__figma__open" }))).raw, None);
}

#[test]
fn 여러_개를_고르면_보기의_순서로_모은다() {
    let choices = json!([{ "value": "가", "label": "가" }, { "value": "나", "label": "나" }, { "value": "다", "label": "다" }]);
    let field = |multiple: bool| {
        read::<ElicitationField>(json!({ "name": "f", "title": "F", "type": "string", "required": true, "choices": choices, "multiple": multiple }))
    };
    let text = |value: &str| FieldValue::Text(value.to_owned());
    assert_eq!(toggled_value(&field(false), &text("가"), "나", true), text("나"));
    assert_eq!(toggled_value(&field(true), &text("다"), "가", true), text("가, 다"));
    assert_eq!(toggled_value(&field(true), &text("가, 다"), "가", false), text("다"));
    assert_eq!(toggled_value(&field(true), &text("가"), "가", false), text(""));
}

#[test]
fn 보안_주소만_연다() {
    assert!(is_https("https://example.com"));
    assert!(is_https("HTTPS://example.com"));
    assert!(!is_https("http://example.com"));
    assert!(!is_https("javascript:alert(1)"));
    assert!(!is_https("https:/"));
    assert!(!is_https("한글한글한글"));
}

#[test]
fn 명령을_앞글자로_찾는다() {
    let command = |name: &str, aliases: &[&str]| {
        read::<CommandEntry>(json!({ "name": name, "description": "", "argumentHint": "", "isBuiltIn": true, "aliases": aliases }))
    };
    let mut commands = vec![command("compact", &[]), command("Context", &[]), command("clear", &["reset", "new"]), command("model", &[])];
    let found = |draft: &str, commands: &[CommandEntry]| matching_commands(draft, commands).into_iter().map(|command| command.name).collect::<Vec<_>>();
    assert_eq!(found("/co", &commands), ["compact", "Context"]);
    assert_eq!(found("/RES", &commands), ["clear"]);
    assert_eq!(found("/", &commands).len(), 4);
    assert!(found("co", &commands).is_empty());
    assert!(found("/compact 지금", &commands).is_empty());
    commands.extend((0..10).map(|index| command(&format!("x{index}"), &[])));
    assert_eq!(found("/", &commands).len(), 8);
}

#[test]
fn 인용한_글은_한_줄로_보인다() {
    assert_eq!(quote_line("첫 줄\n\n  둘째\t줄"), "첫 줄 둘째 줄");
}

fn head(status: Value) -> SessionHead {
    let mut state = json!({ "modes": [], "configOptions": [], "commands": [], "isTurnActive": false });
    state.as_object_mut().unwrap().extend(status.as_object().unwrap().clone());
    read(json!({
        "pending": [], "tasks": [], "status": state, "revision": 0, "queued": [], "background": [], "id": "s1", "title": "제목", "phase": { "kind": "ready" },
        "itemsSeq": 0, "itemCount": 0, "commands": [], "agent": "claude", "capabilities": { "ultrathinkKeyword": false }, "models": { "groups": [] }, "extraOptions": [],
    }))
}

#[test]
fn 입력창_아래에_문맥과_값을_적는다() {
    assert_eq!(session_facts(&head(json!({}))), None);
    assert_eq!(session_facts(&head(json!({ "cost": { "amount": 1.239, "currency": "USD" } }))).as_deref(), Some("$1.24"));
}

#[test]
fn 폴더의_이름은_경로의_끝이다() {
    assert_eq!(folder_name(None), None);
    assert_eq!(folder_name(Some("")), None);
    assert_eq!(folder_name(Some("/Users/me/soguem//")).as_deref(), Some("soguem"));
    assert_eq!(folder_name(Some("/")).as_deref(), Some(""));
}

#[test]
fn 끝난_세션을_보관함과_목록에서_찾는다() {
    let hit = |id: &str, title: &str| json!({ "sessionID": id, "title": title, "directoryLabel": "soguem", "modifiedAt": 1 });
    let live: LiveSessionsState =
        read(json!({ "sessions": [], "launchTargets": [], "dormant": [hit("a", "쉬는 것"), hit("b", "쉬는 것")], "archived": [hit("a", "보관한 것")] }));
    let row = |id: &str, archived: bool| json!({ "key": id, "target": { "kind": "past", "hit": hit(id, "줄"), "archived": archived }, "title": id, "indicator": "none", "statusLabel": "", "badge": 0, "actions": [] });
    let list: SessionListState = read(json!({
        "view": { "groupBy": "date", "sortBy": "activity", "status": "all" }, "filtered": false, "pinned": [row("c", false)],
        "groups": [{ "key": "g", "title": "", "rows": [row("d", true), row("b", true)], "archivable": 0 }],
    }));
    let found = |id: &str| find_past(&live, Some(&list), id).map(|past| (past.hit.title, past.archived));
    assert_eq!(found("a"), Some(("보관한 것".into(), true)));
    assert_eq!(found("b"), Some(("쉬는 것".into(), false)));
    assert_eq!(found("c"), Some(("줄".into(), false)));
    assert_eq!(found("d"), Some(("줄".into(), true)));
    assert_eq!(found("e"), None);
    assert!(find_past(&live, None, "c").is_none());
}

#[test]
fn 닫힌_세션은_머리에서_지난_세션이_된다() {
    assert_eq!(closed_past(&head(json!({})), 5), None);
    let past = closed_past(&head(json!({ "sessionID": "x", "cwd": "/w/soguem/" })), 5).unwrap();
    assert_eq!((past.hit.session_id.as_str(), past.hit.title.as_str(), past.hit.directory_label.as_str(), past.archived), ("x", "제목", "soguem", false));
    assert_eq!(past.hit.cwd.as_deref(), Some("/w/soguem/"));
    assert_eq!(closed_past(&head(json!({ "sessionID": "x" })), 5).unwrap().hit.directory_label, "");
}

#[test]
fn 할_일_카드는_지금_하는_일을_보인다() {
    let task = |status: &str, active: Option<&str>| {
        let mut task = json!({ "id": status, "subject": format!("{status} 일"), "status": status });
        if let Some(active) = active {
            task["activeForm"] = json!(active);
        }
        read::<TaskEntry>(task)
    };
    assert_eq!(task_card_title(&[task("completed", None), task("in_progress", Some("고치는 중"))]), "고치는 중");
    assert_eq!(task_card_title(&[task("in_progress", None)]), "in_progress 일");
    assert_eq!(task_card_title(&[task("completed", None)]), "All tasks done");
    assert_eq!(task_card_title(&[task("completed", None), task("pending", None)]), "Tasks");
}

#[test]
fn 되돌릴_수_있는_것만_고르게_한다() {
    let options = |preview: Value| rewind_options(&read::<RewindPreview>(preview));
    let enabled = |preview: Value| options(preview).into_iter().filter(|option| option.enabled).map(|option| option.value).collect::<Vec<_>>();
    let change = json!({ "path": "a.txt", "status": "modified", "added": 3, "removed": 1, "isBinary": false });
    assert_eq!(enabled(json!({ "turns": 2, "native": true })), [RewindScope::Conversation]);
    assert_eq!(enabled(json!({ "turns": 2, "native": true, "changes": [] })), [RewindScope::Conversation, RewindScope::Both]);
    let full = options(json!({ "turns": 1, "native": true, "changes": [change], "stat": { "insertions": 3, "deletions": 1 } }));
    assert_eq!(full[2].detail, "Restores 1 file · +3 −1");
    assert_eq!(full[1].detail, "Removes 1 message from the conversation · Restores 1 file · +3 −1");
    assert!(options(json!({ "turns": 2, "native": false }))[0].detail.contains("new session"));
}
