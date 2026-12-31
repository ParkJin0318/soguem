mod workspace;

use std::collections::HashSet;
use std::rc::Rc;

use agent_drivers::{
    AgentDefinition, AgentRoots, AgyAgentOptions, ClaudeAgentOptions, HistoryLatest, HistorySearch, SubagentLaunch, ThinkingDisplay, agy_agent, claude_agent,
    live_agy_sessions, plan_reset_label, subscription_label,
};
use rusqlite::Connection;
use serde_json::{Value, json};
use server_session::{
    accepts_peer_messages, compact_language_context, detect_conversation_language, pending_project_mcp_servers, record_mcp_approval, thinking_display,
};
use shared_protocol::McpApprovalChoice;
use shared_session::{
    BackgroundTask, ConversationContent, ConversationEvent, ConversationItem, ConversationModel, ConversationReducer, ToolCall, ToolCallState,
    background_task_list, background_timeline, new_conversation_item, new_conversation_model, new_tool_call, running_background_count, subagent_view,
};
use workspace::{Folder, korean, run};

fn users(texts: &[&str]) -> Vec<ConversationItem> {
    let items = texts.iter().enumerate();
    items.map(|(at, text)| new_conversation_item(format!("u{}", at + 1), ConversationContent::User { text: (*text).into() })).collect()
}

#[test]
fn 최근_사람_턴_과반이_한국어면_한국어를_판정하고_코드와_url_은_빼고_센다() {
    korean();
    let items = users(&["이 함수 고쳐줘\n```ts\nconst longEnglishIdentifier = true;\n```", "https://example.com/some/very/long/path 도 확인해줘", "ok"]);
    let detected = detect_conversation_language(&items);
    assert_eq!(detected.as_deref(), Some("한국어 (Korean)"));
    assert!(compact_language_context(&detected.unwrap()).contains("한국어 (Korean)"));
}

#[test]
fn 영어_대화에서는_언어를_돌려주지_않는다() {
    let items = users(&["Please refactor the authentication middleware cleanly.", "Run all unit tests afterwards."]);
    assert_eq!(detect_conversation_language(&items), None);
}

#[test]
fn 가나가_섞이면_한자가_많아도_일본어로_판정한다() {
    assert_eq!(detect_conversation_language(&users(&["設定ファイルを確認してください"])).as_deref(), Some("日本語 (Japanese)"));
}

fn called(call: ToolCall, started_at: i64, assemble: impl FnOnce(&mut ConversationItem)) -> Rc<ConversationItem> {
    let mut item = new_conversation_item(call.tool_use_id.clone(), ConversationContent::Tool { call: Rc::new(call) });
    item.started_at = Some(started_at);
    assemble(&mut item);
    Rc::new(item)
}

fn launch(kind: &str, task: &str) -> Option<SubagentLaunch> {
    Some(SubagentLaunch { kind: Some(kind.into()), task: Some(task.into()), ..Default::default() })
}

