mod support;

use std::path::{Path, PathBuf};
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use serde_json::{Value, json};
use shared_session::*;
use support::*;

fn golden_folder() -> PathBuf {
    std::env::var_os("GOLDEN_DIR").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden"), PathBuf::from)
}

fn golden(name: &str) -> Value {
    korean();
    let path = golden_folder().join(format!("{name}.json"));
    let cases: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    if let Some(zone) = cases.get("zone") {
        unsafe { std::env::set_var("TZ", zone[0][0].as_str().unwrap()) };
    }
    cases
}

fn compare(cases: &Value, name: &str, outputs: usize, call: impl Fn(&[Value]) -> Value) {
    let cases = cases[name].as_array().unwrap_or_else(|| panic!("{name} 사례가 없다"));
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let case = case.as_array().unwrap();
            let (arguments, expected) = case.split_at(case.len() - outputs);
            let found = call(arguments);
            let expected = Value::from(expected);
            (!jskit::json::equals(&found, &expected)).then(|| format!("{}\n  나온 값 {found}\n  바른 값 {expected}", Value::from(arguments)))
        })
        .collect();
    assert!(!cases.is_empty());
    assert!(wrong.is_empty(), "{name}: {}개 가운데 {}개가 다르다\n{}", cases.len(), wrong.len(), wrong.iter().take(5).cloned().collect::<Vec<_>>().join("\n"));
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn size(value: &Value) -> usize {
    value.as_u64().unwrap() as usize
}

fn maybe<T: serde::de::DeserializeOwned>(value: &Value) -> Option<T> {
    (!value.is_null()).then(|| read(value))
}

fn present(entries: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    Value::Object(entries.into_iter().filter(|(_, value)| !value.is_null()).map(|(key, value)| (key.to_owned(), value)).collect())
}

fn queued(text: &Value) -> QueuedMessage {
    new_queued_message(self::text(text))
}

#[test]
fn 터미널_글과_도구_표시가_원본과_같다() {
    let cases = golden("text");
    compare(&cases, "ansi", 2, |args| json!([Ansi::lines(text(&args[0])), Ansi::strip(text(&args[0]))]));
    compare(&cases, "output", 2, |args| {
        let (output, limit) = (text(&args[0]), size(&args[1]));
        json!([ToolPresentation::output(output, limit), (limit > 0).then(|| ToolPresentation::output_tail(output, limit))])
    });
    compare(&cases, "splitLines", 1, |args| json!([ToolPresentation::split_lines(text(&args[0]))]));
    compare(&cases, "title", 1, |args| json!([ToolPresentation::title(text(&args[0]))]));
    compare(&cases, "input", 5, |args| {
        let facts: Option<ToolInputFacts> = maybe(&args[1]);
        let (input, facts) = (&args[0], facts.as_ref());
        json!([
            ToolPresentation::summary("Tool", input, facts),
            ToolPresentation::one_line("Tool", input, facts),
            ToolPresentation::command(input, facts),
            ToolPresentation::file_path(input, facts),
            ToolPresentation::url(input, facts),
        ])
    });
    compare(&cases, "diff", 1, |args| {
        let diffs: Option<Vec<ToolDiff>> = maybe(&args[0]);
        json!([ToolPresentation::diff(diffs.as_deref(), size(&args[1]))])
    });
    compare(&cases, "bigDiff", 1, |args| {
        let lines = |count: &Value, tag: &str| (0..size(count)).map(|index| format!("{tag}{}", index % 7)).collect::<Vec<_>>().join("\n");
        let diff = ToolDiff { path: "a".to_owned(), old_text: Some(lines(&args[0], "a")), new_text: lines(&args[1], "b") };
        let kinds: String = ToolPresentation::diff(Some(&[diff]), 100_000).unwrap().iter().map(|line| &line.kind.as_str()[..1]).collect();
        json!([kinds])
    });
}

