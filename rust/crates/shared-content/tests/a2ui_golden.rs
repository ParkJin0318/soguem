mod common;

use common::*;
use serde_json::{Value, json};
use shared_content::*;

fn catalog() -> A2UICatalog {
    A2UICatalog { id: "test/1".to_owned(), components: BASIC_COMPONENTS.clone(), check: None }
}

fn maybe(value: Option<&Value>) -> Value {
    value.into_iter().cloned().collect()
}

fn surface(value: &Value) -> A2UISurface {
    serde_json::from_value(value.clone()).unwrap()
}

#[test]
fn a2ui_matches_the_original() {
    let cases = golden("a2ui");
    compare(&cases, "pointerTokens", |a| json!(pointer_tokens(text(&a[0]))));
    compare(&cases, "pointerFrom", |a| json!(pointer_from(&a[0].as_array().unwrap().iter().map(text).collect::<Vec<_>>())));
    compare(&cases, "readPointer", |a| maybe(read_pointer(&a[0], text(&a[1]))));
    compare(&cases, "writePointer", |a| write_pointer(&a[0], text(&a[1]), Some(a[2][0].clone())));
    compare(&cases, "removePointer", |a| write_pointer(&a[0], text(&a[1]), None));
    compare(&cases, "parsePartialJSON", |a| maybe(parse_partial_json(text(&a[0])).as_ref()));
    compare(&cases, "validateRender", |a| {
        let raw = a[0].as_array().cloned().unwrap_or_default();
        let result = validate_render(&catalog(), &A2UISurfaces::new(), &raw);
        json!([result.surfaces, result.errors, result.touched, result.deleted])
    });
    compare(&cases, "catalogReference", |_| json!(catalog_reference(&catalog())));
    compare(&cases, "buildAction", |a| json!(build_action(&catalog(), &surface(&a[0]), text(&a[1]), &a[2], text(&a[3]))));
    compare(&cases, "readDynamic", |a| maybe(read_dynamic(a[0].get(0), &json!({ "x": 7 }))));
    compare(&cases, "boundPath", |a| json!(bound_path(&serde_json::from_value(a[0].clone()).unwrap())));
    compare(&cases, "surfaceProblems", |a| json!(surface_problems(&surface(&a[0]))));
    compare(&cases, "reachable", |a| json!(reachable_components(&surface(&a[0])).iter().map(|component| &component.id).collect::<Vec<_>>()));
    compare(&cases, "childIDs", |a| json!(child_ids(&serde_json::from_value(a[0].clone()).unwrap())));
    compare(&cases, "action", |a| json!(a2ui_action_schema().accepts(&a[0])));
    compare(&cases, "partialApply", |a| json!([preview_messages(text(&a[0])), preview_surfaces(&A2UISurfaces::new(), text(&a[0]))]));
}