#[test]
fn 하위_에이전트와_백그라운드_작업을_한_목록과_타임라인으로_모은다() {
    korean();
    let mut model = new_conversation_model();
    let explorer = ToolCall {
        input: json!({ "description": "코드베이스 탐색", "subagent_type": "Explore" }),
        subagent: launch("Explore", "코드베이스 탐색"),
        state: ToolCallState::Succeeded,
        result: Some("탐색 완료".into()),
        ..new_tool_call("sub-claude", "Agent")
    };
    let runner = ToolCall {
        input: json!({ "Role": "Test Runner", "TypeName": "research" }),
        subagent: launch("Test Runner", "Test Runner"),
        state: ToolCallState::Running,
        ..new_tool_call("sub-agy", "invoke_subagent")
    };
    let child = ToolCall { input: json!({ "command": "bun test" }), state: ToolCallState::Running, ..new_tool_call("child-1", "Bash") };
    model.items.push(called(explorer, 1_000, |item| item.finished_at = Some(4_000)));
    model.items.push(called(runner, 2_000, |_| {}));
    model.items.push(called(child, 2_500, |item| item.parent_tool_use_id = Some("sub-agy".into())));
    let server: BackgroundTask =
        serde_json::from_value(json!({ "id": "bg-1", "title": "dev server", "state": "running", "backgrounded": true, "startedAt": 1_500 })).unwrap();
    model.background = Rc::new(vec![server]);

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

fn happened(model: &mut ConversationModel, at: i64, created: bool, mut update: Value) {
    update["toolCallId"] = json!("bg-agent");
    let update = serde_json::from_value(json!({ "kind": "toolCall", "created": created, "update": update })).unwrap();
    ConversationReducer::apply(ConversationEvent::Update { update }, model, at);
}

#[test]
fn 턴이_끝난_뒤에도_도는_서브에이전트는_끝을_알릴_때까지_실행_중이다() {
    korean();
    let mut model = new_conversation_model();
    let begun = json!({
        "name": "Agent", "kind": "other", "status": "in_progress", "rawInput": { "description": "조사", "subagent_type": "Explore", "run_in_background": true },
        "subagent": { "type": "Explore", "task": "조사" }
    });
    happened(&mut model, 1_000, true, begun);
    ConversationReducer::apply(ConversationEvent::TurnEnded { stop_reason: "end_turn".into(), usage: None, duration_ms: None }, &mut model, 2_000);
    let running = background_task_list(&model).unwrap();
    let rows: Vec<Value> = running.running.iter().map(|row| json!([row.id, row.state])).collect();
    assert_eq!(rows, [json!(["agent:bg-agent", "running"])]);
    let timeline = serde_json::to_value(background_timeline(&running, 6_000, None).unwrap()).unwrap();
    assert_eq!((&timeline["bars"][0]["state"], &timeline["bars"][0]["duration"]), (&json!("running"), &json!("5.0초")));
    assert_eq!(timeline["now"].as_f64(), Some(1.0));

    happened(&mut model, 9_000, false, json!({ "status": "completed", "text": "찾았습니다" }));
    let finished = background_task_list(&model).unwrap();
    assert!(finished.running.is_empty());
    let row = serde_json::to_value(&finished.finished[0]).unwrap();
    assert_eq!([&row["id"], &row["state"], &row["span"]], [&json!("agent:bg-agent"), &json!("done"), &json!({ "start": 1_000, "end": 9_000 })]);
    let timeline = serde_json::to_value(background_timeline(&finished, 60_000, None).unwrap()).unwrap();
    assert_eq!((&timeline["bars"][0]["state"], &timeline["bars"][0]["duration"]), (&json!("done"), &json!("8.0초")));
    let view = subagent_view(&model.items, "bg-agent", false, Some(&[])).unwrap();
    assert_eq!(view.items.len(), 2);
    assert!(matches!(&view.items[0].content, ConversationContent::Assistant { text, .. } if text == "찾았습니다"));
    assert!(matches!(view.items[1].content, ConversationContent::Notice { .. }));
}

#[test]
fn 구독_이름표와_초기화_시각의_글() {
    korean();
    assert_eq!(subscription_label(Some("max")).as_deref(), Some("Claude Max"));
    let label = plan_reset_label("2026-12-01T22:59:59.910975+00:00");
    assert!(jskit::re!(r"12월 \d+일 \d{2}:\d{2}").is_match(&label).unwrap(), "{label}");
    assert_eq!(plan_reset_label("Nov 30, 9:00 AM KST"), "Nov 30, 9:00 AM KST");
}

fn agy(home: &Folder) -> Rc<dyn AgentDefinition> {
    agy_agent(AgyAgentOptions { workspace: home.at("agy-workspace"), ..Default::default() })
}

fn roots(home: &Folder) -> AgentRoots {
    AgentRoots { home: home.path().into(), cwd: home.at("repo") }
}

#[test]
fn 두_에이전트_모두_미승인_mcp_서버를_찾고_선택을_로컬_설정에_남긴다() {
    let home = Folder::new();
    home.write("repo/.mcp.json", &json!({ "mcpServers": { "alpha": {}, "beta": {} } }).to_string());
    let roots = roots(&home);
    let pending = |definition: &Rc<dyn AgentDefinition>| pending_project_mcp_servers(&**definition, &roots);
    let record = |definition: &Rc<dyn AgentDefinition>, server: &str, choice| record_mcp_approval(&**definition, &roots, server, choice).unwrap();

    let claude = claude_agent(ClaudeAgentOptions::default());
    assert_eq!(pending(&claude), ["alpha", "beta"]);
    record(&claude, "alpha", McpApprovalChoice::Use);
    assert_eq!(pending(&claude), ["beta"]);
    record(&claude, "beta", McpApprovalChoice::UseAll);
    assert!(pending(&claude).is_empty());

    let agy = agy(&home);
    assert_eq!(pending(&agy), ["alpha", "beta"]);
    record(&agy, "alpha", McpApprovalChoice::Reject);
    assert_eq!(pending(&agy), ["beta"]);
}

#[test]
fn 데스크톱의_세션_간_전달과_생각_요약_설정을_읽는다() {
    let home = Folder::new();
    let (claude, roots) = (claude_agent(ClaudeAgentOptions::default()), roots(&home));
    assert!(accepts_peer_messages(&*claude, &roots));
    assert_eq!(thinking_display(&*claude, &roots), ThinkingDisplay::Summarized);

    home.write("repo/.claude/settings.local.json", &json!({ "crossSessionInbound": "refuse", "showThinkingSummaries": false }).to_string());
    assert!(!accepts_peer_messages(&*claude, &roots));
    assert_eq!(thinking_display(&*claude, &roots), ThinkingDisplay::Omitted);
}

#[test]
fn agy_의_요약_기록에서_검색과_마지막_세션과_활성_세션을_읽는다() {
    run(async {
        let home = Folder::new();
        home.write(".gemini/antigravity-cli/settings.json", "{}");
        let db = Connection::open(home.at(".gemini/antigravity-cli/conversation_summaries.db")).unwrap();
        db.execute_batch(
            "CREATE TABLE conversation_summaries (
               conversation_id TEXT PRIMARY KEY, title TEXT DEFAULT '', preview TEXT DEFAULT '', workspace_uris TEXT DEFAULT '[]',
               last_modified_time TEXT DEFAULT '', parent_conversation_id TEXT DEFAULT '', status TEXT DEFAULT '', not_fully_idle INTEGER DEFAULT 0,
               killed INTEGER DEFAULT 0
             );
             CREATE VIRTUAL TABLE conversations_fts USING fts5(conversation_id UNINDEXED, title, workspace, project, user_body, agent_body);",
        )
        .unwrap();
        let repo = home.at("my-app");
        let uris = json!([format!("file://{repo}")]).to_string();
        let insert = |sql: &str, value: &str| db.execute(sql, [value]).unwrap();
        insert(
            "INSERT INTO conversation_summaries VALUES ('agy-1', '결제 리팩터', '결제 모듈 정리', ?, '2026-11-25T10:00:00Z', '', 'CASCADE_RUN_STATUS_RUNNING', 1, 0)",
            &uris,
        );
        insert("INSERT INTO conversations_fts VALUES ('agy-1', '결제 리팩터', ?, 'my-app', '결제 흐름을 고쳐줘', '결제 리팩터를 마쳤습니다')", &repo);
        insert(
            "INSERT INTO conversation_summaries VALUES ('agy-sub', '하위 작업', '', ?, '2026-11-25T10:01:00Z', 'agy-1', 'CASCADE_RUN_STATUS_RUNNING', 1, 0)",
            &uris,
        );
        db.close().unwrap();

        let agy = agy(&home);
        let history = agy.history().unwrap();
        let found = history.search("결제", HistorySearch { home: home.path().into(), limit: 10, projects_root: None }).await.unwrap();
        assert_eq!(found.hits.iter().map(|hit| hit.session_id.as_str()).collect::<Vec<_>>(), ["agy-1"]);
        assert_eq!(serde_json::to_value(&found.hits[0]).unwrap()["agent"], "agy");

        let latest = history.latest_in(&repo, &HistoryLatest { home: home.path().into(), ..Default::default() }).unwrap();
        assert_eq!(latest.unwrap().session_id, "agy-1");

        let live = live_agy_sessions(home.path(), &HashSet::new());
        assert_eq!(live.iter().map(|session| session.session_id.as_str()).collect::<Vec<_>>(), ["agy-1"]);
        assert!(live[0].busy);
        assert!(live_agy_sessions(home.path(), &HashSet::from(["agy-1".to_owned()])).is_empty());
    });
}
