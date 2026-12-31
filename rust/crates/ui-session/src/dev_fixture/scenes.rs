use indexmap::IndexMap;
use jskit::json::to_value;
use serde_json::{Value, json};
use shared_base::to_iso;
use shared_protocol::{SESSIONS_ATTENTION_TOPIC, SESSIONS_LIST_TOPIC, SESSIONS_LIVE_TOPIC, SESSIONS_MOOD_TOPIC, session_changes_topic, session_topic};
use shared_session::{
    AgentKind, CONSULT_FULL_NAME, CommandCatalog, DEFAULT_SESSION_LIST_VIEW, DELEGATE_FULL_NAME, ElicitationRequest, ModelRef, SPAWN_TASK_FULL_NAME,
    StartedWorker, USER_SHELL_TOOL, WRAP_UP_FULL_NAME, WorkerOutcome, agent_label, delegate_started_text, file_tree, is_default_session_list_view, model_key,
    new_elicitation_pending, worker_result_display,
};

use crate::generated_ui::dev_sample::{sample_generated_ui, sample_table};

const DATA: &str = include_str!("data.json");
const LONG_OTHER_ID: &str = "fixture-long-other";
const WORKER_ID: &str = "54B046C9-C0B9-4001-889F-AD8B1520212C";
const TAB_WORKTREE: &str = "/Users/dev/Library/Application Support/soguem/worktrees/_sessions/soguem-3f9c21ab";
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

pub(super) struct Shot {
    pub id: &'static str,
    pub width: u32,
    pub height: u32,
    file: Option<&'static str>,
}

pub(super) const SHOTS: [Shot; 5] = [
    Shot { id: "fixture-shot-attached", width: 1500, height: 937, file: None },
    Shot { id: "fixture-shot-phone", width: 923, height: 2000, file: Some("phone.png") },
    Shot { id: "fixture-shot-window", width: 2000, height: 1250, file: Some("window.png") },
    Shot { id: "fixture-shot-page", width: 882, height: 1999, file: Some("page.png") },
    Shot { id: "fixture-shot-small", width: 420, height: 280, file: Some("small.png") },
];

pub(super) fn merged(base: &Value, patch: Value) -> Value {
    let mut out = base.clone();
    if let (Some(out), Value::Object(patch)) = (out.as_object_mut(), patch) {
        out.extend(patch);
    }
    out
}

fn without(base: &Value, key: &str) -> Value {
    let mut out = base.clone();
    if let Some(out) = out.as_object_mut() {
        out.shift_remove(key);
    }
    out
}

fn text_of<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

fn asked(id: &str, at: i64, text: &str) -> Value {
    json!({ "id": id, "imageCount": 0, "startedAt": at, "content": { "kind": "user", "text": text } })
}

fn answered(id: &str, at: i64, text: &str) -> Value {
    json!({ "id": id, "imageCount": 0, "startedAt": at, "content": { "kind": "assistant", "text": text, "isStreaming": false } })
}

fn noticed(id: &str, at: i64, kind: &str, text: &str) -> Value {
    json!({ "id": id, "imageCount": 0, "startedAt": at, "content": { "kind": "notice", "notice": { "kind": kind, "text": text } } })
}

fn carded(key: &str, at: i64, card: Value) -> Value {
    json!({ "id": format!("fixture-card-{key}"), "imageCount": 0, "startedAt": at, "content": { "kind": "card", "card": card } })
}

fn called(id: &str, started_at: i64, finished_at: Option<i64>, call: Value) -> Value {
    let call = merged(&json!({ "toolUseID": id, "partialInput": "" }), call);
    let item = json!({ "id": id, "imageCount": 0, "startedAt": started_at, "content": { "kind": "tool", "call": call } });
    match finished_at {
        Some(at) => merged(&item, json!({ "finishedAt": at })),
        None => item,
    }
}

fn long_conversation(base: &[Value], tag: &str, rounds: i64, now: i64) -> Vec<Value> {
    let mut out = Vec::new();
    let start = now - rounds * 600_000;
    for round in 0..rounds {
        let suffix = format!("~{tag}{round}");
        for item in base {
            let mut item = item.clone();
            item["id"] = format!("{}{suffix}", text_of(&item, "id")).into();
            if item["content"]["kind"] == "tool" {
                let call = &mut item["content"]["call"];
                call["toolUseID"] = format!("{}{suffix}", text_of(call, "toolUseID")).into();
            }
            out.push(item);
        }
        let steps: Vec<String> =
            (1..=4 + (round * 3) % 7).map(|step| format!("{step}. {tag}-{round} 단계 {step} — 레지스트리 행을 읽어 시작 시각으로 정렬합니다.")).collect();
        let code: Vec<String> =
            (0..6 + (round * 5) % 23).map(|line| format!("    rows[{line}] = classify(&records[{line}], origin); // {tag}{round}")).collect();
        let (steps, code, number, at) = (steps.join("\n"), code.join("\n"), round + 1, start + round * 600_000);
        out.push(asked(&format!("fixture-long-ask{suffix}"), at, &format!("{number}번째 묶음({tag})을 정리해 줘")));
        out.push(answered(
            &format!("fixture-long-answer{suffix}"),
            at + 4000,
            &format!(
                "## {number}번째 묶음 ({tag})\n\n정렬 기준을 한 곳으로 모았습니다.\n\n{steps}\n\n```rust\nfn sort_rows(records: &[Row]) -> Vec<Row> {{\n    let mut rows = records.to_vec();\n{code}\n    rows\n}}\n```\n\n| 자리 | 전 | 후 |\n|---|---|---|\n| 목록 | 등록 순 | 시작 시각 순 |\n| 대시보드 | 등록 순 | 시작 시각 순 |\n\n다음 묶음으로 넘어가겠습니다."
            ),
        ));
    }
    out
}

fn agy_models() -> Value {
    json!([{ "value": "gemini-4-neon", "name": "Gemini 4 Neon" }, { "value": "gemini-3.8-flash", "name": "Gemini 3.8 Flash" }])
}

fn catalog(agent: AgentKind) -> Value {
    match agent {
        AgentKind::Claude => json!([
            { "value": "opus", "name": "Opus 5.5", "description": "For complex work and everyday tasks" },
            { "value": "sonnet", "name": "Sonnet 5.5", "description": "Most efficient for simpler tasks" },
        ]),
        AgentKind::Agy => agy_models(),
        AgentKind::Local => json!([{ "value": "Qwen4-35B-A3B-UD-IQ4_XS.gguf", "name": "Qwen4-35B-A3B-UD-IQ4_XS" }]),
    }
}

fn model_fields(agent: AgentKind, current: Option<&str>, own: Option<&Value>) -> Value {
    let own = own.filter(|own| own.as_array().is_some_and(|own| !own.is_empty()));
    let group = |kind: AgentKind| {
        let choices = own.filter(|_| kind == agent).cloned().unwrap_or_else(|| catalog(kind));
        let items: Vec<Value> = choices
            .as_array()
            .into_iter()
            .flatten()
            .map(|choice| {
                let model = text_of(choice, "value").to_owned();
                let is_current = kind == agent && current == Some(model.as_str());
                let item = json!({ "key": model_key(&ModelRef { agent: kind, model }), "label": choice["name"], "current": is_current });
                match choice.get("description") {
                    Some(detail) => merged(&item, json!({ "detail": detail })),
                    None => item,
                }
            })
            .collect();
        json!({ "agent": kind, "label": agent_label(kind), "items": items })
    };
    let groups: Vec<Value> = std::iter::once(agent).chain(AgentKind::ALL.iter().copied().filter(|kind| *kind != agent)).map(group).collect();
    let (has_ultrathink, extra_options) = match agent {
        AgentKind::Claude => (
            true,
            json!([
                { "id": "fast", "label": "Fast mode", "current": "off", "choices": [{ "value": "off", "label": "Off" }, { "value": "on", "label": "On" }] },
            ]),
        ),
        AgentKind::Agy | AgentKind::Local => (false, json!([])),
    };
    json!({
        "capabilities": { "ultrathinkKeyword": has_ultrathink },
        "models": { "groups": groups },
        "extraOptions": extra_options,
    })
}

