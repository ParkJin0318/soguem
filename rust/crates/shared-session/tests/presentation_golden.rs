mod support;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde::Serialize;
use serde_json::{Value, json};
use shared_session::*;
use support::{korean, read};

fn golden_folder() -> PathBuf {
    std::env::var_os("GOLDEN_DIR").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden"), PathBuf::from)
}

fn golden(name: &str) -> Value {
    let path = golden_folder().join(format!("{name}.json"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))).unwrap()
}

fn value(from: impl Serialize) -> Value {
    serde_json::to_value(from).unwrap()
}

fn same(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(left), Value::Number(right)) => left.as_f64() == right.as_f64(),
        (Value::Array(left), Value::Array(right)) => left.len() == right.len() && left.iter().zip(right).all(|(left, right)| same(left, right)),
        (Value::Object(left), Value::Object(right)) => {
            left.len() == right.len() && left.iter().all(|(key, value)| right.get(key).is_some_and(|other| same(value, other)))
        }
        _ => left == right,
    }
}

fn compare(cases: &Value, name: &str, outputs: usize, run: impl Fn(&[Value]) -> Value) {
    korean();
    let cases = cases[name].as_array().unwrap_or_else(|| panic!("{name} 이 없다"));
    assert!(!cases.is_empty());
    let mut wrong = Vec::new();
    for case in cases {
        let case = case.as_array().unwrap();
        let (args, expected) = case.split_at(case.len() - outputs);
        let expected = if outputs == 1 { expected[0].clone() } else { json!(expected) };
        let actual = run(args);
        if !same(&actual, &expected) {
            wrong.push(format!("{}\n  원본 {expected}\n  러스트 {actual}", json!(args)));
        }
    }
    assert!(wrong.is_empty(), "{name}: {}건 중 {}건이 다르다\n{}", cases.len(), wrong.len(), wrong[..wrong.len().min(8)].join("\n"));
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_else(|| panic!("글이 아니다: {value}"))
}

fn packed(code: &str, language: Option<&str>) -> Value {
    let token = |token: &Token| format!("{}{}+{}", &token.kind.as_str()[..1], token.range.location, token.range.length);
    json!(CodeHighlighter::tokens(code, language).iter().map(token).collect::<Vec<_>>().join(" "))
}

#[test]
fn 구문_강조() {
    let cases = golden("highlighter");
    for name in ["tokens", "aliases"] {
        compare(&cases, name, 1, |args| packed(text(&args[1]), args[0].as_str()));
    }
    compare(&cases, "normalized", 1, |args| json!(CodeHighlighter::normalized(args[0].as_str())));
    compare(&cases, "length", 2, |args| {
        let length = args[0].as_u64().unwrap() as usize;
        let last = format!("{} ", "가".repeat(length - 1));
        let first = format!("1 {}", "가".repeat(length - 2));
        json!([CodeHighlighter::tokens(&last, Some("swift")).len(), CodeHighlighter::tokens(&first, Some("swift")).len()])
    });
    compare(&golden("highlighter-fuzz"), "tokens", 1, |args| packed(text(&args[1]), args[0].as_str()));
}

fn chunks(text: &str) -> Value {
    let chunks = StreamingMarkdown::split(text);
    let code = |block: &str| StreamingMarkdown::fenced_code(block).map(|fenced| json!([fenced.language, fenced.code]));
    let done: Vec<_> = chunks.done.iter().map(|block| code(block)).collect();
    let closed = (StreamingMarkdown::auto_close(&chunks.tail), StreamingMarkdown::auto_close(text));
    json!([chunks.done, chunks.tail, closed.0, closed.1, done, code(&chunks.tail)])
}

fn hash(text: &str) -> u32 {
    text.bytes().fold(0x811c_9dc5, |hash: u32, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193))
}

#[test]
fn 흘러오는_마크다운() {
    let cases = golden("streaming-markdown");
    compare(&cases, "whole", 1, |args| chunks(text(&args[0])));
    compare(&cases, "prefixes", 1, |args| {
        let document = text(&args[0]);
        let ends = document.char_indices().map(|(at, _)| at).chain([document.len()]);
        json!(ends.map(|end| hash(&chunks(&document[..end]).to_string())).collect::<Vec<_>>())
    });
}

