use serde_json::{Value, json};
use shared_content::*;

fn basic() -> A2UICatalog {
    A2UICatalog { id: "test/1".to_owned(), components: BASIC_COMPONENTS.clone(), check: None }
}

fn question(catalog_id: &str) -> Vec<Value> {
    vec![
        json!({ "createSurface": { "surfaceId": "work", "catalogId": catalog_id } }),
        json!({ "updateDataModel": { "surfaceId": "work", "path": "/work", "value": ["review"] } }),
        json!({ "updateComponents": { "surfaceId": "work", "components": [
            { "id": "root", "component": "Column", "children": ["q", "pick", "next"] },
            { "id": "q", "component": "Text", "text": "주로 어떤 일을 하십니까?" },
            {
                "id": "pick", "component": "ChoicePicker", "selection": "multiple", "value": { "path": "/work" },
                "options": [{ "value": "review", "label": "코드·PR 리뷰" }, { "value": "meeting", "label": "회의 정리" }],
            },
            { "id": "next", "component": "Button", "label": "다음", "action": { "event": { "name": "answer", "context": { "work": { "path": "/work" } } } } },
        ] } }),
    ]
}

fn messages(raw: Vec<Value>) -> Vec<A2UIServerMessage> {
    raw.into_iter().map(|message| serde_json::from_value(message).unwrap()).collect()
}

fn none() -> A2UISurfaces {
    A2UISurfaces::new()
}

#[test]
fn 토큰과_이스케이프() {
    assert_eq!(pointer_tokens("/"), Some(vec![]));
    assert_eq!(pointer_tokens("/a~1b/c~0d"), Some(vec!["a/b".to_owned(), "c~d".to_owned()]));
    assert_eq!(pointer_tokens("a"), None);
    assert_eq!(pointer_from(&["a/b", "c~d"]), "/a~1b/c~0d");
}

#[test]
fn 읽기_쓰기는_새_값을_짓는다() {
    let root = json!({ "a": { "list": [1, 2] } });
    assert_eq!(read_pointer(&root, "/a/list/1"), Some(&json!(2)));
    let next = write_pointer(&root, "/a/list/1", Some(json!(9)));
    assert_eq!(read_pointer(&next, "/a/list/1"), Some(&json!(9)));
    assert_eq!(root["a"]["list"][1], 2);
    assert_eq!(write_pointer(&json!({}), "/x/y", Some(json!("v"))), json!({ "x": { "y": "v" } }));
    assert_eq!(write_pointer(&json!({ "x": 1, "y": 2 }), "/x", None), json!({ "y": 2 }));
    assert_eq!(write_pointer(&json!({ "list": [1] }), "/list/-", Some(json!(2))), json!({ "list": [1, 2] }));
}

#[test]
fn 열린_문자열과_괄호를_닫는다() {
    assert_eq!(parse_partial_json("{\"messages\":[{\"a\":\"안녕"), Some(json!({ "messages": [{ "a": "안녕" }] })));
}

#[test]
fn 덜_온_열쇠_낱말은_버린다() {
    assert_eq!(parse_partial_json("{\"a\":1,\"b"), Some(json!({ "a": 1 })));
    assert_eq!(parse_partial_json("{\"a\":1,\"b\":tru"), Some(json!({ "a": 1 })));
    assert_eq!(parse_partial_json("{\"a\":[1,2,"), Some(json!({ "a": [1, 2] })));
    assert_eq!(parse_partial_json("{\"a\":\"x\\"), Some(json!({ "a": "x" })));
}

#[test]
fn 읽을_것이_없으면_없다() {
    assert_eq!(parse_partial_json(""), None);
}

#[test]
fn 메시지를_차례로_먹인다() {
    let applied = apply_messages(&none(), &messages(question("test/1")), false);
    assert_eq!(applied.errors, [""; 0]);
    let surface = &applied.surfaces["work"];
    assert_eq!(surface.data_model, json!({ "work": ["review"] }));
    let ids: Vec<&str> = reachable_components(surface).iter().map(|component| component.id.as_str()).collect();
    assert_eq!(ids, ["root", "q", "pick", "next"]);
    assert_eq!(surface_problems(surface), [""; 0]);
}