fn with_models(head: &Value) -> Value {
    let agent = AgentKind::parse(text_of(head, "agent")).unwrap_or(AgentKind::Claude);
    let options = head["status"]["configOptions"].as_array();
    let own = options.and_then(|options| options.iter().find(|option| option["category"] == "model")).and_then(|option| option.get("options"));
    merged(head, model_fields(agent, head["status"]["model"].as_str(), own))
}

fn mood(scene: &str) -> Value {
    match scene.strip_prefix("mood-").unwrap_or(scene) {
        "working" => json!({ "kind": "working", "label": "작업 2건 진행 중" }),
        "needs" => json!({ "kind": "needs", "label": "판단 대기 1건" }),
        "failed" => json!({ "kind": "failed", "label": "기동하지 못한 세션 있음" }),
        "done" => json!({ "kind": "done", "label": "방금 끝냄" }),
        _ => json!({ "kind": "resting", "label": "쉬는 중" }),
    }
}

fn fixture_plan() -> Value {
    json!({
        "heading": "요금제 한도 · Claude Max",
        "meters": [
            { "label": "5시간 한도", "fraction": 0.23, "value": "23% 사용", "detail": "오후 3:00 초기화" },
            { "label": "주간 · 전체 모델", "fraction": 0.78, "value": "78% 사용", "detail": "12월 3일 00:00 초기화" },
            { "label": "주간 · Fable", "fraction": 0.93, "value": "93% 사용", "detail": "12월 3일 00:00 초기화" },
        ],
    })
}

fn signals(now: i64) -> Vec<Value> {
    let result = "test registry::시각_없는_행은_맨_뒤 ... \u{1b}[32mok\u{1b}[0m \u{1b}[2m<0.001s>\u{1b}[0m\ntest registry::분류_결과도_같은_순서 ... \u{1b}[31mFAILED\u{1b}[0m \u{1b}[2m<0.002s>\u{1b}[0m\n\u{1b}[1;31merror\u{1b}[0m: assertion `left == right` failed\n\n \u{1b}[32m1 passed\u{1b}[0m\n \u{1b}[31m1 failed\u{1b}[0m\n\u{1b}[33m경고\u{1b}[0m: 스냅샷 1건이 낡았습니다";
    let input = json!({ "command": "cargo test -p server-engine", "description": "테스트 실행" });
    let call = json!({ "name": "Bash", "kind": "execute", "title": "테스트 실행", "input": input, "state": "failed", "result": result });
    vec![
        called("fixture-ansi", now - 4200, Some(now), call),
        noticed("fixture-denied", now, "denied", "gh · pr comment 호출이 자동으로 거부되었습니다 · deny 규칙에 걸렸습니다"),
        noticed("fixture-retry", now, "warning", "API 가 과부하로 다시 시도하는 중입니다 · 3번째 · 8초 뒤"),
        noticed("fixture-failure", now, "error", "에이전트가 요청을 끝내지 못했습니다 · 529 Overloaded"),
        noticed("fixture-turn", now, "turnStats", "1분 12초 · 입력 2.1k · 캐시 48k · 출력 3.4k 토큰"),
    ]
}

fn cards(now: i64, context_usage: Option<&Value>) -> Vec<Value> {
    let days: Vec<Value> = (0..25 * 7 + 5)
        .map(|index: i64| {
            let level = if (index * 7 + (index % 5) * 3) % 11 < 5 { 0 } else { (index * 13) % 4 + 1 };
            let label = if level == 0 { "활동 없음".to_owned() } else { format!("보낸 글 {}개", level * 6) };
            json!({ "date": format!("day-{index}"), "level": level, "label": label })
        })
        .collect();
    let usage = json!({
        "command": "/usage", "title": "사용량",
        "sections": [
            merged(&fixture_plan(), json!({ "note": "이 속도라면 초기화 전에 한도를 다 씁니다." })),
            { "heading": "이 세션", "rows": [{ "label": "비용", "value": "$2.41" }, { "label": "컨텍스트", "value": "14.3만 / 100만 · 14%" }] },
        ],
        "actions": [
            { "kind": "copy", "label": "보고서 복사", "text": "사용량" },
            { "kind": "command", "label": "이 세션 압축하기", "command": "/compact" },
            { "kind": "command", "label": "새 세션", "command": "/clear" },
        ],
    });
    let session = json!([
        { "label": "에이전트", "value": "Claude Code" }, { "label": "모델", "value": "Fable 5.2" }, { "label": "노력도", "value": "high" },
        { "label": "권한 모드", "value": "자동" }, { "label": "세션 ID", "value": "7b0d2c1e-4f6a-4c55-9a51-0d6f0c1e2a33", "copy": true },
    ]);
    let environment = json!([
        { "label": "폴더", "value": "~/Documents/GitHub/soguem/.claude/worktrees/soguem-5ed543", "copy": true },
        { "label": "MCP 서버", "value": "github(연결됨), linear(인증 필요)" },
    ]);
    let account =
        json!([{ "label": "로그인", "value": "dev@example.com" }, { "label": "도는 판", "value": "2.1.332" }, { "label": "검증한 판", "value": "2.1.332" }]);
    let status = json!({
        "command": "/status", "title": "세션 정보",
        "sections": [{ "heading": "세션", "rows": session }, { "heading": "환경", "rows": environment }, { "heading": "계정", "rows": account }],
        "actions": [{ "kind": "copy", "label": "세션 정보 복사", "text": "세션 정보" }],
    });
    let activity =
        json!([{ "label": "보낸 글", "value": "4,812개" }, { "label": "활동한 날", "value": "96일 / 180일" }, { "label": "세션", "value": "668개" }]);
    let stats = json!({
        "command": "/stats", "title": "통계",
        "heatmap": { "summary": "지난 26주 · 활동한 날 96일 · 가장 활발했던 날 11월 25일", "days": days, "firstWeekday": 0 },
        "sections": [{ "heading": "활동", "rows": activity, "note": "이 맥의 입력 이력에서 센 값입니다." }],
        "actions": [{ "kind": "copy", "label": "보고서 복사", "text": "통계" }],
    });
    let long = "/code-review high --fix 세션 목록의 정렬과 묶기를 고친 변경만 보고, 시각이 없는 행을 맨 뒤로 보내는 규칙이 분류 결과에도 같은지 확인해 줘";
    let mut out = vec![
        asked("fixture-sent-bare", now, "/compact"),
        asked("fixture-sent-args", now, "/compact 정렬 기준에 관한 결정만 남겨 줘"),
        asked("fixture-sent-long", now, long),
        carded("usage", now, usage),
        carded("status", now, status),
    ];
    out.extend(context_usage.map(|usage| {
        let card = json!({
            "command": "/context", "title": "컨텍스트 창", "summary": "14.3만 / 100만 · 14%", "sections": [], "context": usage,
            "actions": [{ "kind": "command", "label": "이 세션 압축하기", "command": "/compact" }],
        });
        carded("context", now, card)
    }));
    let empty = "아직 컨텍스트 사용량을 받지 못했습니다. 첫 응답 뒤에 다시 여십시오.";
    out.extend([
        carded("stats", now, stats),
        carded("loading", now, json!({ "command": "/usage", "title": "사용량", "loading": true, "sections": [] })),
        carded("empty", now, json!({ "command": "/context", "title": "컨텍스트 창", "sections": [], "empty": empty })),
    ]);
    out
}

