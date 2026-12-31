mod support;

use serde_json::{Value, json};
use shared_session::*;
use support::*;

fn notices(severity: &str) -> Value {
    let mut model = new_conversation_model();
    let notice = json!({ "kind": "notice", "severity": severity, "title": "API 가 과부하로 다시 시도하는 중입니다", "description": "3번째" });
    update(&mut model, notice);
    let shown = model.items.iter().filter_map(|item| match &item.content {
        ConversationContent::Notice { notice } => Some(serde_json::to_value(notice).unwrap()),
        _ => None,
    });
    shown.collect()
}

#[test]
fn 경고는_명령_출력과_갈라_경고_줄로_선다() {
    korean();
    assert_eq!(notices("warning"), json!([{ "kind": "warning", "text": "API 가 과부하로 다시 시도하는 중입니다 · 3번째" }]));
    assert_eq!(notices("info")[0]["kind"], "info");
    assert_eq!(notices("error")[0]["kind"], "error");
}

#[test]
fn 입력과_캐시에서_읽은_토큰은_알릴_때만_출력_앞에_선다() {
    korean();
    let label = |stats| turn_stats_label(&stats);
    assert_eq!(label(TurnStats { duration_ms: Some(12_000), output_tokens: Some(1200), ..Default::default() }).as_deref(), Some("12초 · 출력 1.2k 토큰"));
    let full = TurnStats { duration_ms: Some(12_000), input_tokens: Some(2100), cached_read_tokens: Some(40_000), output_tokens: Some(1200) };
    assert_eq!(label(full).as_deref(), Some("12초 · 입력 2.1k · 캐시 40k · 출력 1.2k 토큰"));
    assert_eq!(label(TurnStats { input_tokens: Some(0), cached_read_tokens: Some(0), ..Default::default() }), None);
}

fn limited(rate_limit: Value) -> Option<StatusWarning> {
    let status = LiveSessionStatus { rate_limit: Some(read(&rate_limit)), ..new_live_session_status() };
    rate_limit_warning(&status, 1_000)
}

#[test]
fn 한도_안이어도_추가_사용량으로_넘어갔으면_알린다() {
    korean();
    assert_eq!(limited(json!({ "status": "allowed" })), None);
    assert_eq!(
        limited(json!({ "status": "allowed", "usingOverage": true })),
        Some(StatusWarning { text: "추가 사용량으로 쓰는 중입니다".to_owned(), urgent: false })
    );
}

#[test]
fn 한도_경고에_추가_사용량을_잇는다() {
    korean();
    let warning = limited(json!({ "status": "allowed_warning", "window": "five_hour", "utilization": 0.92, "usingOverage": true }));
    assert_eq!(warning.unwrap().text, "5시간 한도의 92%를 썼습니다 · 추가 사용량으로 쓰는 중");
}

#[test]
fn 붙지_못했거나_인증이_필요한_서버가_있을_때만_한_줄을_낸다() {
    korean();
    let warning = |servers: Value| mcp_warning(&read::<Vec<McpServerState>>(&servers));
    assert_eq!(warning(json!([])), None);
    assert_eq!(warning(json!([{ "name": "github", "status": "connected" }, { "name": "figma", "status": "disabled" }])), None);
    assert_eq!(warning(json!([{ "name": "github", "status": "failed" }])).as_deref(), Some("MCP 서버 github · 붙지 못했습니다 · /mcp"));
    assert_eq!(warning(json!([{ "name": "linear", "status": "needs-auth" }])).as_deref(), Some("MCP 서버 linear · 인증이 필요합니다 · /mcp"));
    assert_eq!(
        warning(json!([{ "name": "github", "status": "failed" }, { "name": "linear", "status": "needs-auth" }])).as_deref(),
        Some("MCP 서버 2개에 손이 필요합니다 · /mcp")
    );
}

fn tool(value: Value) -> ToolCall {
    let mut call = json!({ "toolUseID": "", "name": "", "input": {}, "partialInput": "", "state": "running" });
    call.as_object_mut().unwrap().extend(value.as_object().unwrap().clone());
    read(&call)
}