#[test]
fn 변경_사항이_원본과_같다() {
    let cases = golden("changes");
    compare(&cases, "sections", 1, |args| {
        let sections = SessionChangesParser::sections(text(&args[0]));
        json!([sections.iter().map(|section| json!([section.file, jskit::text::len(&section.raw)])).collect::<Vec<_>>()])
    });
    compare(&cases, "lines", 1, |args| json!([SessionChangesParser::lines(text(&args[0]), size(&args[1]))]));
    compare(&cases, "newFile", 1, |args| json!([SessionChangesParser::lines_of_new_file(text(&args[0]), size(&args[1]))]));
    compare(&cases, "unquote", 1, |args| json!([SessionChangesParser::unquote(text(&args[0]))]));
    compare(&cases, "sorted", 1, |args| {
        let sorted = SessionChangesParser::sorted(&read::<Vec<ChangedFile>>(&args[0]));
        json!([sorted.iter().map(|file| json!([file.path, file.added])).collect::<Vec<_>>()])
    });
    compare(&cases, "statusLabel", 1, |args| json!([SessionChangesParser::status_label(read(&args[0]))]));
    compare(&cases, "anchor", 2, |args| {
        let anchor = review_anchor(&read(&args[0]));
        json!([anchor, review_anchor_key(Some(anchor.side), anchor.line)])
    });
    compare(&cases, "comment", 2, |args| {
        let comment: ReviewComment = read(&args[0]);
        json!([review_where(&comment.path, comment.line, comment.side), review_anchor_key(comment.side, comment.line)])
    });
    compare(&cases, "review", 1, |args| json!([review_message(&read::<Vec<ReviewComment>>(&args[0]))]));
    compare(&cases, "scope", 1, |args| json!([is_changes_scope(text(&args[0]))]));
    compare(&cases, "tree", 1, |args| json!([file_tree(&read::<Vec<String>>(&args[0]))]));
}

#[test]
fn 도구_목록과_허락_요청이_원본과_같다() {
    let cases = golden("catalog");
    compare(&cases, "call", 1, |args| {
        let call: ToolCall = read(&args[0]);
        json!([present([
            ("display", json!(ToolCatalog::display(&call))),
            ("answer", json!(ToolCatalog::is_answer_body(&call))),
            ("stats", json!(ToolCatalog::diff_stats(&call))),
            ("lines", json!(ToolCatalog::diff_lines(&call).map(|lines| lines.len()))),
            ("edited", json!(ToolCatalog::edited_path(&call))),
            ("path", json!(ToolCatalog::call_path(&call))),
            ("line", json!(ToolCatalog::call_line(&call))),
        ])])
    });
    compare(&cases, "shell", 1, |args| json!([ToolCatalog::is_read_only_shell(text(&args[0]))]));
    compare(&cases, "request", 5, |args| {
        let request: PermissionRequest = read(&args[0]);
        let head = ToolCatalog::request_head(&request);
        let pending = new_permission_pending("r", request);
        let chosen = ["a", "d", "zz"].map(|id| choose(&pending, id));
        let (allowed, denied) = (allow(&pending), deny(&pending));
        let pending = PendingInteraction::Permission(pending);
        json!([head, allowed, denied, chosen, pending_tool_use_id(&pending)])
    });
}