fn asides(now: i64) -> Value {
    let stored = "`sessionListView` 행 하나에 저장됩니다.\n\n- 묶기·정렬·상태 세 값\n- 사람마다 하나이고 다음 실행에도 남습니다";
    json!([
        { "id": "aside-1", "question": "정렬 기준이 어디에 저장되지?", "answer": stored, "askedAt": now - 180_000 },
        { "id": "aside-2", "question": "기본값은?", "failed": "답이 오지 않았습니다.", "askedAt": now - 90_000 },
        { "id": "aside-3", "question": "그럼 보관된 세션은 어디서 보지?", "askedAt": now - 4_000 },
    ])
}

fn shell(now: i64) -> Value {
    let result = " M rust/crates/ui-session/src/composer.rs\n?? rust/crates/server-session/src/prompt_history.rs";
    let call = json!({ "name": USER_SHELL_TOOL, "input": { "command": "git status --short" }, "state": "succeeded", "result": result });
    called("fixture-shell", now - 5000, Some(now - 4000), call)
}

fn generated(now: i64, streaming: bool) -> Vec<Value> {
    let name = "mcp__genui__generateSandboxedUi";
    let ask = asked("fixture-genui-ask", now - 9000, "지수 백오프가 재시도 간격을 어떻게 늘리는지 값을 바꿔 가며 볼 수 있게 해줘");
    if streaming {
        return vec![ask, called("fixture-genui", now - 6000, None, json!({ "name": name, "input": {}, "state": "composing" }))];
    }
    let view = json!({ "name": name, "input": sample_generated_ui(), "state": "succeeded", "result": "UI generated" });
    let table = json!({ "name": "mcp__genui__render_table", "input": sample_table(), "state": "succeeded", "result": "Table rendered" });
    vec![
        ask,
        called("fixture-genui", now - 6000, Some(now - 1000), view),
        called("fixture-genui-table", now - 900, Some(now - 800), table),
        answered("fixture-genui-answer", now - 700, "슬라이더를 움직이면 시도별 대기 시간과 누적 시간이 바로 바뀝니다. 값은 예시이고 지터는 넣지 않았습니다."),
    ]
}

fn images(now: i64) -> Vec<Value> {
    let ask = asked("fixture-shot-ask", now - 9000, "이 화면과 지금 빌드가 같은지 봐 줘");
    let mut out = vec![merged(&ask, json!({ "imageCount": 1, "images": [{ "id": "fixture-shot-attached", "mediaType": "image/png" }] }))];
    out.extend(SHOTS.iter().filter_map(|shot| {
        let file = shot.file?;
        let call = json!({
            "name": "Read", "kind": "read", "title": format!("Read {file}"), "input": { "file_path": format!("/Users/dev/captures/{file}") },
            "state": "succeeded", "result": "", "resultImages": [{ "id": shot.id, "mediaType": "image/png" }],
        });
        Some(called(shot.id, now - 8000, Some(now - 7800), call))
    }));
    out.push(answered("fixture-shot-answer", now - 700, "붙여 주신 화면과 캡처 넷을 견줘 보았습니다."));
    out
}

fn attachments(now: i64) -> Vec<Value> {
    let sent = json!({
        "imageCount": 1, "images": [{ "id": "fixture-shot-attached", "mediaType": "image/png" }],
        "files": [
            { "path": "/Users/dev/soguem/docs/결제 화면 기획서.pdf", "directory": false },
            { "path": "/Users/dev/Downloads/export-2026-10-19.csv", "directory": false },
            { "path": "/Users/dev/designs/checkout", "directory": true },
        ],
        "snippets": [{
            "label": "Claude 의 답",
            "text": "결제 버튼은 약관 동의 전까지 비활성으로 둡니다.\n금액이 0원이면 버튼 문구를 「무료로 시작」으로 바꿉니다.",
        }],
    });
    let files = json!({ "files": [{ "path": "/Users/dev/soguem/rust/crates/ui-session/src/composer.rs", "directory": false }] });
    vec![
        merged(&asked("fixture-attach-ask", now - 9000, "기획서와 이 화면, 그리고 앞서 정리한 규칙이 서로 맞는지 봐 줘"), sent),
        merged(&asked("fixture-attach-files-only", now - 5000, ""), files),
        answered("fixture-attach-answer", now - 700, "기획서 4쪽의 버튼 문구가 앞서 정한 규칙과 다릅니다."),
    ]
}

fn desktop(now: i64) -> Vec<Value> {
    let spawn = json!({
        "name": SPAWN_TASK_FULL_NAME, "state": "succeeded",
        "input": {
            "title": "레지스트리 테스트의 시각 픽스처를 한곳으로 모은다",
            "prompt": "rust/crates/server-engine/tests/terminal.rs 의 started_at 픽스처가 세 군데에 흩어져 있다. 한 함수로 모은다.",
            "tldr": "같은 시각 값을 세 테스트가 따로 만든다",
        },
        "result": "Created task_7f3a9c1e. The user sees a chip and can start it as its own session.",
    });
    let wrap_up = json!({
        "name": WRAP_UP_FULL_NAME, "state": "succeeded", "result": "Shown to the user.",
        "input": {
            "recap": "시각이 없는 행을 맨 뒤로 보내고 원본 배열 대신 사본을 정렬했습니다. 레지스트리 테스트 둘이 통과합니다.",
            "ask": "커밋할까요, 테스트를 더 돌려 볼까요?",
            "actions": [{ "action": "commit" }, { "label": "전체 테스트", "message": "전체 테스트를 돌려 줘" }],
        },
    });
    vec![
        called("fixture-spawn", now - 5000, Some(now - 4900), spawn),
        called("fixture-wrapup", now - 1200, Some(now - 1100), wrap_up),
        answered("fixture-wrapup-answer", now - 900, "정렬을 고쳤습니다. 다음 단계를 골라 주십시오."),
    ]
}

fn delegate(now: i64) -> Vec<Value> {
    let started = delegate_started_text(&StartedWorker { id: WORKER_ID.to_owned(), agent: AgentKind::Agy, directory: "/Users/dev/soguem".to_owned() });
    let review = json!({
        "name": DELEGATE_FULL_NAME, "state": "succeeded", "result": started,
        "input": {
            "title": "레지스트리 정렬 검토", "agent": "agy", "model": "gemini-4-neon",
            "prompt": "rust/crates/server-engine/src/terminal/claude_session_registry.rs 의 정렬 변경을 검토해 주십시오. 시각이 없는 행의 자리와 원본 배열을 바꾸는지를 봅니다.",
        },
    });
    let failed = json!({
        "name": DELEGATE_FULL_NAME, "state": "failed",
        "input": { "title": "테스트 보강", "isolation": "worktree", "prompt": "terminal.rs 에 시각이 없는 행의 테스트를 더해 주십시오." },
        "result": "You already have 3 workers running (the limit). Wait for a result or stop one with stop_worker before starting another.",
    });
    let consult = json!({
        "name": CONSULT_FULL_NAME, "state": "succeeded",
        "input": { "agent": "agy", "prompt": "정렬 비교 함수에서 시각이 없는 행을 음의 무한대로 두는 것과 따로 가르는 것 가운데 어느 쪽이 읽기 쉽습니까?" },
        "result": "Answer from Antigravity:\n\n따로 가르는 쪽이 읽기 쉽습니다. 비교 함수는 시각만 견주게 됩니다.",
    });
    let body = "원본 배열을 바꿉니다(`rows.sort_by_key`). 사본을 정렬해 주십시오. 그 밖의 문제는 없습니다.";
    vec![
        called("fixture-delegate", now - 9000, Some(now - 8800), review),
        called("fixture-delegate-failed", now - 8000, Some(now - 7900), failed),
        called("fixture-consult", now - 7000, Some(now - 5200), consult),
        answered("fixture-delegate-answer", now - 5000, "검토를 Antigravity 에게 맡겼습니다. 결과가 오면 이어 가겠습니다."),
        asked("fixture-delegate-result", now - 1500, &worker_result_display("레지스트리 정렬 검토", WorkerOutcome::Finished, body)),
        answered("fixture-delegate-next", now - 900, "지적대로 사본을 정렬하게 고치겠습니다."),
    ]
}