#[test]
fn 단축키() {
    let cases = golden("keybindings");
    compare(&cases, "normalizeSequence", 1, |args| json!(normalize_sequence(text(&args[0]))));
    compare(&cases, "pressName", 1, |args| json!(press_name(&read(&args[0]))));
    let map = |blocks: &Value| keymap(&read::<Vec<KeyBindingBlock>>(blocks));
    compare(&cases, "keymap", 1, |args| {
        let table = map(&args[0]);
        json!(table.iter().map(|(context, table)| json!([context, table.iter().collect::<Vec<_>>()])).collect::<Vec<_>>())
    });
    compare(&cases, "lookupKeys", 1, |args| value(lookup_keys(&map(&args[0]), &read::<Vec<KeyContext>>(&args[1]), &read::<Vec<String>>(&args[2]))));
}

#[test]
fn 미리보기_설정() {
    let cases = golden("preview");
    compare(&cases, "parseLaunchFile", 1, |args| match parse_launch_file(text(&args[0])) {
        Ok(file) => value(file),
        Err(error) => {
            assert!(error.contains("launch.json"), "{error}");
            json!({ "error": true })
        }
    });
    compare(&cases, "isLocalURL", 1, |args| json!(is_local_url(text(&args[0]))));
    compare(&cases, "previewTopic", 1, |args| json!(preview_topic(text(&args[0]))));
}

fn constant(name: &str) -> Value {
    let limits = |range: LimitRange| json!({ "min": range.min, "max": range.max, "default": range.default });
    match name {
        "DELEGATE_TOOL" => json!(DELEGATE_TOOL),
        "STOP_WORKER_TOOL" => json!(STOP_WORKER_TOOL),
        "CONSULT_TOOL" => json!(CONSULT_TOOL),
        "DELEGATE_FULL_NAME" => json!(DELEGATE_FULL_NAME),
        "STOP_WORKER_FULL_NAME" => json!(STOP_WORKER_FULL_NAME),
        "CONSULT_FULL_NAME" => json!(CONSULT_FULL_NAME),
        "WORKER_ISOLATIONS" => json!(WORKER_ISOLATIONS),
        "WORKER_OUTCOMES" => json!(WORKER_OUTCOMES),
        "WORKER_LIMIT" => limits(WORKER_LIMIT),
        "CONSULT_TIMEOUT" => limits(CONSULT_TIMEOUT),
        "WORKER_RESULT_LIMIT" => json!(WORKER_RESULT_LIMIT),
        "DELEGATE_DESCRIPTION" => json!(DELEGATE_DESCRIPTION),
        "STOP_WORKER_DESCRIPTION" => json!(STOP_WORKER_DESCRIPTION),
        "CONSULT_DESCRIPTION" => json!(CONSULT_DESCRIPTION),
        "DELEGATE_SYSTEM_PROMPT" => json!(DELEGATE_SYSTEM_PROMPT),
        "WORKER_SYSTEM_PROMPT" => json!(WORKER_SYSTEM_PROMPT),
        "CONSULT_SYSTEM_PROMPT" => json!(CONSULT_SYSTEM_PROMPT),
        "SESSION_MCP_SERVER" => json!(SESSION_MCP_SERVER),
        "SPAWN_TASK_TOOL" => json!(SPAWN_TASK_TOOL),
        "DISMISS_TASK_TOOL" => json!(DISMISS_TASK_TOOL),
        "SPAWN_TASK_FULL_NAME" => json!(SPAWN_TASK_FULL_NAME),
        "DISMISS_TASK_FULL_NAME" => json!(DISMISS_TASK_FULL_NAME),
        "SPAWN_TASK_DESCRIPTION" => json!(SPAWN_TASK_DESCRIPTION),
        "DISMISS_TASK_DESCRIPTION" => json!(DISMISS_TASK_DESCRIPTION),
        "LIST_SESSIONS_TOOL" => json!(LIST_SESSIONS_TOOL),
        "READ_SESSION_TOOL" => json!(READ_SESSION_TOOL),
        "SEND_MESSAGE_TOOL" => json!(SEND_MESSAGE_TOOL),
        "SESSION_ALLOWED_TOOLS" => json!(SESSION_ALLOWED_TOOLS),
        "LIST_SESSIONS_DESCRIPTION" => json!(LIST_SESSIONS_DESCRIPTION),
        "READ_SESSION_DESCRIPTION" => json!(READ_SESSION_DESCRIPTION),
        "SEND_MESSAGE_DESCRIPTION" => json!(SEND_MESSAGE_DESCRIPTION),
        "SPAWN_TASK_SYSTEM_PROMPT" => json!(SPAWN_TASK_SYSTEM_PROMPT),
        other => panic!("모르는 상수 {other}"),
    }
}