#[test]
fn 에이전트가_위치에_실은_줄에서_파일을_연다_첫_줄은_싣지_않는다() {
    korean();
    let line = |location: Value| {
        ToolCatalog::call_line(&tool(json!({ "toolUseID": "t1", "name": "Read", "input": { "file_path": "/repo/a.ts" }, "locations": [location] })))
    };
    assert_eq!(line(json!({ "path": "/repo/a.ts", "line": 120 })), Some(120));
    assert_eq!(line(json!({ "path": "/repo/a.ts", "line": 1 })), None);
    assert_eq!(line(json!({ "path": "/repo/a.ts" })), None);
}

#[test]
fn 입력의_칸_이름이_앱의_것과_다른_호출은_드라이버가_뽑아_실은_것으로_그린다_화면은_그_칸_이름을_모른다() {
    korean();
    let foreign = tool(json!({
        "toolUseID": "t1", "name": "shell", "kind": "execute", "input": { "Line": "npm test" },
        "facts": { "command": "npm test", "summary": "npm test" },
    }));
    contains(&ToolCatalog::display(&foreign), json!({ "verb": "실행", "target": "npm test", "body": "shell" }));
    let file = tool(json!({
        "toolUseID": "t2", "name": "view", "kind": "read", "input": { "Where": "/repo/a.ts" },
        "facts": { "path": "/repo/a.ts", "summary": "a.ts" },
    }));
    assert_eq!(ToolCatalog::call_path(&file).as_deref(), Some("/repo/a.ts"));
    contains(&ToolCatalog::display(&file), json!({ "verb": "읽기", "target": "a.ts" }));
    let fetch = tool(json!({
        "toolUseID": "t3", "name": "fetch", "kind": "fetch", "input": { "Address": "https://example.com/a" },
        "facts": { "url": "https://example.com/a" },
    }));
    contains(&ToolCatalog::display(&fetch), json!({ "verb": "가져오기", "target": "example.com" }));
    let bash = tool(json!({ "toolUseID": "t4", "name": "Bash", "kind": "execute", "input": { "command": "ls" } }));
    contains(&ToolCatalog::display(&bash), json!({ "target": "ls" }));
}

#[test]
fn 뽑은_것은_입력을_따라간다_입력이_갈렸는데_뽑은_것이_없으면_앞의_것을_지운다() {
    korean();
    let mut model = new_conversation_model();
    let mut facts_after = |raw_input: Value, facts: Option<Value>| {
        let mut call = json!({ "toolCallId": "t1", "name": "shell", "kind": "execute", "status": "in_progress", "rawInput": raw_input });
        if let Some(facts) = facts {
            call["facts"] = facts;
        }
        update(&mut model, json!({ "kind": "toolCall", "created": true, "update": call }));
        find(&model, "t1").facts.as_ref().map(|facts| serde_json::to_value(facts).unwrap())
    };
    assert_eq!(facts_after(json!({ "Line": "npm test" }), Some(json!({ "command": "npm test" }))), Some(json!({ "command": "npm test" })));
    assert_eq!(facts_after(json!({ "Line": "npm run build" }), Some(json!({ "command": "npm run build" }))), Some(json!({ "command": "npm run build" })));
    assert_eq!(facts_after(json!({}), None), None);
}

#[test]
fn 하위_에이전트를_띄운_호출의_줄은_맡긴_일의_한_줄이다_도구의_이름_종류_제목이_달라도_같다() {
    korean();
    let one = tool(json!({
        "toolUseID": "a1", "name": "Agent", "kind": "think", "title": "Run the tests",
        "subagent": { "type": "general-purpose", "task": "Run the tests" },
    }));
    let other = tool(json!({
        "toolUseID": "b1", "name": "invoke_subagent", "kind": "other", "title": "Run invoke_subagent",
        "subagent": { "type": "self", "task": "Run the tests\nand report" },
    }));
    contains(&ToolCatalog::display(&one), json!({ "verb": "Run the tests", "body": "generic", "isExploration": false }));
    assert_eq!(ToolCatalog::display(&other).verb, ToolCatalog::display(&one).verb);
    let titled = tool(json!({ "toolUseID": "c1", "name": "invoke_subagent", "title": "Run invoke_subagent", "subagent": {} }));
    assert_eq!(ToolCatalog::display(&titled).verb, "Run invoke_subagent");
    assert_eq!(ToolCatalog::display(&tool(json!({ "toolUseID": "c2", "name": "spawn", "subagent": {} }))).verb, "하위 에이전트");
}