fn elicitation() -> Value {
    let request = json!({
        "message": "이슈를 만들 프로젝트와 우선순위를 고르십시오", "mode": "form",
        "requestedSchema": {
            "type": "object", "required": ["project", "summary"],
            "properties": {
                "project": {
                    "type": "string", "title": "프로젝트",
                    "oneOf": [
                        { "const": "AND", "title": "Android", "description": "앱 팀의 보드 · 스프린트 2주" },
                        { "const": "IOS", "title": "iOS", "description": "앱 팀의 보드 · 스프린트 2주" },
                        { "const": "WEB", "title": "Web", "description": "웹 팀의 칸반" },
                    ],
                },
                "labels": {
                    "type": "array", "title": "라벨",
                    "items": { "anyOf": [{ "const": "bug", "title": "버그" }, { "const": "ux", "title": "UX" }, { "const": "perf", "title": "성능" }] },
                },
                "summary": { "type": "string", "title": "제목", "description": "한 줄로 적습니다" },
                "points": { "type": "integer", "title": "스토리 포인트" },
                "urgent": { "type": "boolean", "title": "긴급", "default": false },
            },
        },
    });
    let request: ElicitationRequest = serde_json::from_value(request).expect("elicitation sample");
    to_value(new_elicitation_pending("fixture-elicitation", request))
}

fn parity_background(now: i64) -> Value {
    json!([
        { "id": "bg-dev", "title": "cargo xtask dev ui --port 5173", "state": "running", "backgrounded": true, "startedAt": now - 95_000, "toolUseID": "fixture-bg-1" },
        {
            "id": "bg-test", "title": "cargo test -p feature-sessions", "state": "failed", "backgrounded": true,
            "startedAt": now - 300_000, "finishedAt": now - 240_000, "summary": "exit 1",
        },
        {
            "id": "bg-build", "title": "scripts/package-app.sh", "state": "completed", "backgrounded": true,
            "startedAt": now - 500_000, "finishedAt": now - 380_000,
        },
    ])
}

fn parity(now: i64) -> Vec<Value> {
    let spawn = "fixture-agent-call";
    let inside = |item: Value| merged(&item, json!({ "parentToolUseID": spawn }));
    let find = json!({
        "name": "Agent", "kind": "other", "title": "세션 목록 정렬 찾기", "input": { "description": "세션 목록 정렬 찾기" },
        "subagent": { "type": "Explore", "task": "세션 목록 정렬 찾기" }, "state": "succeeded",
    });
    let grep = json!({ "name": "Grep", "kind": "search", "title": "by_start", "input": { "pattern": "by_start" }, "state": "succeeded" });
    let read = json!({
        "name": "Read", "kind": "read", "title": "session_list.rs",
        "input": { "file_path": "/Users/dev/soguem/rust/crates/feature-sessions/src/session_list.rs" }, "state": "succeeded",
    });
    let strengthen = json!({
        "name": "Agent", "kind": "other", "title": "정렬 테스트 보강", "input": { "description": "정렬 테스트 보강" },
        "subagent": { "task": "정렬 테스트 보강" }, "state": "running",
        "progress": { "activity": "Running cargo test -p feature-sessions --test session_list", "toolUses": 7, "tokens": 48_300 },
    });
    let answer = "정렬은 코어의 `rust/crates/feature-sessions/src/session_list.rs` 가 정하고 화면은 받은 순서대로 그립니다.";
    vec![
        asked("fixture-parity-user", now - 120_000, "세션 목록 정렬이 어디서 정해지는지 찾아 줘"),
        called(spawn, now - 118_000, Some(now - 80_000), find),
        inside(called("fixture-sub-1", now - 115_000, Some(now - 112_000), grep)),
        inside(called("fixture-sub-2", now - 110_000, Some(now - 108_000), read)),
        inside(answered("fixture-sub-3", now - 100_000, "정렬은 `session_list.rs` 의 `by_start` 가 정합니다.")),
        answered("fixture-parity-answer", now - 78_000, answer),
        noticed("fixture-parity-compact", now - 60_000, "compacted", "대화를 압축했습니다."),
        called("fixture-agent-running", now - 42_000, None, strengthen),
    ]
}

fn changes(scene: &str) -> Value {
    let registry = "rust/crates/server-engine/src/terminal/claude_session_registry.rs";
    let changes = json!({
        "available": true, "added": 31, "removed": 9, "stamp": "fixture",
        "files": [
            { "path": registry, "status": "modified", "added": 14, "removed": 6, "isBinary": false },
            { "path": "rust/crates/server-engine/tests/terminal.rs", "status": "modified", "added": 9, "removed": 3, "isBinary": false },
            { "path": "docs/세션 정렬.md", "status": "untracked", "added": 8, "removed": 0, "isBinary": false },
            { "path": "rust/crates/soguem-ui/public/mark.png", "status": "added", "added": 0, "removed": 0, "isBinary": true },
            { "path": "rust/crates/view-sessions/src/legacy_sort.rs", "status": "deleted", "added": 0, "removed": 0, "isBinary": false },
        ],
        "comments": [{
            "id": "c1", "path": registry, "line": 41, "lineText": "    rows.sort_by_key(|row| Reverse(start_of(row)));",
            "text": "원본 배열을 바꾸지 말고 사본을 정렬해 주십시오.",
        }],
    });
    if scene != "desktop" {
        return changes;
    }
    let scoped = json!({
        "scope": "base", "uncommitted": 3, "branch": "ABC-123/session-sort",
        "scopeOptions": [
            { "value": "base", "label": "main 대비 전체" },
            { "value": "uncommitted", "label": "커밋하지 않은 것" },
            { "value": "commit:9f1c2ab", "label": "9f1c2ab 시각 없는 행을 맨 뒤로" },
            { "value": "commit:41de0c7", "label": "41de0c7 레지스트리 정렬 테스트" },
        ],
    });
    merged(&changes, scoped)
}

fn diff_lines() -> Value {
    let comment = "    // 시각이 없는 행은 맨 뒤 — 분류 결과를 그대로 쓰는 대시보드도 같은 순서를 본다";
    json!([
        { "id": 0, "kind": "context", "text": "fn classify(rows: &mut [ClaudeSessionRow]) -> Vec<ClaudeSessionGroup> {", "oldNumber": 38, "newNumber": 38 },
        { "id": 1, "kind": "context", "text": "    let visible = |row: &&ClaudeSessionRow| is_visible(row);", "oldNumber": 39, "newNumber": 39 },
        { "id": 2, "kind": "removed", "text": "    group(rows.iter().filter(visible))", "oldNumber": 40 },
        { "id": 3, "kind": "added", "text": comment, "newNumber": 40 },
        { "id": 4, "kind": "added", "text": "    rows.sort_by_key(|row| Reverse(start_of(row)));", "newNumber": 41 },
        { "id": 5, "kind": "added", "text": "    group(rows.iter().filter(visible).cloned())", "newNumber": 42 },
        { "id": 6, "kind": "context", "text": "}", "oldNumber": 41, "newNumber": 43 },
        { "id": 7, "kind": "gap", "text": "" },
        { "id": 8, "kind": "context", "text": "fn start_of(row: &ClaudeSessionRow) -> i64 {", "oldNumber": 60, "newNumber": 62 },
        { "id": 9, "kind": "removed", "text": "    row.record.started_at.unwrap_or(0)", "oldNumber": 61 },
        { "id": 10, "kind": "added", "text": "    row.record.started_at.unwrap_or(i64::MIN)", "newNumber": 63 },
        { "id": 11, "kind": "context", "text": "}", "oldNumber": 62, "newNumber": 64 },
    ])
}