#[test]
fn 맡기기와_세션_사이의_말() {
    let cases = golden("delegate");
    compare(&cases, "constants", 1, |args| constant(text(&args[0])));
    compare(&cases, "delegatedTask", 1, |args| value(delegated_task(&args[0])));
    compare(&cases, "consultQuestion", 1, |args| value(consult_question(&args[0])));
    compare(&cases, "spawnedTask", 1, |args| value(spawned_task(&args[0])));
    compare(&cases, "dismissedTaskID", 1, |args| value(dismissed_task_id(&args[0])));
    compare(&cases, "delegateStartedText", 1, |args| {
        json!(delegate_started_text(&StartedWorker { id: read(&args[0]), agent: read(&args[1]), directory: read(&args[2]) }))
    });
    compare(&cases, "delegatedWorkerID", 1, |args| json!(delegated_worker_id(args[0].as_str())));
    compare(&cases, "spawnedTaskID", 1, |args| json!(spawned_task_id(args[0].as_str())));
    compare(&cases, "workerResultBody", 1, |args| {
        let answer = match &args[0] {
            Value::Array(long) => {
                let (head, length) = (text(&long[0]), long[1].as_u64().unwrap() as usize);
                let character = head.chars().next().unwrap();
                let tail = if character == '😀' { "끝" } else { "" };
                format!("{}{tail}", character.to_string().repeat(length - tail.chars().count()))
            }
            answer => text(answer).to_owned(),
        };
        let body = worker_result_body(&answer, "w1", read::<Option<WorkerOutcome>>(&args[1]));
        let count = body.chars().count();
        if count > 1000 { json!([count, body.chars().skip(count - 120).collect::<String>()]) } else { json!(body) }
    });
    compare(&cases, "prompts", 2, |args| json!([worker_prompt_display(text(&args[0])), peer_prompt_display(text(&args[0]))]));
}

#[test]
fn 백그라운드_작업과_타임라인() {
    let cases = golden("background");
    compare(&cases, "timeline", 1, |args| value(background_timeline(&read(&args[0]), args[1].as_i64().unwrap(), args[2].as_f64())));
    compare(&cases, "labels", 2, |args| {
        let seconds = args[0].as_f64().unwrap();
        json!([elapsed_label(seconds), span_label(seconds)])
    });
    compare(&cases, "taskList", 2, |args| {
        let mut model = new_conversation_model();
        model.items = read::<Vec<ConversationItem>>(&args[0]).into_iter().map(Rc::new).collect();
        model.background = read(&args[1]);
        json!([background_task_list(&model), running_background_count(&model)])
    });
}

#[test]
fn 넘겨주는_대화() {
    let cases = golden("handoff");
    compare(&cases, "conversationHandoff", 3, |args| {
        let items: Vec<Rc<ConversationItem>> = read::<Vec<ConversationItem>>(&args[0]).into_iter().map(Rc::new).collect();
        let handoff = conversation_handoff(&items, args[1].as_i64());
        json!([handoff, handoff.as_ref().map(handoff_notice), switch_notice("Claude", handoff.as_ref())])
    });
    compare(&cases, "strip", 2, |args| json!([is_handoff(text(&args[0])), strip_handoff(text(&args[0]))]));
}

