mod support;

use std::collections::HashSet;

use serde_json::{Value, json};
use shared_content::{A2UISurface, A2UISurfaces, catalog_reference, validate_render};
use shared_protocol::{
    ChecklistPlace, IntegrationSettings, ONBOARDING_CATALOG_ID, ONBOARDING_PATH_FIELDS, ONBOARDING_SECRET_FIELDS, OnboardingChatItem, OnboardingChecklistRow,
    SUGGESTED_MODULES, chat_steps, checklist_count, draft_checklist, missing_readiness, module_ids, new_integration_settings, onboarding_action,
    onboarding_catalog, redact_secrets, remaining_lines, surface_commits,
};
use support::{compare, golden, read, text, wire};

struct Place(HashSet<String>);

impl ChecklistPlace for Place {
    fn exists(&self, path: &str) -> bool {
        !self.0.contains(path)
    }

    fn vault(&self, settings: &IntegrationSettings) -> String {
        match jskit::text::trim(&settings.vault_path) {
            "" => format!("{}/llm-wiki", settings.soguem_repo_path),
            written => written.to_owned(),
        }
    }
}

fn check(name: &str, call: impl Fn(&[Value]) -> Value) {
    compare(&golden("onboarding"), name, call);
}

#[test]
fn 처음_고르는_모듈과_칸_이름이_같다() {
    check("suggested", |_| wire(&SUGGESTED_MODULES));
    check("ids", |args| {
        assert_eq!(args, [json!(ONBOARDING_CATALOG_ID), wire(&ONBOARDING_PATH_FIELDS)]);
        wire(&ONBOARDING_SECRET_FIELDS)
    });
}

#[test]
fn 카탈로그의_설명과_부품_검사가_같다() {
    let catalog = onboarding_catalog();
    check("reference", |_| catalog_reference(&catalog).into());
    check("render", |args| wire(&validate_render(&catalog, &A2UISurfaces::new(), args[0].as_array().unwrap()).errors));
    check("check", |args| wire(&catalog.check.as_ref().unwrap()(&read::<A2UISurface>(&args[0]))));
}

#[test]
fn 칸_목록과_남은_것이_같다() {
    check("draft", |args| wire(&draft_checklist(&new_integration_settings(read(&args[0])), &Place(read(&args[1])))));
    check("remaining", |args| wire(&remaining_lines(&read::<Vec<OnboardingChecklistRow>>(&args[0]), &read::<Vec<_>>(&args[1]))));
    check("counts", |args| {
        let count = checklist_count(&read::<Vec<OnboardingChecklistRow>>(&args[0]));
        json!({ "filled": count.filled, "fields": count.fields })
    });
    check("readiness", |args| wire(&missing_readiness(&read::<Vec<_>>(&args[0]))));
}

#[test]
fn 대화의_단계가_같다() {
    check("steps", |args| wire(&chat_steps(&read::<Vec<OnboardingChatItem>>(&args[0]))));
}

#[test]
fn 화면에_적은_값과_가린_비밀과_보내는_사건이_같다() {
    let catalog = onboarding_catalog();
    check("commits", |args| {
        let commits = surface_commits(&read(&args[0]), &args[1]);
        commits.iter().map(|commit| json!({ "field": commit.field, "value": commit.value, "secret": commit.secret })).collect::<Vec<_>>().into()
    });
    check("redacted", |args| redact_secrets(&read(&args[0]), &args[1]));
    check("action", |args| wire(&onboarding_action(&catalog, &read(&args[0]), text(&args[1]), &args[2], text(&args[3]))));
    check("modules", |args| wire(&module_ids(&args[0])));
}
