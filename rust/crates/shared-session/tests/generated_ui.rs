mod support;

use std::rc::Rc;

use indexmap::IndexSet;
use serde_json::{Value, json};
use shared_session::*;
use support::*;

fn call(name: &str, input: Value) -> ToolCall {
    ToolCall { input, state: ToolCallState::Succeeded, ..new_tool_call(format!("id-{name}"), name) }
}

fn string(value: &str, complete: bool) -> Option<PartialField> {
    Some(PartialField::String { value: value.to_owned(), complete })
}

fn number(value: f64, complete: bool) -> Option<PartialField> {
    Some(PartialField::Number { value, complete })
}

fn array(items: &[&str], complete: bool) -> Option<PartialField> {
    Some(PartialField::Array { items: items.iter().map(|item| (*item).to_owned()).collect(), complete })
}

fn field(text: &str, name: &str) -> Option<PartialField> {
    partial_object_fields(text).get(name).cloned()
}

#[test]
fn 닫히지_않은_문자열도_온_데까지_준다() {
    let text = r#"{"initialHeight": 320, "css": "body{color:red}", "html": "<div>안녕"#;
    assert_eq!(field(text, "initialHeight"), number(320.0, true));
    assert_eq!(field(text, "css"), string("body{color:red}", true));
    assert_eq!(field(text, "html"), string("<div>안녕", false));
}