#[test]
fn 훅_이벤트() {
    let cases = golden("hook-event");
    compare(&cases, "event", 2, |args| {
        let event = hook_event_from_input(read(&args[0]), &args[1]);
        json!([event, hook_event_display_detail(&event)])
    });
    compare(&cases, "names", 1, |_| json!(HOOK_EVENT_NAMES));
}

#[test]
fn 글_속의_파일_자리() {
    let cases = golden("file-reference");
    compare(&cases, "fileReference", 1, |args| value(file_reference(text(&args[0]))));
    compare(&cases, "fileLinkTarget", 1, |args| value(file_link_target(text(&args[0]))));
    compare(&cases, "linkFileReferences", 1, |args| json!(link_file_references(text(&args[0]))));
}

#[test]
fn 명령_카드() {
    let cases = golden("cards");
    compare(&cases, "cardText", 1, |args| {
        let card: CommandCard = read(&args[0]);
        assert!(same(&value(&card), &args[0]));
        json!(card_text(&card))
    });
    compare(&cases, "loadingCard", 1, |args| value(loading_card(text(&args[0]), text(&args[1]))));
    compare(&cases, "meterFraction", 1, |args| json!(meter_fraction(args[0].as_f64().unwrap())));
    compare(&cases, "originDisplayName", 1, |args| json!(origin_display_name(read(&args[0]))));
    assert_eq!([f64::NAN, f64::INFINITY, f64::NEG_INFINITY].map(meter_fraction), [0.0; 3]);
}

#[test]
fn 생성_ui_의_흘러오는_인자와_미리보기() {
    let cases = golden("generated-ui");
    compare(&cases, "partialObjectFields", 1, |args| json!(partial_object_fields(text(&args[0])).iter().collect::<Vec<_>>()));
    compare(&cases, "content", 1, |args| {
        let mut call = args[0].clone();
        call["toolUseID"] = json!("t");
        call["name"] = json!(genui_qualified_name(GENERATED_UI_TOOL));
        value(generated_ui_content(&read(&call)))
    });
    compare(&cases, "previews", 2, |args| json!([preview_body(text(&args[0])), preview_styles(text(&args[0]))]));
}

#[test]
fn 생성_ui_의_호출_검증() {
    let cases = golden("generated-ui-calls");
    compare(&cases, "clampFrameHeight", 1, |args| json!(clamp_frame_height(&args[0])));
    compare(&cases, "generatedTable", 1, |args| match generated_table(&args[0]) {
        Ok(table) => json!({ "table": table }),
        Err(error) => json!({ "error": error }),
    });
    compare(&cases, "sendPromptText", 1, |args| json!(send_prompt_text(&args[0])));
    compare(&cases, "openLinkURL", 1, |args| json!(open_link_url(&args[0])));
    compare(&cases, "names", 2, |args| json!([genui_tool_name(text(&args[0])), genui_qualified_name(text(&args[0]))]));
    compare(&cases, "allowed", 1, |_| json!(GENUI_ALLOWED_TOOLS));
}

#[test]
fn 슬래시_명령() {
    let cases = golden("command-catalog");
    let entries = |commands: &Value| {
        let mut status = new_live_session_status();
        status.commands = read(commands);
        CommandCatalog::entries(&status)
    };
    compare(&cases, "entries", 1, |args| value(entries(&args[0])));
    compare(&cases, "native", 1, |args| value(CommandCatalog::native(text(&args[0]))));
    let all = entries(&cases["entries"][1][0]);
    let none = entries(&json!([]));
    compare(&cases, "completions", 1, |args| {
        let matches = CommandCatalog::completions(text(&args[0]), &all);
        json!(matches.iter().map(|found| json!([found.entry.name, found.alias])).collect::<Vec<_>>())
    });
    compare(&cases, "unknown", 3, |args| {
        let draft = text(&args[0]);
        json!([CommandCatalog::command_name(draft), CommandCatalog::unknown(draft, &all), CommandCatalog::unknown(draft, &none)])
    });
}
