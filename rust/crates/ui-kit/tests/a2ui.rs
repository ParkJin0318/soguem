mod support;

use serde_json::{Value, json};
use shared_content::{A2UICatalog, A2UIComponent, A2UISurface, A2UISurfaces, BASIC_COMPONENTS, preview_surfaces, validate_render};
use support::{canonical, drawn};
use ui_base::prelude::*;
use ui_kit::genui::a2ui::{A2UISurfaceView, BASIC_RENDERERS};

fn messages() -> Vec<Value> {
    let list = json!([
        { "createSurface": { "surfaceId": "work", "catalogId": "test/1" } },
        { "updateDataModel": { "surfaceId": "work", "path": "/work", "value": ["review"] } },
        {
            "updateComponents": {
                "surfaceId": "work", "components": [
                    { "id": "root", "component": "Column", "children": ["q", "pick", "row"] },
                    { "id": "q", "component": "Text", "text": "주로 **어떤 일**을 하십니까?" },
                    {
                        "id": "pick", "component": "ChoicePicker", "selection": "multiple", "value": { "path": "/work" },
                        "options": [{ "value": "review", "label": "코드·PR 리뷰" }, { "value": "meeting", "label": "회의 정리", "description": "녹음·전사·요약" }],
                    },
                    { "id": "row", "component": "Row", "children": ["next"] },
                    { "id": "next", "component": "Button", "label": "다음", "variant": "primary", "action": { "event": { "name": "answer" } } },
                ],
            },
        },
    ]);
    list.as_array().cloned().unwrap()
}

fn surface() -> A2UISurface {
    let catalog = A2UICatalog { id: "test/1".to_owned(), components: BASIC_COMPONENTS.clone(), check: None };
    let checked = validate_render(&catalog, &A2UISurfaces::default(), &messages());
    assert_eq!(checked.errors, Vec::<String>::new());
    checked.surfaces["work"].clone()
}

fn render(surface: A2UISurface, locked: bool, streaming: bool) -> String {
    drawn(move || rsx! { A2UISurfaceView { surface: surface.clone(), registry: &BASIC_RENDERERS, locked, streaming } })
}

fn tags(html: &str, pattern: &str) -> Vec<String> {
    fancy_regex::Regex::new(pattern).unwrap().find_iter(html).map(|found| found.unwrap().as_str().to_owned()).collect()
}

#[test]
fn 부품을_뿌리부터_그리고_데이터_모델의_값을_보인다() {
    let html = canonical(&render(surface(), false, false));
    assert!(html.contains("<strong>어떤 일</strong>"), "{html}");
    let inputs = tags(&html, r#"<input[^>]*type="checkbox"[^>]*>"#);
    assert_eq!(inputs.iter().map(|input| input.contains(r#"checked="""#)).collect::<Vec<_>>(), [true, false], "{html}");
    for text in ["코드·PR 리뷰", "회의 정리", "녹음·전사·요약", "다음"] {
        assert!(html.contains(text), "{html}");
    }
}

#[test]
fn 잠긴_자리는_누를_수_없다() {
    let html = canonical(&render(surface(), true, false));
    assert!(html.contains("data-locked"));
    assert!(tags(&html, r#"<(?:input|button)[^>]*(?:\sdisabled=""|aria-disabled="true")"#).len() >= 3, "{html}");
}

#[test]
fn 흘러오는_동안_덜_온_자식은_빈_자리로_선다() {
    let text = json!({ "messages": messages() }).to_string();
    let partial = preview_surfaces(&A2UISurfaces::default(), &text[..text.rfind(r#""pick""#).unwrap() - 6]);
    let html = render(partial[0].clone(), false, true);
    assert!(html.contains("어떤 일"), "{html}");
    assert!(html.contains("a2ui-pending"), "{html}");
}

#[test]
fn 표에_없는_부품은_이름만_보인다() {
    let mut value = surface();
    let mystery = A2UIComponent { id: "root".to_owned(), component: "Mystery".to_owned(), props: serde_json::Map::new() };
    value.components.insert("root".to_owned(), mystery);
    assert!(render(value, false, false).contains("Mystery"));
}

#[test]
fn 제_자신을_품은_부품은_한_번만_그린다() {
    let mut value = surface();
    let looped = json!({ "id": "row", "component": "Row", "children": ["root", "next"] });
    value.components.insert("row".to_owned(), serde_json::from_value(looped).unwrap());
    let html = render(value, false, true);
    assert_eq!(html.matches("a2ui-column").count(), 1, "{html}");
    assert!(html.contains("다음"));
}
