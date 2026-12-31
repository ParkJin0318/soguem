mod support;

use serde_json::{Value, json};
use shared_session::*;
use support::*;

const REMINDER: &str = "<system-reminder>\nContinue responding in 한국어 (Korean) after compaction.\n</system-reminder>";

fn users(model: &ConversationModel) -> Vec<&str> {
    let texts = model.items.iter().filter_map(|item| match &item.content {
        ConversationContent::User { text } => Some(text.as_str()),
        _ => None,
    });
    texts.collect()
}

fn shape(item: &ConversationItem) -> String {
    match &item.content {
        ConversationContent::User { text } => format!("user:{text}"),
        ConversationContent::Assistant { text, .. } => format!("assistant:{text}"),
        ConversationContent::Thinking { text, .. } => format!("thinking:{text}"),
        ConversationContent::Tool { call } => format!("tool:{}:{}", call.name, call.state),
        ConversationContent::Notice { notice } => format!("notice:{}", notice.kind),
        ConversationContent::Card { card } => format!("card:{}", card.command),
    }
}

fn shapes(model: &ConversationModel) -> Vec<String> {
    model.items.iter().map(|item| shape(item)).collect()
}

fn said(text: impl AsRef<str>) -> Value {
    json!({ "kind": "userText", "text": text.as_ref() })
}

fn said_as(text: impl AsRef<str>, message_id: &str) -> Value {
    json!({ "kind": "userText", "text": text.as_ref(), "messageID": message_id })
}

fn answered(text: &str) -> Value {
    json!({ "kind": "agentText", "text": text })
}

fn shell(command: &str, stdout: &str, stderr: &str) -> ShellRecord {
    ShellRecord { command: command.to_owned(), stdout: stdout.to_owned(), stderr: stderr.to_owned() }
}

fn sender(id: &str, title: &str) -> SessionSender {
    SessionSender { id: id.to_owned(), title: title.to_owned() }
}

#[test]
fn 글머리에_붙은_안내_셸_기록_넘겨받은_앞_대화만_떼고_사람이_친_글을_남긴다() {
    korean();
    let record = shell("git status", "On branch <main> & clean\n", "");
    let context = shell_record_context(&record);
    let before = new_conversation_item("u", ConversationContent::User { text: "앞 대화".to_owned() });
    let handoff = conversation_handoff(&[before], None).unwrap().prompt;
    let split = split_turn_context(&format!("{REMINDER}\n{context}\n{handoff}\n\n남은 작업 알려줘"));
    assert_eq!(split.text, "남은 작업 알려줘");
    assert_eq!(split.shells, [record]);
}

#[test]
fn 붙은_것이_없으면_받은_글_그대로다_본문_가운데의_꼬리표는_사람이_친_글이다() {
    korean();
    for text in ["  이 태그가 뭐야?\n<system-reminder>x</system-reminder>", "<system-reminder>닫히지 않았다"] {
        assert_eq!(split_turn_context(text), TurnContext { text: text.to_owned(), shells: Vec::new() });
    }
}

#[test]
fn 앱이_사람_턴_앞에_붙인_기록_줄은_사람_말에_보이지_않는다() {
    korean();
    let model = replay(json!([said_as(format!("{REMINDER}\n\n남은 작업 알려줘"), "u1"), answered("둘 남았습니다")]));
    assert_eq!(shapes(&model), ["user:남은 작업 알려줘", "assistant:둘 남았습니다"]);
    assert_eq!(model.items[0].message_id.as_deref(), Some("u1"));
}

#[test]
fn 느낌표로_돌린_셸은_돌릴_때처럼_그_사람_줄_앞의_카드로_선다() {
    korean();
    let first = shell_record_context(&shell("echo hi", "hi\n", ""));
    let second = shell_record_context(&shell("ls nope", "", "ls: nope: No such file\n"));
    let model = replay(json!([answered("앞 답"), said_as(format!("{first}\n{second}\n\n결과를 봐 줘"), "u2"), answered("봤습니다")]));
    let card = format!("tool:{USER_SHELL_TOOL}:succeeded");
    assert_eq!(shapes(&model), ["assistant:앞 답", &card, &card, "user:결과를 봐 줘", "assistant:봤습니다"]);
    let cards: Vec<Value> = model.items.iter().filter_map(|item| item.call()).map(|call| json!([call.input, call.result])).collect();
    assert_eq!(Value::from(cards), json!([[{ "command": "echo hi" }, "hi\n"], [{ "command": "ls nope" }, "ls: nope: No such file\n"]]));
    for (index, item) in model.items.iter().enumerate() {
        assert_eq!(model.index_by_id.get(&item.id), Some(&index));
    }
}

