use serde_json::{Value, json};
use shared_content::{A2UISurfaces, validate_render};
use shared_protocol::{ONBOARDING_CATALOG_ID, onboarding_action, onboarding_catalog, redact_secrets, surface_commits};

const REDACTED: &str = "(적혀 있음 — 값은 보이지 않습니다)";

fn modules(value: Value, reasons: Value) -> Vec<Value> {
    let context = json!({ "modules": { "path": "/modules" }, "ics": { "path": "/ics" } });
    vec![
        json!({ "createSurface": { "surfaceId": "m", "catalogId": ONBOARDING_CATALOG_ID } }),
        json!({ "updateDataModel": { "surfaceId": "m", "path": "/modules", "value": value } }),
        json!({ "updateComponents": { "surfaceId": "m", "components": [
            { "id": "root", "component": "Column", "children": ["picker", "secret", "next"] },
            { "id": "picker", "component": "ModulePicker", "value": { "path": "/modules" }, "reasons": reasons },
            { "id": "secret", "component": "SecretField", "field": "calendarICSURL", "value": { "path": "/ics" } },
            { "id": "next", "component": "Button", "label": "다음", "action": { "event": { "name": "done", "context": context } } },
        ] } }),
    ]
}

fn errors(messages: &[Value]) -> String {
    validate_render(&onboarding_catalog(), &A2UISurfaces::new(), messages).errors.join("\n")
}

fn filled(ics: &str) -> Vec<Value> {
    let mut messages = modules(json!(["sessions"]), json!({}));
    messages.insert(1, json!({ "updateDataModel": { "surfaceId": "m", "path": "/ics", "value": ics } }));
    messages
}

#[test]
fn 모르는_모듈은_거절한다() {
    let found = |value, reasons| errors(&modules(value, reasons));
    let unknown = [
        ("slack", found(json!(["sessions", "slack"]), json!({}))),
        ("nope", found(json!(["sessions"]), json!({ "nope": "x" }))),
        ("pr", found(json!(["sessions", "pr"]), json!({}))),
    ];
    for (name, errors) in unknown {
        assert!(errors.contains(&format!("모르는 모듈 {name}")), "{errors}");
    }
    assert_eq!(found(json!(["sessions", "git"]), json!({ "git": "git 이 있습니다" })), "");
}

#[test]
fn 미리_채운_비밀_칸을_거절한다() {
    let prefilled = errors(&filled("https://x"));
    assert!(prefilled.contains("비밀 칸은 미리 채우지 않습니다"), "{prefilled}");
    assert_eq!(errors(&filled("")), "");
}

#[test]
fn 입력이_있으면_단추가_있어야_한다() {
    let found = errors(&[
        json!({ "createSurface": { "surfaceId": "t", "catalogId": ONBOARDING_CATALOG_ID } }),
        json!({ "updateComponents": { "surfaceId": "t", "components": [{ "id": "root", "component": "ThemePicker", "value": { "path": "/theme" } }] } }),
    ]);
    assert!(found.contains("Button 이 있어야 합니다"), "{found}");
}

#[test]
fn 단추를_누르면_묶인_값이_초안으로_비밀은_가려서_에이전트로_간다() {
    let catalog = onboarding_catalog();
    let mut surfaces = validate_render(&catalog, &A2UISurfaces::new(), &modules(json!(["sessions"]), json!({}))).surfaces;
    let surface = surfaces.swap_remove("m").unwrap();
    let data = json!({ "modules": ["sessions", "git"], "ics": "https://calendar.example/private-key/basic.ics" });
    let commits = surface_commits(&surface, &data);
    assert_eq!(
        commits.iter().map(|commit| json!([commit.field, commit.value, commit.secret])).collect::<Vec<_>>(),
        [json!(["modules", ["sessions", "git"], false]), json!(["calendarICSURL", data["ics"], true])]
    );
    assert_eq!(redact_secrets(&surface, &data)["ics"], REDACTED);
    let action = serde_json::to_value(onboarding_action(&catalog, &surface, "next", &data, "t").unwrap()).unwrap();
    assert_eq!(action["context"], json!({ "modules": ["sessions", "git"], "ics": REDACTED }));
    assert!(!action.to_string().contains("private-key"));
}