struct FixtureRow {
    row: Value,
    folder: &'static str,
    state: &'static str,
    day: i64,
    pinned: bool,
}

fn terminal_row() -> Value {
    json!({
        "key": "claude:5120", "agent": "claude", "sessionID": "x1", "pid": 5120, "origin": "external", "displayName": "요약 프롬프트 다듬기",
        "cwd": "/Users/dev/meeting", "directoryLabel": "~/meeting", "status": "busy", "canHandoff": true, "canClose": false,
    })
}

pub(super) struct Scene {
    pub id: String,
    pub head: Value,
    pub items: Vec<Value>,
    name: String,
    other: Value,
    other_items: Vec<Value>,
    ended: Value,
    fresh: Value,
    live: Value,
    changes: Value,
    rows: Vec<FixtureRow>,
    list_view: Value,
    worktrees: Value,
}

impl Scene {
    pub fn new(name: &str, now: i64) -> Self {
        let mut data: Value = serde_json::from_str(DATA).expect("dev-fixture-data.json");
        let id = text_of(&data, "sessionID").to_owned();
        let mut items = std::mem::take(data["items"].as_array_mut().expect("fixture items"));
        let mut head = merged(&with_models(&data["head"]), json!({ "background": [] }));
        let mut other_items = Vec::new();
        let ready = json!({ "kind": "ready" });
        let quiet = |head: &Value, patch: Value| {
            let status = merged(&head["status"], json!({ "isTurnActive": false }));
            merged(&merged(head, json!({ "pending": [], "phase": ready, "status": status })), patch)
        };
        match name {
            "signals" => {
                items.extend(signals(now));
                head = quiet(&head, json!({ "itemCount": items.len() }));
                head["status"]["mcpServers"] = json!([{ "name": "github", "status": "connected" }, { "name": "linear", "status": "needs-auth" }]);
            }
            "cards" => {
                items.extend(cards(now, head["status"].get("contextUsage")));
                head = quiet(&head, json!({ "itemCount": items.len() }));
            }
            "side" => head = quiet(&head, json!({ "asides": asides(now) })),
            "shell" => {
                items.push(shell(now));
                let status = merged(&head["status"], json!({ "isTurnActive": true, "turnStartedAt": now - 8000 }));
                head = merged(&head, json!({ "pending": [], "phase": { "kind": "working" }, "itemCount": items.len(), "status": status }));
            }
            "genui" => {
                items.extend(generated(now, false));
                head = quiet(&head, json!({}));
            }
            "genui-stream" => {
                items.extend(generated(now, true));
                let status = merged(&head["status"], json!({ "isTurnActive": true }));
                head = merged(&head, json!({ "pending": [], "status": status }));
            }
            "images" => {
                items.extend(images(now));
                head = quiet(&head, json!({ "itemCount": items.len() }));
            }
            "attachments" => {
                items.extend(attachments(now));
                let queued = json!([{
                    "id": "fixture-attach-queued", "text": "", "images": [], "files": [{ "path": "/Users/dev/soguem/README.md", "directory": false }],
                }]);
                head = quiet(&head, json!({ "itemCount": items.len(), "queued": queued }));
            }
            "desktop" => {
                items.extend(desktop(now));
                head = quiet(&head, json!({ "itemCount": items.len() }));
            }
            "delegate" => {
                items.extend(delegate(now));
                head = quiet(&head, json!({ "itemCount": items.len() }));
            }
            "long" => {
                other_items = long_conversation(&items, "b", 5, now);
                items = long_conversation(&items, "a", 8, now);
                head = quiet(&head, json!({ "itemCount": items.len() }));
            }
            "review" => head = quiet(&head, json!({})),
            "question" => head = keeping_pending(&head, |pending| pending["kind"] == "elicitation"),
            "plan" => {
                head = keeping_pending(&head, |pending| pending["kind"] == "permission" && pending["request"]["kind"] == "switch_mode");
            }
            "elicitation" => head = merged(&head, json!({ "pending": [elicitation()] })),
            "parity" | "rewind" => {
                items.extend(parity(now));
                head = quiet(&head, json!({ "background": parity_background(now) }));
                let resets_at = now.div_euclid(1000) + 2 * 3600;
                let status = json!({
                    "promptSuggestion": "테스트도 돌려서 확인해 줘", "cost": { "amount": 1.2764, "currency": "USD" },
                    "rateLimit": { "status": "allowed_warning", "window": "five_hour", "utilization": 0.91, "resetsAt": resets_at },
                });
                head["status"] = merged(&head["status"], status);
            }
            "cues" => {
                head = quiet(&head, json!({}));
                head["status"]["contextUsage"] = json!({
                    "categories": [], "totalTokens": 950_000, "maxTokens": 1_000_000, "autoCompactThreshold": 967_000, "isAutoCompactEnabled": true,
                });
            }
            _ => {}
        }
        Scene::with_neighbours(name.to_owned(), id, head, items, other_items, now)
    }