#[test]
fn 붙임과_턴_상자와_입력_요청이_원본과_같다() {
    let cases = golden("inputs");
    compare(&cases, "mention", 4, |args| {
        let file: AttachedFile = read(&args[0]);
        let targets = [None, Some(""), Some("/"), Some("/a"), Some("/a/"), Some("/a/b"), Some("/a//")].map(|cwd| attached_file_target(&file, cwd));
        json!([file_mention(&file), attached_file_name(&file), attached_file_label(&file), targets])
    });
    compare(&cases, "compose", 1, |args| {
        json!([compose_attachments(text(&args[0]), &read::<Vec<AttachedFile>>(&args[1]), &read::<Vec<AttachedSnippet>>(&args[2]))])
    });
    compare(&cases, "split", 2, |args| {
        let split = split_attachments(text(&args[0]));
        json!([split, attached_summary(&split)])
    });
    compare(&cases, "queued", 1, |args| {
        let messages: Vec<QueuedMessage> = args[0].as_array().unwrap().iter().map(queued).collect();
        json!([merged_queued(&messages).text])
    });
    compare(&cases, "context", 1, |args| json!([split_turn_context(text(&args[0]))]));
    compare(&cases, "record", 1, |args| json!([shell_record_context(&read(&args[0]))]));
    compare(&cases, "plan", 3, |args| {
        let mut tasks: Vec<TaskEntry> = read(&args[0]);
        let result = match apply_plan_update(&mut tasks, &args[1]) {
            Ok(summary) => json!({ "ok": true, "summary": summary }),
            Err(error) => json!({ "ok": false, "error": error }),
        };
        let after = tasks.clone();
        complete_plan(&mut tasks);
        json!([result, after, tasks])
    });
    compare(&cases, "wrapUp", 1, |args| json!([wrap_up_content(&args[0])]));
    compare(&cases, "fields", 1, |args| {
        let mut elicitation = json!({ "message": "m", "mode": "form" });
        if !args[0].is_null() {
            elicitation["requestedSchema"] = args[0].clone();
        }
        let PendingInteraction::Elicitation { fields, .. } = new_elicitation_pending("r1", read(&elicitation)) else { unreachable!() };
        json!([fields])
    });
    compare(&cases, "form", 2, |args| {
        let fields: Vec<ElicitationField> = read(&args[0]);
        let content = match elicitation_content(&fields, &read::<IndexMap<String, FieldValue>>(&args[1])) {
            Ok(content) => json!({ "content": content }),
            Err(invalid) => json!({ "invalid": invalid }),
        };
        json!([content, fields.iter().map(field_initial_value).collect::<Vec<_>>()])
    });
    compare(&cases, "answer", 1, |args| json!([elicitation_answer(read(&args[0]), maybe(&args[1]))]));
    compare(&cases, "feedback", 1, |args| json!([denial_feedback_prompt(text(&args[0]))]));
    compare(&cases, "thread", 1, |args| json!([side_thread_question(&read::<Vec<SideExchange>>(&args[0]), text(&args[1]))]));
    compare(&cases, "side", 1, |args| json!([side_question_prompt(&read::<Vec<ConversationItem>>(&args[0]), text(&args[1]))]));
}

