use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};
use jskit::text;
use serde_json::Value;
use shared_base::{MODULE_IDS, ModuleID, is_module_id};
use shared_content::genui::a2ui::{
    A2UIAction, A2UICatalog, A2UIComponent, A2UIComponentSpec, A2UISurface, BASIC_COMPONENTS, binding_prop, bound_path, build_action, dynamic_string_prop,
    read_pointer, write_pointer,
};
use zodlite::{enumeration, object, record, shape, string};

use crate::models::THEME_MODES;

pub const ONBOARDING_CATALOG_ID: &str = "soguem.onboarding/1";

jskit::string_enum! {
    pub enum OnboardingField {
        Modules = "modules",
        Theme = "theme",
        ClaudeExecutable = "claudeExecutable",
        AgyExecutable = "agyExecutable",
        VaultPath = "vaultPath",
        SoguemRepoPath = "soguemRepoPath",
        CalendarIcsUrl = "calendarICSURL",
    }
}

pub const ONBOARDING_PATH_FIELDS: &[OnboardingField] =
    &[OnboardingField::ClaudeExecutable, OnboardingField::AgyExecutable, OnboardingField::VaultPath, OnboardingField::SoguemRepoPath];
pub const ONBOARDING_SECRET_FIELDS: &[OnboardingField] = &[OnboardingField::CalendarIcsUrl];

fn joined<T: ToString>(names: &[T], separator: &str) -> String {
    names.iter().map(ToString::to_string).collect::<Vec<_>>().join(separator)
}

fn soguem_components() -> [(&'static str, A2UIComponentSpec); 6] {
    let labelled =
        |fields: &[OnboardingField]| object(shape! { "field": enumeration(fields), "value": binding_prop(), "label": dynamic_string_prop().optional() });
    [
        (
            "ModulePicker",
            A2UIComponentSpec::new(
                "{value:{path}, reasons?:{모듈id: 까닭}}",
                "켤 기능 고르기. 값은 모듈 id 배열이다. 목록·설명·함께 켜지는 기능은 앱이 그린다. 미리 켤 것은 updateDataModel 로 채우고 까닭을 reasons 에 한 줄씩",
                object(shape! { "value": binding_prop(), "reasons": record(string().max(80)).optional() }),
            ),
        ),
        (
            "PathField",
            A2UIComponentSpec::new(
                format!("{{field: {}, value:{{path}}, label?}}", joined(ONBOARDING_PATH_FIELDS, "|")),
                "폴더·실행 파일 경로. [선택…] 단추와 있는지 확인은 앱이 붙인다",
                labelled(ONBOARDING_PATH_FIELDS),
            ),
        ),
        (
            "SecretField",
            A2UIComponentSpec::new(
                format!("{{field: {}, value:{{path}}, label?}}", joined(ONBOARDING_SECRET_FIELDS, "|")),
                "비밀이 든 칸(캘린더 ICS 주소). 적은 값은 당신에게 오지 않고 적혔는지만 온다. 미리 채우지 않는다",
                labelled(ONBOARDING_SECRET_FIELDS),
            ),
        ),
        ("ReadinessList", A2UIComponentSpec::new("{}", "지금 초안의 준비 상태. 빠진 줄마다 앱이 [설치]·[터미널에서 실행]을 붙인다", object(shape! {}))),
        (
            "ThemePicker",
            A2UIComponentSpec::new(
                "{value:{path}}",
                format!("화면 모드({}). 값은 {{mode}}", joined(THEME_MODES, "|")),
                object(shape! { "value": binding_prop() }),
            ),
        ),
        (
            "StartCard",
            A2UIComponentSpec::new("{}", "마무리. 켤 탭·채운 값·빠진 것을 보이고 [시작]을 붙인다. 저장은 사람이 [시작]을 누를 때 앱이 한다", object(shape! {})),
        ),
    ]
}

const INPUTS: [&str; 7] = ["ChoicePicker", "TextField", "CheckBox", "ModulePicker", "PathField", "SecretField", "ThemePicker"];

pub fn committed_field(component: &A2UIComponent) -> Option<OnboardingField> {
    match component.component.as_str() {
        "ModulePicker" => Some(OnboardingField::Modules),
        "ThemePicker" => Some(OnboardingField::Theme),
        "PathField" | "SecretField" => component.prop("field").and_then(Value::as_str).and_then(OnboardingField::parse),
        _ => None,
    }
}

fn secret(component: &A2UIComponent) -> bool {
    component.component == "SecretField"
}

fn is_blank(value: &Value) -> bool {
    value.as_str().is_some_and(|value| text::trim(value).is_empty())
}

fn surface_check(surface: &A2UISurface) -> Vec<String> {
    let mut problems = Vec::new();
    for component in surface.components.values() {
        let id = &component.id;
        let value = bound_path(component).and_then(|path| read_pointer(&surface.data_model, path));
        if component.component == "ModulePicker" {
            let named = component.prop("reasons").and_then(Value::as_object).into_iter().flat_map(|reasons| reasons.keys().map(String::as_str));
            let listed = value.and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);
            let unknown: IndexSet<&str> = named.chain(listed).filter(|id| !is_module_id(id)).collect();
            if !unknown.is_empty() {
                let unknown = unknown.into_iter().collect::<Vec<_>>().join(", ");
                problems.push(format!("부품 {id}: 모르는 모듈 {unknown}. 모듈 id: {}", MODULE_IDS.join(", ")));
            }
            if value.is_some_and(|value| !value.is_array()) {
                problems.push(format!("부품 {id}: 값은 모듈 id 배열입니다"));
            }
        }
        if secret(component) && value.is_some_and(|value| !is_blank(value)) {
            problems.push(format!("부품 {id}: 비밀 칸은 미리 채우지 않습니다"));
        }
    }
    let takes_input = surface.components.values().any(|component| INPUTS.contains(&component.component.as_str()));
    let sends = surface.components.values().any(|component| component.component == "Button");
    if takes_input && !sends {
        problems.push(format!("화면 {}: 입력을 받는 화면에는 사건을 보내는 Button 이 있어야 합니다", surface.surface_id));
    }
    problems
}