#[test]
fn 기록_줄을_뗀_뒤_남은_것이_없는_사람_줄은_세우지_않는다() {
    korean();
    let model = replay(json!([said_as(REMINDER, "u1"), answered("답")]));
    assert_eq!(shapes(&model), ["assistant:답"]);
}

#[test]
fn 앱이_사람_대신_보낸_턴은_보낼_때의_화면_문장으로_선다_다른_세션의_메시지_작업_멈추기() {
    korean();
    let model = replay(json!([
        said(peer_message_prompt(&sender("s2", "로그인 구현"), "PR-1 머지됐어요.\n이어 가세요")),
        answered("확인했습니다"),
        said(stop_background_prompt("bg1", "npm run dev")),
        answered("멈췄습니다"),
        said(stop_background_prompt("tool:t1", "sleep 100")),
    ]));
    assert_eq!(
        users(&model),
        ["↪ 로그인 구현: PR-1 머지됐어요.\n이어 가세요", "백그라운드 작업을 멈춰 주십시오 · npm run dev", "백그라운드 작업을 멈춰 주십시오 · sleep 100",]
    );
}

#[test]
fn 다른_세션이_맡긴_일과_돌아온_결과도_보낼_때의_화면_문장으로_선다() {
    korean();
    let worker = FinishedWorker { id: "w1".to_owned(), title: "검토".to_owned(), agent: AgentKind::Agy };
    let model = replay(json!([
        said(worker_task_prompt(&sender("p1", "조율"), "src/a.ts 를 검토해 주십시오.")),
        answered("문제 없습니다."),
        said(worker_result_prompt(&worker, WorkerOutcome::Finished, "문제 없습니다.")),
        answered("확인했습니다"),
    ]));
    assert_eq!(users(&model), ["↪ 조율 에서 맡긴 일: src/a.ts 를 검토해 주십시오.", "↩ 검토 결과: 문제 없습니다."]);
}

#[test]
fn 결과_없이_끝난_호출은_재생이_끝날_때_닫는다_기록_속_호출은_더_돌지_않는다() {
    korean();
    let model = replay(json!([
        said("읽어 줘"),
        { "kind": "toolCall", "created": true, "update": {
            "toolCallId": "t1", "name": "Read", "kind": "read", "status": "in_progress", "rawInput": { "file_path": "/a" },
        } },
        { "kind": "toolCall", "created": false, "update": { "toolCallId": "t1", "status": "completed", "text": "본문" } },
        { "kind": "toolCall", "created": true, "update": {
            "toolCallId": "t2", "name": "Agent", "kind": "other", "status": "in_progress", "rawInput": { "description": "조사" },
        } },
    ]));
    assert_eq!(shapes(&model), ["user:읽어 줘", "tool:Read:succeeded", "tool:Agent:failed"]);
    assert!(!model.status.is_turn_active);
}

#[test]
fn 멈춘_턴의_기록은_살아_있는_턴과_같은_줄을_남긴다_살아_있는_흐름에서는_턴의_끝이_남긴다() {
    korean();
    let model = replay(json!([said("길게"), answered("하는 중"), { "kind": "interrupted" }, { "kind": "interrupted" }, said("다시")]));
    assert_eq!(shapes(&model), ["user:길게", "assistant:하는 중", "notice:interrupted", "user:다시"]);
    let mut live = new_conversation_model();
    update(&mut live, json!({ "kind": "interrupted" }));
    assert!(live.items.is_empty());
}

#[test]
fn 사람_줄_없이_턴이_열리고_끝나면_흘리던_답과_생각을_닫는다() {
    korean();
    let mut model = new_conversation_model();
    model.status.prompt_suggestion = Some("다음은 이것".to_owned());
    apply_at(&mut model, json!({ "kind": "turnStarted" }), 1_000);
    contains(&model.status, json!({ "isTurnActive": true, "turnStartedAt": 1_000 }));
    assert_eq!(model.status.prompt_suggestion, None);
    apply_at(&mut model, json!({ "kind": "update", "update": { "kind": "thought", "text": "생각" } }), 1_100);
    apply_at(&mut model, json!({ "kind": "update", "update": answered("빌드가 끝났습니다") }), 1_200);
    assert_eq!(model.items.last().unwrap().content, ConversationContent::Assistant { text: "빌드가 끝났습니다".to_owned(), is_streaming: true });
    apply_at(&mut model, json!({ "kind": "turnEnded", "stopReason": "end_turn", "durationMS": 3_000 }), 4_000);
    assert_eq!(shapes(&model), ["thinking:생각", "assistant:빌드가 끝났습니다", "notice:turnStats"]);
    assert!(model.items.iter().all(|item| !matches!(
        item.content,
        ConversationContent::Assistant { is_streaming: true, .. } | ConversationContent::Thinking { is_streaming: true, .. }
    )));
    assert!(!model.status.is_turn_active);
}