    fn with_neighbours(name: String, id: String, head: Value, items: Vec<Value>, other_items: Vec<Value>, now: i64) -> Self {
        let home = json!({ "kind": "home", "label": "홈", "directory": "/Users/dev" });
        let repo = json!({ "kind": "repo", "label": "soguem", "directory": "/Users/dev/soguem" });
        let worktree = json!({ "kind": "worktree", "label": "soguem · ABC-123", "directory": "/Users/dev/soguem/.worktrees/ABC-123" });
        let tab_worktree = json!({ "kind": "worktree", "label": "soguem · worktree", "worktreeOf": "/Users/dev/soguem", "directory": TAB_WORKTREE });
        let bare = merged(&head, json!({ "pending": [], "queued": [], "tasks": [] }));
        let ended_status = merged(&head["status"], json!({ "isTurnActive": false, "exitCode": 1 }));
        let ended = merged(
            &bare,
            json!({
                "id": "fixture-ended", "title": "빌드 스크립트 정리", "phase": { "kind": "exited", "code": 1 }, "status": ended_status,
                "startError": "error: Authentication required\nclaude exited with code 1",
            }),
        );
        let model = agy_models()[0]["value"].clone();
        let mut config = vec![json!({ "id": "model", "name": "Model", "category": "model", "currentValue": model, "options": agy_models() })];
        config.extend(head["status"]["configOptions"].as_array().into_iter().flatten().filter(|option| option["category"] != "model").cloned());
        let fresh_status = json!({ "agent": "agy", "isTurnActive": false, "model": model, "configOptions": config });
        let fresh = json!({
            "id": "fixture-fresh", "title": "홈", "phase": { "kind": "ready" }, "itemCount": 0, "agent": "agy",
            "status": merged(&without(&head["status"], "contextUsage"), fresh_status),
        });
        let fresh = merged(&merged(&bare, fresh), model_fields(AgentKind::Agy, model.as_str(), None));
        let other = merged(&head, json!({ "id": LONG_OTHER_ID, "title": "레지스트리 분류 정리", "itemCount": other_items.len() }));

        let mut sessions = vec![json!({
            "id": id, "title": head["title"], "target": repo, "pid": 4242, "isRunning": true, "phase": head["phase"], "phaseLabel": "응답 대기",
            "pendingCount": head["pending"].as_array().map_or(0, Vec::len), "agent": "claude",
        })];
        if name == "long" {
            sessions.push(json!({
                "id": other["id"], "title": other["title"], "target": repo, "pid": 4244, "isRunning": true, "phase": other["phase"], "phaseLabel": "대기",
                "pendingCount": 0, "agent": "claude",
            }));
        }
        if name == "delegate" {
            sessions.push(json!({
                "id": WORKER_ID, "title": "레지스트리 정렬 검토", "target": repo, "pid": 4250, "isRunning": true, "phase": { "kind": "working" },
                "phaseLabel": "실행 중", "pendingCount": 0, "agent": "agy", "parentID": id,
            }));
        }
        sessions.push(json!({
            "id": fresh["id"], "title": fresh["title"], "target": home, "pid": 4243, "isRunning": true, "phase": fresh["phase"], "phaseLabel": "대기",
            "pendingCount": 0, "agent": "agy",
        }));
        sessions.push(json!({
            "id": ended["id"], "title": ended["title"], "target": tab_worktree, "isRunning": false, "phase": ended["phase"], "phaseLabel": "종료됨",
            "startError": ended["startError"], "pendingCount": 0, "agent": "claude",
        }));
        let dormant = json!({
            "sessionID": "d1", "title": "알림 문구 다듬기", "cwd": "/Users/dev/soguem", "directoryLabel": "soguem", "modifiedAt": now - 20 * HOUR,
        });
        let mut live = json!({
            "sessions": sessions, "launchTargets": [home, repo, worktree], "launchTargetsTitle": "~/Documents/GitHub", "dormant": [dormant],
        });
        if name == "desktop" {
            live["archived"] = json!([{
                "sessionID": "a1", "title": "온보딩 문구 정리", "cwd": "/Users/dev/soguem", "directoryLabel": "soguem", "modifiedAt": now - 4 * DAY,
            }]);
        }
        if name != "home" && !name.starts_with("mood-") {
            live["focusedSessionID"] = match name.as_str() {
                "ended" => ended["id"].clone(),
                "fresh" => fresh["id"].clone(),
                _ => id.clone().into(),
            };
        }

        let mut list_view = to_value(DEFAULT_SESSION_LIST_VIEW);
        match name.as_str() {
            "sidebar-date" => list_view["groupBy"] = "date".into(),
            "sidebar-state" => list_view["groupBy"] = "state".into(),
            _ => {}
        }
        Scene {
            rows: fixture_rows(&name, &id, &head, &ended, &fresh, &dormant, now),
            worktrees: worktrees(&ended, &dormant, now),
            changes: changes(&name),
            name,
            id,
            head,
            items,
            other,
            other_items,
            ended,
            fresh,
            live,
            list_view,
        }
    }

    pub fn topics(&self) -> Vec<(String, Value)> {
        let mut topics = vec![
            (session_changes_topic(&self.id), self.changes.clone()),
            (SESSIONS_LIVE_TOPIC.to_owned(), self.live.clone()),
            (SESSIONS_LIST_TOPIC.to_owned(), self.list_state()),
            (SESSIONS_ATTENTION_TOPIC.to_owned(), json!({ "unseen": [self.fresh["id"]] })),
            (SESSIONS_MOOD_TOPIC.to_owned(), mood(&self.name)),
            (session_topic(&self.id), self.head.clone()),
            (session_topic(text_of(&self.ended, "id")), self.ended.clone()),
            (session_topic(text_of(&self.fresh, "id")), self.fresh.clone()),
        ];
        if self.name == "long" {
            topics.push((session_topic(LONG_OTHER_ID), self.other.clone()));
        }
        topics
    }

    pub fn list_state(&self) -> Value {
        let view = &self.list_view;
        let group_by = text_of(view, "groupBy");
        let shown: Vec<&FixtureRow> = self
            .rows
            .iter()
            .filter(|entry| match text_of(view, "status") {
                "all" => true,
                "archived" => entry.row["archived"] == true,
                _ => entry.row["archived"] != true,
            })
            .collect();
        let mut groups: IndexMap<String, Value> = IndexMap::new();
        for entry in shown.iter().filter(|entry| !entry.pinned) {
            let folder = entry.folder;
            let (key, title) = match group_by {
                "folder" => (format!("folder:{folder}"), folder),
                "date" => {
                    let title = match entry.day {
                        0 => "오늘",
                        1 => "어제",
                        3 => "목요일",
                        _ => "이전",
                    };
                    (format!("date:{}", entry.day), title)
                }
                "state" => {
                    let title = match entry.state {
                        "needsInput" => "입력 필요",
                        "review" => "검토 대기",
                        "working" => "작업 중",
                        _ => "완료",
                    };
                    (format!("state:{}", entry.state), title)
                }
                _ => ("all".to_owned(), ""),
            };
            let group = groups.entry(key.clone()).or_insert_with(|| {
                let mut group = json!({ "key": key, "title": title, "rows": [], "archivable": 0 });
                if group_by == "folder" {
                    group["directory"] = if folder == "홈" { "/Users/dev".into() } else { format!("/Users/dev/{folder}").into() };
                }
                group
            });
            let mut row = entry.row.clone();
            if group_by != "folder" {
                let parts: Vec<&str> = row["meta"].as_str().into_iter().chain([folder]).collect();
                row["meta"] = parts.join(" · ").into();
            }
            let archivable = row["actions"].as_array().is_some_and(|actions| actions.iter().any(|action| action == "archive"));
            if archivable {
                group["archivable"] = (group["archivable"].as_i64().unwrap_or(0) + 1).into();
            }
            if let Some(rows) = group["rows"].as_array_mut() {
                rows.push(row);
            }
        }
        let terminal = terminal_row();
        let filtered = serde_json::from_value(view.clone()).is_ok_and(|view| !is_default_session_list_view(&view));
        json!({
            "view": view, "filtered": filtered,
            "pinned": shown.iter().filter(|entry| entry.pinned).map(|entry| entry.row.clone()).collect::<Vec<_>>(),
            "groups": groups.into_values().collect::<Vec<_>>(),
            "elsewhere": [{
                "key": "registry:claude:5120", "target": { "kind": "registry", "row": terminal }, "sessionID": terminal["sessionID"],
                "title": terminal["displayName"], "meta": "Claude · ~/meeting", "indicator": "working", "statusLabel": "외부 실행 중", "badge": 0,
                "actions": ["handoff", "reveal"], "directory": terminal["cwd"],
            }],
        })
    }

    fn pin(&mut self, session_id: &Value, pinned: bool) -> bool {
        let Some(entry) = self.rows.iter_mut().find(|entry| entry.row.get("sessionID") == Some(session_id)) else { return false };
        entry.pinned = pinned;
        for action in entry.row["actions"].as_array_mut().into_iter().flatten() {
            if action == "pin" || action == "unpin" {
                *action = if pinned { "unpin".into() } else { "pin".into() };
            }
        }
        true
    }