#[test]
fn 상태_글이_원본과_같다() {
    let cases = golden("status");
    compare(&cases, "status", 1, |args| {
        let status: LiveSessionStatus = read(&args[0]);
        let mut shown = present([
            ("window", json!(context_window_label(&status))),
            ("compact", json!(auto_compact_warning(&status))),
            ("limit", json!(rate_limit_warning(&status, 1_766_000_000_000))),
            ("cost", json!(cost_label(&status))),
            ("context", json!(context_label(&status))),
            ("models", json!(model_choices(&status))),
            ("efforts", json!(effort_choices(&status))),
            ("modes", json!(mode_choices(&status))),
            ("model", json!(model_label(&status))),
            ("levels", json!(effort_levels(&status))),
            ("effort", json!(effort_label(&status))),
            ("mode", json!(permission_mode_label(&status))),
            ("nextMode", json!(LiveSessionChoices::next_permission_mode(&status))),
        ]);
        if let Some(fraction) = context_fraction(&status) {
            shown["fraction"] = json!(jskit::Num(fraction));
        }
        json!([shown])
    });
    compare(&cases, "stats", 1, |args| {
        let count = |key: &str| args[0].get(key).and_then(Value::as_i64);
        json!([turn_stats_label(&TurnStats {
            duration_ms: count("durationMS"),
            input_tokens: count("inputTokens"),
            cached_read_tokens: count("cachedReadTokens"),
            output_tokens: count("outputTokens"),
        })])
    });
    compare(&cases, "duration", 1, |args| json!([DurationFormat::short(args[0].as_f64().unwrap())]));
    compare(&cases, "progress", 1, |args| json!([tool_progress_label(&read(&args[0]))]));
    compare(&cases, "modelLabel", 1, |args| json!([LiveSessionChoices::model_label(text(&args[0]))]));
    compare(&cases, "modelKey", 2, |args| {
        let parsed = parse_model_key(text(&args[0]));
        json!([parsed, parsed.as_ref().map(model_key)])
    });
    compare(&cases, "fileName", 1, |args| json!([export_file_name(text(&args[0]), args[1].as_i64().unwrap())]));
    compare(&cases, "continuation", 1, |args| json!([auto_continuation_display(text(&args[0]))]));
    compare(&cases, "taskStatus", 1, |args| json!([task_status(text(&args[0]))]));
    compare(&cases, "stored", 1, |args| {
        let model = new_conversation_model();
        for image in args[0].as_array().unwrap() {
            store_image(&model, text(&image[0]), StoredImage { media_type: "image/png".to_owned(), data: "A".repeat(size(&image[1])) });
        }
        json!([model.images.borrow().iter().map(|(id, image)| json!([id, image.data.len()])).collect::<Vec<_>>()])
    });

    let menu: Vec<Value> = SESSION_LIST_MENU
        .iter()
        .map(|group| json!([group.key, group.title(), group.options.iter().map(|option| json!([option.value, option.label()])).collect::<Vec<_>>()]))
        .collect();
    assert_eq!(cases["menu"], Value::from(menu));

    let texts = [
        UPDATE_PLAN_DESCRIPTION,
        WRAP_UP_DELIVERABLE,
        WRAP_UP_DESCRIPTION,
        TURN_SYSTEM_PROMPT,
        COMMIT_PROMPT,
        QUIT_CONTINUATION.prompt,
        SLEEP_CONTINUATION.prompt,
    ];
    assert_eq!(cases["texts"], json!(texts.map(|text| [text])));

    let limits = json!({
        "steps": TURN_LIMITS.steps,
        "recap": TURN_LIMITS.recap,
        "ask": TURN_LIMITS.ask,
        "actions": TURN_LIMITS.actions,
        "label": TURN_LIMITS.label,
        "message": TURN_LIMITS.message,
    });
    let names = json!([
        UPDATE_PLAN_FULL_NAME,
        WRAP_UP_FULL_NAME,
        limits,
        TURN_APP_ACTIONS,
        SESSION_GROUPINGS,
        SESSION_SORTS,
        SESSION_STATUS_FILTERS,
        SESSION_ROW_ACTIONS,
        SESSION_ROW_INDICATORS,
        DEFAULT_SESSION_LIST_VIEW,
    ]);
    assert_eq!(cases["names"][0], names);
}

#[test]
fn 대화_줄과_하위_에이전트_화면이_원본과_같다() {
    let cases = golden("layout");
    compare(&cases, "rows", 2, |args| {
        let items: Vec<Rc<ConversationItem>> = read(&args[0]);
        let expanded: IndexSet<String> = read(&args[1]);
        let rows = TranscriptLayout::rows(&items, &expanded, args[2] == true);
        let found = ["사용량", "창", "참고", "bash", "읽", "A.TS", "", " "]
            .map(|query| json!([query, TranscriptLayout::find_rows(&rows, query, false), TranscriptLayout::find_rows(&rows, query, true)]));
        json!([rows, found])
    });
    compare(&cases, "subagent", 1, |args| {
        let items: Vec<Rc<ConversationItem>> = read(&args[0]);
        let fetched: Option<Vec<Rc<ConversationItem>>> = maybe(&args[2]);
        let view = subagent_view(&items, "card", args[1] == true, fetched.as_deref());
        json!([view.map(|view| present([
            ("title", json!(view.title)),
            ("subtitle", json!(view.subtitle)),
            ("items", json!(view.items)),
            ("needsFetch", json!(view.needs_fetch)),
        ]))])
    });
}