#[test]
fn 권한_카드의_머리는_대화의_줄과_같은_말이다_도구의_이름이_다른_두_에이전트의_셸과_파일_쓰기가_같은_동사로_선다() {
    korean();
    let head = |mut request: Value| {
        request["options"] = json!([{ "optionId": "a", "name": "Allow", "kind": "allow_once" }]);
        serde_json::to_value(ToolCatalog::request_head(&read(&request))).unwrap()
    };
    assert_eq!(
        head(json!({ "toolUseID": "t1", "toolName": "Bash", "kind": "execute", "title": "npm test", "input": { "command": "npm test" } })),
        json!({ "verb": "실행", "target": "npm test" })
    );
    assert_eq!(
        head(json!({
            "toolUseID": "t2", "toolName": "run_command", "kind": "execute", "title": "npm test", "input": { "CommandLine": "npm test" },
            "facts": { "command": "npm test" },
        })),
        json!({ "verb": "실행", "target": "npm test" })
    );
    let written = json!([{ "path": "/repo/a.txt", "newText": "x" }]);
    assert_eq!(
        head(json!({
            "toolUseID": "t3", "toolName": "Write", "kind": "edit", "title": "Write a.txt", "input": { "file_path": "/repo/a.txt" },
            "diffs": written,
        })),
        json!({ "verb": "작성", "target": "a.txt" })
    );
    assert_eq!(
        head(json!({
            "toolUseID": "t4", "toolName": "write_file", "kind": "edit", "title": "File a.txt", "input": { "Path": "/repo/a.txt" },
            "facts": { "path": "/repo/a.txt" }, "diffs": written,
        })),
        json!({ "verb": "작성", "target": "a.txt" })
    );
    assert_eq!(
        head(json!({ "toolUseID": "t5", "toolName": "mcp__linear__create_issue", "input": { "title": "버그" } })),
        json!({ "verb": "linear · create_issue", "target": "버그" })
    );
}

#[test]
fn 바뀔_글을_권한_요청에만_싣는_에이전트_기다리는_호출의_줄에도_같은_diff_가_선다() {
    korean();
    let mut model = new_conversation_model();
    update(
        &mut model,
        json!({ "kind": "toolCall", "created": true, "update": {
            "toolCallId": "t1", "name": "write_file", "kind": "edit", "status": "pending", "rawInput": { "Path": "/repo/a.txt" },
            "facts": { "path": "/repo/a.txt" },
        } }),
    );
    contains(&ToolCatalog::display(find(&model, "t1")), json!({ "verb": "편집", "body": "generic" }));
    apply(
        &mut model,
        json!({ "kind": "permission", "requestID": "p1", "request": {
            "toolUseID": "t1", "toolName": "write_file", "kind": "edit", "input": { "Path": "/repo/a.txt" },
            "diffs": [{ "path": "/repo/a.txt", "newText": "x" }], "options": [],
        } }),
    );
    contains(find(&model, "t1"), json!({ "state": "awaitingDecision", "diffs": [{ "path": "/repo/a.txt", "newText": "x" }] }));
    contains(&ToolCatalog::display(find(&model, "t1")), json!({ "verb": "작성", "body": "diff", "badge": "+1 −0" }));
    update(
        &mut model,
        json!({ "kind": "toolCall", "created": true, "update": {
            "toolCallId": "t2", "name": "Edit", "kind": "edit", "status": "pending",
            "diffs": [{ "path": "/repo/b.txt", "oldText": "a", "newText": "b" }],
        } }),
    );
    apply(
        &mut model,
        json!({ "kind": "permission", "requestID": "p2", "request": {
            "toolUseID": "t2", "toolName": "Edit", "kind": "edit", "input": {},
            "diffs": [{ "path": "/repo/b.txt", "newText": "다른 글" }], "options": [],
        } }),
    );
    assert_eq!(serde_json::to_value(&find(&model, "t2").diffs).unwrap(), json!([{ "path": "/repo/b.txt", "oldText": "a", "newText": "b" }]));
}