    pub fn answer(&mut self, name: &str, args: &Value, now: i64, publish: impl Fn(&str, Value)) -> Value {
        match name {
            "session.items" => {
                if args["id"] == self.id.as_str() {
                    json!({ "seq": self.head["itemsSeq"], "items": self.items })
                } else if args["id"] == LONG_OTHER_ID {
                    json!({ "seq": self.other["itemsSeq"], "items": self.other_items })
                } else {
                    json!({ "seq": 0, "items": [] })
                }
            }
            "session.promptHistory" => json!([{ "display": "실패한 테스트부터 고쳐 줘" }, { "display": "! git status --short" }]),
            "session.submit" => to_value(CommandCatalog::native(text_of(args, "text"))),
            "session.planMeters" => fixture_plan(),
            "session.peers" => json!([
                { "id": "peer-1", "title": "빌드 스크립트 정리", "detail": "soguem · 응답 대기" },
                { "id": "peer-2", "title": "회의록 요약 섹션 고치기", "detail": "meeting · 작업 중" },
            ]),
            "session.peerSnippet" => json!({ "label": "세션 · 빌드 스크립트 정리", "text": "Another session in this app…" }),
            "session.backgroundOutput" => {
                let ready = "▸ http://127.0.0.1:5173 — 파일을 고치면 다시 빌드하고 화면을 새로 부릅니다\n▸ 빌드 중 …\n▸ 4.1초 걸렸습니다\n";
                json!({ "text": if args["taskID"] == "bg-dev" { ready } else { "error: 2 tests failed\n" } })
            }
            "session.rewindPoints" => json!([
                { "itemID": "fixture-parity-user", "text": "세션 목록 정렬이 어디서 정해지는지 찾아 줘", "at": now - 120_000, "code": true },
                { "itemID": "fixture-older-user", "text": "실패한 테스트부터 고쳐 줘", "at": now - HOUR, "code": false },
            ]),
            "session.rewindPreview" => json!({
                "turns": 2, "native": true,
                "changes": [
                    { "path": "rust/crates/feature-sessions/src/session_list.rs", "status": "modified" },
                    { "path": "rust/crates/feature-sessions/tests/session_list.rs", "status": "modified" },
                    { "path": "notes/sort.md", "status": "added" },
                ],
            }),
            "session.history" => {
                let row = |id: &str, title: &str| json!({ "sessionID": id, "title": title, "cwd": "/Users/dev/soguem", "agent": "claude" });
                let updated = |row: Value, ago: i64| merged(&row, json!({ "updatedAt": to_iso(now - ago) }));
                json!([
                    updated(row("h1", "위키 그래프를 Wiki 탭 안으로 넣는다"), 14 * 60_000),
                    updated(row("h2", "마크다운 렌더러를 하나로 합친다"), 5 * HOUR),
                    row("h3", "세션 탭 목록을 다시 그린다"),
                ])
            }
            "session.files" => {
                let query = text_of(args, "query").to_lowercase();
                let paths = [
                    "rust/crates/shared-protocol/src/protocol/sessions.rs",
                    "rust/crates/feature-sessions/src/module.rs",
                    "rust/crates/view-sessions/src/sessions_view.rs",
                    "rust/crates/ui-session/src/composer.rs",
                    "rust/vendor/README.md",
                ];
                json!(paths.iter().filter(|path| path.to_lowercase().contains(&query)).collect::<Vec<_>>())
            }
            "session.fileDiff" => diff_lines(),
            "session.file" => {
                let content = "/// 세션 행을 시작 시각 순으로\npub fn by_start(lhs: &Row, rhs: &Row) -> Ordering {\n    start_of(rhs).cmp(&start_of(lhs))\n}\n\nconst LIMIT: usize = 50; // 한 번에 보일 행\n";
                json!({ "path": args["path"], "truncated": false, "isBinary": false, "content": content })
            }
            "session.fileTree" => {
                let mut paths: Vec<&str> = self.changes["files"].as_array().into_iter().flatten().map(|file| text_of(file, "path")).collect();
                paths.extend(["README.md", "rust/Cargo.toml", "rust/crates/server-engine/src/terminal/terminal_launch.rs"]);
                json!({ "nodes": file_tree(&paths), "truncated": false })
            }
            "sessions.list.view" => {
                self.list_view = if args["reset"] == true { to_value(DEFAULT_SESSION_LIST_VIEW) } else { merged(&self.list_view, args["view"].clone()) };
                publish(SESSIONS_LIST_TOPIC, self.list_state());
                Value::Null
            }
            "sessions.pin" => {
                if self.pin(&args["sessionID"], args["pinned"] == true) {
                    publish(SESSIONS_LIST_TOPIC, self.list_state());
                }
                Value::Null
            }
            "sessions.archive" if args["discardWorktree"] != true && args["id"] == self.ended["id"] => {
                json!({ "confirmation": "worktree에 커밋하지 않은 변경 1건이 남아 있습니다. 보관하면 worktree와 함께 삭제됩니다." })
            }
            "sessions.worktrees" => self.worktrees.clone(),
            "sessions.worktree.remove" if args["discard"] != true && text_of(args, "path").ends_with("a81d0e") => {
                json!({ "confirmation": "worktree에 커밋하지 않은 변경 2건이 남아 있습니다. 지우면 그 변경도 함께 사라집니다." })
            }
            "sessions.worktrees.cleanup" => {
                if args["includeDirty"] == true {
                    json!({ "removed": 3, "kept": 0 })
                } else {
                    json!({ "removed": 2, "kept": 1 })
                }
            }
            "sessions.open" => json!({ "id": self.fresh["id"] }),
            "sessions.transcript" => {
                let status = merged(&self.head["status"], json!({ "isTurnActive": false }));
                let ended = json!({ "pending": [], "tasks": [], "background": [], "phase": { "kind": "exited", "code": 0 }, "status": status });
                json!({ "head": merged(&self.head, ended), "items": self.items.iter().take(8).collect::<Vec<_>>() })
            }
            _ => Value::Null,
        }
    }
}

fn keeping_pending(head: &Value, keep: impl Fn(&Value) -> bool) -> Value {
    let pending: Vec<&Value> = head["pending"].as_array().into_iter().flatten().filter(|pending| keep(pending)).collect();
    merged(head, json!({ "pending": pending }))
}