#[test]
fn 끊긴_이스케이프는_다음_조각까지_값에_넣지_않는다() {
    assert_eq!(field(r#"{"html":"a\"#, "html"), string("a", false));
    assert_eq!(field(r#"{"html":"a\u00"#, "html"), string("a", false));
    assert_eq!(field(r#"{"html":"a\n\"b\u00e9"#, "html"), string("a\n\"bé", false));
}

#[test]
fn 짝을_못_만난_상위_대리_문자는_뺀다() {
    assert_eq!(field(r#"{"html":"x\ud83d"#, "html"), string("x", false));
    assert_eq!(field(r#"{"html":"x\ud83d\ude00""#, "html"), string("x😀", true));
}

#[test]
fn 문자열_배열은_닫힌_항목만_싣는다() {
    assert_eq!(field(r#"{"jsExpressions": ["init()", "draw(1)", "dra"#, "jsExpressions"), array(&["init()", "draw(1)"], false));
    assert_eq!(field(r#"{"a": ["x"], "b": 1}"#, "a"), array(&["x"], true));
}

#[test]
fn 구분자가_오기_전의_수는_끝난_것이_아니다() {
    assert_eq!(field(r#"{"initialHeight": 12"#, "initialHeight"), number(12.0, false));
    assert_eq!(field(r#"{"initialHeight": 120}"#, "initialHeight"), number(120.0, true));
}

#[test]
fn 모르는_모양의_값은_건너뛰고_뒤_필드를_읽는다() {
    let text = r#"{"extra": {"a": [1, {"b": "}"}]}, "flag": true, "css": "x"}"#;
    assert_eq!(field(text, "extra"), Some(PartialField::Other { complete: true }));
    assert_eq!(field(text, "css"), string("x", true));
}

#[test]
fn 오브젝트가_아니거나_비었으면_빈_표다() {
    assert_eq!(partial_object_fields("").len(), 0);
    assert_eq!(partial_object_fields("[1,2]").len(), 0);
    assert_eq!(partial_object_fields(r#"{"cs"#).len(), 0);
}

#[test]
fn 큰_문자열을_자르지_않는다() {
    let big = "x".repeat(200_000);
    assert_eq!(field(&format!(r#"{{"html":"{big}"#), "html"), string(&big, false));
}

fn composing(partial: &str) -> GeneratedUIContent {
    generated_ui_content(&ToolCall { state: ToolCallState::Composing, partial_input: partial.to_owned(), ..new_tool_call("id", "generateSandboxedUi") })
}

#[test]
fn 흘러오는_중에는_닫힌_필드와_열린_필드를_가른다() {
    let content = composing(r#"{"initialHeight": 480, "placeholderMessages": ["그리는 중"], "css": ".a{}", "html": "<p>가"#);
    contains(
        &content,
        json!({
            "initialHeight": 480, "placeholderMessages": ["그리는 중"], "css": ".a{}", "cssComplete": true,
            "html": "<p>가", "htmlComplete": false, "jsFunctionsComplete": false, "jsExpressionsComplete": false, "generating": true,
        }),
    );
}

#[test]
fn 뒤_필드가_시작됐으면_건너뛴_앞_필드는_닫힌_것으로_본다() {
    let content = composing(r#"{"html": "<p>a</p>", "jsExpressions": ["go()""#);
    assert!(content.css_complete);
    assert!(content.html_complete);
    assert!(content.js_functions_complete);
    assert_eq!(content.js_expressions, ["go()"]);
    assert!(!content.js_expressions_complete);
}

#[test]
fn 인자가_닫히면_입력을_그대로_읽는다() {
    let input = json!({ "initialHeight": 99999, "css": "a{}", "html": "<b>x</b>", "jsFunctions": "function f(){}", "jsExpressions": ["f()", 3] });
    let content = generated_ui_content(&ToolCall { state: ToolCallState::Running, ..call("generateSandboxedUi", input) });
    assert_eq!(
        serde_json::to_value(content).unwrap(),
        json!({
            "initialHeight": 4000, "placeholderMessages": [], "css": "a{}", "cssComplete": true, "html": "<b>x</b>", "htmlComplete": true,
            "jsFunctions": "function f(){}", "jsFunctionsComplete": true, "jsExpressions": ["f()"], "jsExpressionsComplete": true, "generating": false,
        })
    );
}

#[test]
fn 높이는_50에서_4000_으로_자르고_수가_아니면_버린다() {
    assert_eq!(clamp_frame_height(&json!(10)), Some(50));
    assert_eq!(clamp_frame_height(&json!(123.2)), Some(124));
    assert_eq!(clamp_frame_height(&json!(1e9)), Some(4000));
    assert_eq!(clamp_frame_height(&json!(f64::NAN)), None);
    assert_eq!(clamp_frame_height(&json!("300")), None);
}

#[test]
fn 쓰다_만_태그와_엔티티를_뺀다() {
    assert_eq!(preview_body("<p>a</p><div cla"), "<p>a</p>");
    assert_eq!(preview_body("<p>a &am"), "<p>a ");
}

#[test]
fn 스타일과_스크립트와_머리는_닫혔든_아니든_뺀다() {
    assert_eq!(preview_body("<style>a{}</style><p>x</p><script>alert(1)</script>"), "<p>x</p>");
    assert_eq!(preview_body("<p>x</p><script>var a = 1; "), "<p>x</p>");
    assert_eq!(preview_body("<head><title>t</title></head><p>y</p>"), "<p>y</p>");
}

#[test]
fn 본문이_있으면_그_안만_남긴다() {
    assert_eq!(preview_body("<html><body class='x'><p>z</p></body></html>"), "<p>z</p>");
}

#[test]
fn 닫힌_스타일_블록만_머리로_뽑는다() {
    assert_eq!(preview_styles("<style>a{}</style><p/><style>b{"), "<style>a{}</style>");
}

fn table(patch: Value) -> GeneratedTableResult {
    korean();
    let mut input = json!({ "title": "요금제", "columns": ["이름", "가격"], "rows": [["기본", 10], ["프로", "30"]], "source": "예시 값" });
    for (key, value) in patch.as_object().unwrap() {
        input[key] = value.clone();
    }
    generated_table(&input)
}

#[test]
fn 칸을_글자로_바꿔_돌려준다() {
    assert_eq!(
        serde_json::to_value(table(json!({})).unwrap()).unwrap(),
        json!({ "title": "요금제", "columns": ["이름", "가격"], "rows": [["기본", "10"], ["프로", "30"]], "source": "예시 값" })
    );
}

#[test]
fn 출처가_없으면_거절한다() {
    assert!(table(json!({ "source": "  " })).is_err());
}

#[test]
fn 행의_칸_수가_열_수와_다르면_거절한다() {
    assert!(table(json!({ "rows": [["기본"]] })).unwrap_err().contains("rows[0]"));
}

#[test]
fn 열둘을_넘는_열과_이백을_넘는_행은_거절한다() {
    let columns: Vec<String> = (0..13).map(|index| format!("c{index}")).collect();
    assert!(table(json!({ "columns": columns, "rows": [] })).is_err());
    assert!(table(json!({ "rows": vec![["a", "b"]; 201] })).is_err());
}

#[test]
fn 칸에_오브젝트가_오면_거절한다() {
    assert!(table(json!({ "rows": [["a", { "html": "<b>" }]] })).is_err());
}

#[test]
fn 프롬프트_보내기는_공백을_떼고_4000자까지만_받는다() {
    assert_eq!(send_prompt_text(&json!({ "text": "  다음 단계  " })).as_deref(), Some("다음 단계"));
    assert_eq!(send_prompt_text(&json!({ "text": "   " })), None);
    assert_eq!(send_prompt_text(&json!({ "text": "x".repeat(4001) })), None);
    assert_eq!(send_prompt_text(&json!({ "text": 3 })), None);
    assert_eq!(send_prompt_text(None), None);
}

#[test]
fn 링크_열기는_https_만_받는다() {
    let open = |url: &str| open_link_url(&json!({ "url": url }));
    assert_eq!(open("https://www.usgs.gov/a?b=1").as_deref(), Some("https://www.usgs.gov/a?b=1"));
    assert_eq!(open("http://example.com"), None);
    assert_eq!(open("javascript:alert(1)"), None);
    assert_eq!(open("file:///etc/passwd"), None);
    assert_eq!(open("not a url"), None);
}

#[test]
fn 생성_화면_도구는_이름으로_가른다() {
    korean();
    assert_eq!(genui_tool_name("mcp__genui__render_table").as_deref(), Some("render_table"));
    assert_eq!(genui_tool_name("mcp__soguem__mark_stage"), None);
    assert_eq!(genui_qualified_name("generateSandboxedUi"), "mcp__genui__generateSandboxedUi");
    let body = |name: &str| ToolCatalog::display(&call(name, json!({}))).body;
    assert_eq!(body("mcp__genui__generateSandboxedUi"), ToolDisplayBody::GeneratedUi);
    contains(&ToolCatalog::display(&call("mcp__genui__render_table", json!({ "title": "요금제" }))), json!({ "body": "table", "target": "요금제" }));
    assert_eq!(body("mcp__genui__get_trip_stop_images"), ToolDisplayBody::Generic);
    assert_eq!(body("mcp__other__generateSandboxedUi"), ToolDisplayBody::Generic);
}

#[test]
fn 답의_본문은_도구_묶음에_접히지_않는다() {
    korean();
    let item = |id: &str, call: ToolCall| Rc::new(new_conversation_item(id, ConversationContent::Tool { call: Rc::new(call) }));
    let items = [
        item("1", call("Read", json!({ "file_path": "/a.ts" }))),
        item("2", call("Grep", json!({ "pattern": "x" }))),
        item("3", call("mcp__genui__generateSandboxedUi", json!({}))),
        item("4", call("Read", json!({ "file_path": "/b.ts" }))),
    ];
    let rows = serde_json::to_value(TranscriptLayout::rows(&items, &IndexSet::new(), false)).unwrap();
    contains(&rows, json!([{ "kind": "toolGroup" }, { "kind": "item", "item": { "id": "3" } }, { "kind": "item" }]));
}