#[test]
fn 맡긴_호출은_칩으로_서고_묻기는_누구에게_물었는지를_줄에_적는다() {
    korean();
    let delegate = tool(json!({
        "toolUseID": "d1", "name": DELEGATE_FULL_NAME,
        "input": { "title": "검토", "prompt": "src/a.ts 를 봐 주십시오.", "agent": "agy", "isolation": "worktree" },
    }));
    contains(&ToolCatalog::display(&delegate), json!({ "verb": "일 맡기기", "target": "검토", "body": "workerChip", "expandsByDefault": true }));
    assert!(ToolCatalog::is_answer_body(&delegate));
    let task = |input: &Value| delegated_task(input).map(|task| serde_json::to_value(task).unwrap());
    assert_eq!(task(&delegate.input), Some(json!({ "title": "검토", "prompt": "src/a.ts 를 봐 주십시오.", "agent": "agy", "isolation": "worktree" })));
    assert_eq!(task(&json!({ "title": "검토", "prompt": "일", "agent": "codex", "isolation": "vm" })), Some(json!({ "title": "검토", "prompt": "일" })));
    assert_eq!(task(&json!({ "title": " ", "prompt": "일" })), None);
    let worker = StartedWorker { id: "54B046C9-C0B9-4001-889F-AD8B1520212C".to_owned(), agent: AgentKind::Agy, directory: "/repo".to_owned() };
    assert_eq!(delegated_worker_id(Some(&delegate_started_text(&worker))).as_deref(), Some("54B046C9-C0B9-4001-889F-AD8B1520212C"));
    assert_eq!(delegated_worker_id(Some("No worker of yours with id session_id: 54B046C9-C0B9-4001-889F-AD8B1520212C")), None);
    let consult = tool(json!({
        "toolUseID": "c1", "name": CONSULT_FULL_NAME, "input": { "prompt": "이 설계가 맞습니까?\n자세히", "agent": "agy" },
    }));
    contains(&ToolCatalog::display(&consult), json!({ "verb": "Antigravity에게 묻기", "target": "이 설계가 맞습니까?", "body": "generic" }));
    let other = tool(json!({ "toolUseID": "c2", "name": CONSULT_FULL_NAME, "input": { "prompt": "질문" } }));
    assert_eq!(ToolCatalog::display(&other).verb, "다른 에이전트에게 묻기");
}

#[test]
fn 돌려주는_결과는_상한에서_자르고_더_읽을_길을_적는다_기록에서_다시_읽은_줄은_보낼_때와_같은_말로_선다() {
    korean();
    assert_eq!(worker_result_body("  답  ", "w1", None), "답");
    assert!(worker_result_body("", "w1", None).contains("without a text answer"));
    assert!(worker_result_body(" ", "w1", WorkerOutcome::Stopped).contains("was stopped before it gave an answer"));
    assert_eq!(worker_result_body("하다 만 답", "w1", WorkerOutcome::Stopped), "하다 만 답");
    let long = worker_result_body(&"가".repeat(WORKER_RESULT_LIMIT + 10), "w1", None);
    assert_eq!(long.split("\n\n").next().unwrap().chars().count(), WORKER_RESULT_LIMIT);
    assert!(long.contains("read_session (session_id w1)"));
    let worker = FinishedWorker { id: "w1".to_owned(), title: "검토".to_owned(), agent: AgentKind::Claude };
    assert_eq!(
        worker_prompt_display(&worker_result_prompt(&worker, WorkerOutcome::Failed, "[Error] 한도 초과")).as_deref(),
        Some("↩ 검토 실패: [Error] 한도 초과")
    );
    let sender = SessionSender { id: "p1".to_owned(), title: "조율".to_owned() };
    assert_eq!(worker_prompt_display(&worker_task_prompt(&sender, "여러 줄\n\n짜리 일")).as_deref(), Some("↪ 조율 에서 맡긴 일: 여러 줄\n\n짜리 일"));
    assert_eq!(worker_prompt_display("Result from worker session 이라고 사람이 친 글"), None);
}