fn fixture_rows(scene: &str, id: &str, head: &Value, ended: &Value, fresh: &Value, dormant: &Value, now: i64) -> Vec<FixtureRow> {
    let pending = head["pending"].as_array().map_or(0, Vec::len);
    let state = if pending > 0 {
        "needsInput"
    } else if head["phase"]["kind"] == "working" {
        "working"
    } else {
        "review"
    };
    let (ended_key, fresh_key) = (format!("live:{}", text_of(ended, "id")), format!("live:{}", text_of(fresh, "id")));
    let past = |id: &str, title: &str, folder: &str, days: i64| json!({ "sessionID": id, "title": title, "cwd": format!("/Users/dev/{folder}"), "directoryLabel": folder, "modifiedAt": now - days * DAY });
    let mut rows = vec![FixtureRow {
        folder: "soguem",
        state,
        day: 0,
        pinned: false,
        row: json!({
            "key": format!("live:{id}"), "target": { "kind": "live", "id": id }, "sessionID": "fixture-sid", "title": head["title"],
            "meta": "ABC-123/session-sort", "branch": "ABC-123/session-sort", "indicator": if state == "review" { "none" } else { state },
            "statusLabel": "응답 대기", "badge": pending, "liveID": id, "actions": ["rename", "pin", "reveal", "archive", "close"],
            "directory": "/Users/dev/soguem",
        }),
    }];
    if scene == "delegate" {
        rows.push(FixtureRow {
            folder: "soguem",
            state: "working",
            day: 0,
            pinned: false,
            row: json!({
                "key": format!("live:{WORKER_ID}"), "target": { "kind": "live", "id": WORKER_ID }, "title": "레지스트리 정렬 검토",
                "meta": "Antigravity · ABC-123/session-sort", "branch": "ABC-123/session-sort", "indicator": "working", "statusLabel": "실행 중", "badge": 0,
                "liveID": WORKER_ID, "actions": ["rename", "reveal", "close"], "directory": "/Users/dev/soguem", "parentKey": format!("live:{id}"),
            }),
        });
    }
    rows.extend([
        FixtureRow {
            folder: "soguem",
            state: "done",
            day: 1,
            pinned: false,
            row: json!({
                "key": ended_key, "target": { "kind": "live", "id": ended["id"] }, "title": ended["title"], "meta": "worktree", "worktree": true,
                "indicator": "failed", "statusLabel": "종료됨", "badge": 0, "liveID": ended["id"], "actions": ["rename", "reveal", "close"],
                "directory": TAB_WORKTREE,
            }),
        },
        FixtureRow {
            folder: "홈",
            state: "review",
            day: 0,
            pinned: false,
            row: json!({
                "key": fresh_key, "target": { "kind": "live", "id": fresh["id"] }, "title": fresh["title"], "indicator": "none", "statusLabel": "대기",
                "badge": 0, "liveID": fresh["id"], "actions": ["rename", "reveal", "close"], "directory": "/Users/dev",
            }),
        },
        FixtureRow {
            folder: "meeting",
            state: "done",
            day: 3,
            pinned: false,
            row: json!({
                "key": "past:d2", "target": { "kind": "past", "hit": past("d2", "회의록 요약 섹션 고치기", "meeting", 3) }, "sessionID": "d2",
                "title": "회의록 요약 섹션 고치기", "meta": "main", "branch": "main", "indicator": "none", "statusLabel": "휴면", "badge": 0,
                "actions": ["pin", "reveal", "archive", "close"], "directory": "/Users/dev/meeting",
            }),
        },
        FixtureRow {
            folder: "soguem",
            state: "done",
            day: 1,
            pinned: true,
            row: json!({
                "key": "past:d1", "target": { "kind": "past", "hit": dormant }, "sessionID": "d1", "title": "알림 문구 다듬기", "meta": "main · soguem",
                "branch": "main", "indicator": "none", "statusLabel": "휴면", "badge": 0, "actions": ["unpin", "reveal", "archive", "close"],
                "directory": "/Users/dev/soguem",
            }),
        },
        FixtureRow {
            folder: "soguem",
            state: "done",
            day: 9,
            pinned: false,
            row: json!({
                "key": "past:a1", "target": { "kind": "past", "hit": past("a1", "온보딩 문구 정리", "soguem", 9), "archived": true }, "sessionID": "a1",
                "title": "온보딩 문구 정리", "meta": "main", "branch": "main", "indicator": "none", "statusLabel": "보관됨", "badge": 0, "archived": true,
                "actions": ["reveal", "unarchive"], "directory": "/Users/dev/soguem",
            }),
        },
    ]);
    rows
}

fn worktrees(ended: &Value, dormant: &Value, now: i64) -> Value {
    let old = json!({ "sessionID": "a2", "title": "회의 요약 섹션 재정렬", "directoryLabel": "meeting", "modifiedAt": now - 8 * DAY });
    json!({
        "removable": 3, "dirty": 1,
        "groups": [
            {
                "title": "soguem", "directory": "/Users/dev/soguem",
                "worktrees": [
                    {
                        "path": "/Users/dev/soguem/.claude/worktrees/soguem-3f9c21",
                        "owner": { "title": ended["title"], "state": "open", "target": { "kind": "live", "id": ended["id"] } },
                        "locked": "열린 세션이 쓰는 중입니다. 세션을 보관하거나 닫으면 지울 수 있습니다.", "createdAt": now - 26 * HOUR,
                    },
                    {
                        "path": "/Users/dev/soguem/.claude/worktrees/soguem-a81d0e", "branch": "claude/notice-copy",
                        "owner": { "title": "알림 문구 다듬기", "state": "dormant", "target": { "kind": "past", "hit": dormant } },
                        "unsaved": "worktree에 커밋하지 않은 변경 2건이 남아 있습니다.", "createdAt": now - 2 * DAY,
                    },
                    { "path": "/Users/dev/soguem/.claude/worktrees/soguem-77c2b4", "createdAt": now - 6 * DAY },
                ],
            },
            {
                "title": "meeting", "directory": "/Users/dev/meeting",
                "worktrees": [{
                    "path": "/Users/dev/meeting/.claude/worktrees/meeting-c09e11", "branch": "claude/summary-sections",
                    "owner": { "title": "회의 요약 섹션 재정렬", "state": "archived", "target": { "kind": "past", "hit": old, "archived": true } },
                    "createdAt": now - 8 * DAY,
                }],
            },
        ],
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use sha2::{Digest, Sha256};

    use super::*;

    fn canonical(value: &Value, out: &mut String) {
        match value {
            Value::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    canonical(item, out);
                }
                out.push(']');
            }
            Value::Object(fields) => {
                let mut keys: Vec<&String> = fields.keys().collect();
                keys.sort();
                out.push('{');
                for (index, key) in keys.into_iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push_str(&jskit::json::stringify(key));
                    out.push(':');
                    canonical(&fields[key], out);
                }
                out.push('}');
            }
            plain => out.push_str(&jskit::json::stringify(plain)),
        }
    }

    fn hash(value: &Value) -> Value {
        let mut out = String::new();
        canonical(value, &mut out);
        let digest: String = Sha256::digest(out).iter().map(|byte| format!("{byte:02x}")).collect();
        digest[..24].into()
    }

    #[test]
    fn 모든_장면의_토픽과_답이_골든과_같다() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/fixture.json");
        let golden: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("golden")).expect("golden");
        let mut seen = golden.clone();
        let now = golden["now"].as_i64().expect("now");
        let mut wrong = Vec::new();
        for (at, expected) in golden["scenes"].as_array().expect("scenes").iter().enumerate() {
            let seen = &mut seen["scenes"][at];
            let name = text_of(expected, "name");
            let mut scene = Scene::new(name, now);
            assert_eq!(scene.id, text_of(expected, "id"));
            let topics: Vec<(String, Value)> = scene.topics();
            let names: Vec<Value> = topics.iter().map(|(topic, _)| topic.as_str().into()).collect();
            assert_eq!(names, expected["topics"].as_array().unwrap().iter().map(|topic| topic[0].clone()).collect::<Vec<_>>(), "{name}");
            for (index, ((topic, value), expected)) in topics.iter().zip(expected["topics"].as_array().unwrap()).enumerate() {
                seen["topics"][index][1] = hash(value);
                if seen["topics"][index] != *expected {
                    wrong.push((format!("{name} {topic}"), value.clone()));
                }
            }
            for (index, expected) in expected["answers"].as_array().unwrap().iter().enumerate() {
                let mut args = expected[1].clone();
                if args["id"] == "$ID" {
                    args["id"] = scene.id.as_str().into();
                }
                let published = RefCell::new(Vec::new());
                let answer = scene.answer(text_of_index(expected), &args, now, |topic, value| published.borrow_mut().push(json!([topic, hash(&value)])));
                let seen = &mut seen["answers"][index];
                seen[2] = hash(&answer);
                seen[3] = Value::Array(published.into_inner());
                if seen != expected {
                    wrong.push((format!("{name} #{index} {} {args}", text_of_index(expected)), answer));
                }
            }
        }
        if std::env::var("UPDATE_GOLDEN").is_ok_and(|value| value == "1") {
            std::fs::write(path, seen.to_string()).expect("golden");
            return;
        }
        if let Some((_, value)) = wrong.first() {
            eprintln!("{value:#}");
        }
        assert_eq!(wrong.iter().map(|(what, _)| what).collect::<Vec<_>>(), Vec::<&String>::new());
    }

    fn text_of_index(entry: &Value) -> &str {
        entry[0].as_str().unwrap_or_default()
    }
}