#[test]
fn 있는_자리를_다시_열거나_없는_자리를_고치면_오류다() {
    let first = apply_messages(&none(), &messages(question("test/1")), false);
    let again = messages(vec![json!({ "createSurface": { "surfaceId": "work", "catalogId": "test/1" } })]);
    assert!(apply_messages(&first.surfaces, &again, false).errors[0].contains("이미 있습니다"));
    let gone = messages(vec![json!({ "updateDataModel": { "surfaceId": "x", "value": 1 } })]);
    assert!(apply_messages(&none(), &gone, false).errors[0].contains("없습니다"));
}

#[test]
fn 뿌리_자식_고리를_본다() {
    let applied = apply_messages(
        &none(),
        &messages(vec![
            json!({ "createSurface": { "surfaceId": "s", "catalogId": "test/1" } }),
            json!({ "updateComponents": { "surfaceId": "s", "components": [
                { "id": "root", "component": "Column", "children": ["a", "ghost"] },
                { "id": "a", "component": "Column", "children": ["root"] },
            ] } }),
        ]),
        false,
    );
    let problems = surface_problems(&applied.surfaces["s"]);
    assert!(problems.iter().any(|problem| problem.contains("ghost")));
    assert!(problems.iter().any(|problem| problem.contains("고리")));
}

#[test]
fn 맞는_화면은_받는다() {
    let result = validate_render(&basic(), &none(), &question("test/1"));
    assert_eq!(result.errors, [""; 0]);
    assert_eq!(result.touched, ["work"]);
}

#[test]
fn 모르는_부품_카탈로그_속성은_고칠_말을_돌려준다() {
    assert!(validate_render(&basic(), &none(), &question("other/1")).errors[0].contains("catalogId 는 \"test/1\""));
    let mut bad = question("test/1");
    bad[2]["updateComponents"]["components"].as_array_mut().unwrap().push(json!({ "id": "x", "component": "Slider" }));
    assert!(validate_render(&basic(), &none(), &bad).errors.join("\n").contains("카탈로그에 없는 부품"));
    let missing = [
        json!({ "createSurface": { "surfaceId": "s", "catalogId": "test/1" } }),
        json!({ "updateComponents": { "surfaceId": "s", "components": [{ "id": "root", "component": "Text" }] } }),
    ];
    assert!(validate_render(&basic(), &none(), &missing).errors.join("\n").contains("부품 root(Text).text"));
    assert!(validate_render(&basic(), &none(), &[]).errors[0].contains("하나 이상"));
}

#[test]
fn 실패하면_받은_화면을_바꾸지_않는다() {
    let before = validate_render(&basic(), &none(), &question("test/1")).surfaces;
    let result =
        validate_render(&basic(), &before, &[json!({ "updateComponents": { "surfaceId": "work", "components": [{ "id": "root", "component": "Nope" }] } })]);
    assert!(!result.errors.is_empty());
    assert_eq!(result.surfaces["work"].components["root"].component, "Column");
}

#[test]
fn 안내는_부품마다_한_줄이다() {
    assert_eq!(catalog_reference(&basic()).split('\n').count(), BASIC_COMPONENTS.len());
}

#[test]
fn 단추의_맥락은_지금_값으로_풀린다() {
    let result = validate_render(&basic(), &none(), &question("test/1"));
    let surface = &result.surfaces["work"];
    let action = build_action(&basic(), surface, "next", &json!({ "work": ["review", "meeting"] }), "2026-11-10T00:00:00Z");
    assert_eq!(
        serde_json::to_value(action).unwrap(),
        json!({
            "name": "answer", "surfaceId": "work", "sourceComponentId": "next", "timestamp": "2026-11-10T00:00:00Z", "context": { "work": ["review", "meeting"] },
        })
    );
    assert_eq!(build_action(&basic(), surface, "q", &json!({}), "t"), None);
}

#[test]
fn 온_데까지의_화면을_그린다() {
    let text = json!({ "messages": question("test/1") }).to_string();
    let cut = &text[..text.rfind("\"pick\"").unwrap() + 4];
    let kinds: Vec<&str> = preview_messages(cut).iter().map(message_kind).collect();
    assert_eq!(kinds, ["createSurface", "updateDataModel", "updateComponents"]);
    let surfaces = preview_surfaces(&none(), cut);
    assert_eq!(surfaces[0].components.keys().collect::<Vec<_>>(), ["root", "q"]);
}