pub fn onboarding_catalog() -> A2UICatalog {
    let mut components: IndexMap<String, A2UIComponentSpec> = BASIC_COMPONENTS.clone();
    components.extend(soguem_components().map(|(name, spec)| (name.to_owned(), spec)));
    A2UICatalog { id: ONBOARDING_CATALOG_ID.to_owned(), components, check: Some(Arc::new(surface_check)) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OnboardingCommit {
    pub field: OnboardingField,
    pub value: Value,
    pub secret: bool,
}

pub fn surface_commits(surface: &A2UISurface, data_model: &Value) -> Vec<OnboardingCommit> {
    let commit = |component: &A2UIComponent| {
        let value = read_pointer(data_model, bound_path(component)?)?.clone();
        Some(OnboardingCommit { field: committed_field(component)?, value, secret: secret(component) })
    };
    surface.components.values().filter_map(commit).collect()
}

pub fn redact_secrets(surface: &A2UISurface, data_model: &Value) -> Value {
    let mut redacted = data_model.clone();
    for component in surface.components.values().filter(|component| secret(component)) {
        let Some(path) = bound_path(component) else { continue };
        let written = read_pointer(data_model, path).is_some_and(|value| value.is_string() && !is_blank(value));
        let shown = if written { "(적혀 있음 — 값은 보이지 않습니다)" } else { "(비어 있음)" };
        redacted = write_pointer(&redacted, path, Some(shown.into()));
    }
    redacted
}

pub fn onboarding_action(catalog: &A2UICatalog, surface: &A2UISurface, component_id: &str, data_model: &Value, timestamp: &str) -> Option<A2UIAction> {
    build_action(catalog, surface, component_id, &redact_secrets(surface, data_model), timestamp)
}

pub fn module_ids(value: &Value) -> Vec<ModuleID> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).filter(|id| is_module_id(id)).map(str::to_owned).collect()
}
