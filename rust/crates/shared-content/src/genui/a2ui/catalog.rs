use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::{Map, Value};
use zodlite::{Schema, SchemaError, array, object, record, shape, string, union, unknown};

use super::messages::{A2UIAction, A2UIComponent, A2UIServerMessage, a2ui_server_message_schema, binding_path};
use super::pointer::{pointer_tokens, read_pointer};
use super::surface::{A2UISurface, A2UISurfaces, ApplyResult, apply_messages, child_ids, surface_problems};

#[derive(Clone)]
pub struct A2UIComponentSpec {
    pub description: String,
    pub signature: String,
    pub props: Schema,
    pub container: bool,
    pub emits_action: bool,
}

impl A2UIComponentSpec {
    pub fn new(signature: impl Into<String>, description: impl Into<String>, props: Schema) -> Self {
        A2UIComponentSpec { description: description.into(), signature: signature.into(), props, container: false, emits_action: false }
    }
}

pub type A2UISurfaceCheck = Arc<dyn Fn(&A2UISurface) -> Vec<String> + Send + Sync>;

#[derive(Clone)]
pub struct A2UICatalog {
    pub id: String,
    pub components: IndexMap<String, A2UIComponentSpec>,
    pub check: Option<A2UISurfaceCheck>,
}

pub fn binding_prop() -> Schema {
    let path = string().refine(|path| path.as_str().is_some_and(|path| pointer_tokens(path).is_some()), "경로는 / 로 시작한다");
    object(shape! { "path": path }).strict()
}

pub fn dynamic_string_prop() -> Schema {
    union([string(), binding_prop()])
}

pub fn action_prop() -> Schema {
    object(shape! {
        "event": object(shape! {
            "name": string().min(1).max(80),
            "context": record(unknown()).optional(),
        }),
    })
}

pub fn children_prop() -> Schema {
    array(string().min(1)).max(40)
}

pub fn catalog_reference(catalog: &A2UICatalog) -> String {
    let lines: Vec<String> = catalog.components.iter().map(|(name, spec)| format!("- {name} {} {}", spec.signature, spec.description)).collect();
    lines.join("\n")
}

pub type RenderCheck = ApplyResult;

fn issues(error: &SchemaError, prefix: &str) -> Vec<String> {
    let line = |at: String, message: &str| if at.is_empty() { format!("{prefix}: {message}") } else { format!("{prefix}.{at}: {message}") };
    error.issues.iter().take(4).map(|issue| line(issue.at(), &issue.message)).collect()
}

fn component_problems(catalog: &A2UICatalog, component: &A2UIComponent) -> Vec<String> {
    let at = format!("부품 {}({})", component.id, component.component);
    let Some(spec) = catalog.components.get(&component.component) else {
        let known: Vec<&str> = catalog.components.keys().map(String::as_str).collect();
        return vec![format!("{at}: 카탈로그에 없는 부품입니다. 쓸 수 있는 것: {}", known.join(", "))];
    };
    let mut problems = match spec.props.parse(&Value::Object(component.props.clone())) {
        Ok(_) => Vec::new(),
        Err(error) => issues(&error, &at),
    };
    if !spec.container && !child_ids(component).is_empty() {
        problems.push(format!("{at}: 자식을 갖지 않는 부품입니다. Column·Row·Card 로 감쌉니다"));
    }
    problems
}

fn parse_messages(catalog: &A2UICatalog, raw: &[Value]) -> Result<Vec<A2UIServerMessage>, Vec<String>> {
    let schema = a2ui_server_message_schema();
    let mut messages = Vec::new();
    let mut errors = Vec::new();
    for (index, entry) in raw.iter().enumerate() {
        match schema.decode::<A2UIServerMessage>(entry) {
            Err(error) => {
                let places: Vec<String> =
                    error.issues.iter().take(2).map(|issue| Some(issue.at()).filter(|at| !at.is_empty()).unwrap_or_else(|| issue.message.clone())).collect();
                errors.push(format!(
                    "messages[{index}]: createSurface·updateComponents·updateDataModel·deleteSurface 가운데 하나의 모양이 아닙니다 ({})",
                    places.join(", ")
                ));
            }
            Ok(A2UIServerMessage::CreateSurface { create_surface, .. }) if create_surface.catalog_id != catalog.id => {
                errors.push(format!("messages[{index}]: catalogId 는 \"{}\" 입니다", catalog.id));
            }
            Ok(message) => messages.push(message),
        }
    }
    if errors.is_empty() { Ok(messages) } else { Err(errors) }
}

pub fn validate_render(catalog: &A2UICatalog, surfaces: &A2UISurfaces, raw: &[Value]) -> RenderCheck {
    let fail = |errors: Vec<String>| RenderCheck { surfaces: surfaces.clone(), errors, touched: Vec::new(), deleted: Vec::new() };
    if raw.is_empty() {
        return fail(vec!["messages 는 A2UI 메시지 배열이고 하나 이상이어야 합니다".to_owned()]);
    }
    let messages = match parse_messages(catalog, raw) {
        Ok(messages) => messages,
        Err(errors) => return fail(errors),
    };
    let applied = apply_messages(surfaces, &messages, false);
    if !applied.errors.is_empty() {
        return fail(applied.errors);
    }
    let mut errors = Vec::new();
    for surface in applied.touched.iter().filter_map(|id| applied.surfaces.get(id)) {
        errors.extend(surface_problems(surface));
        errors.extend(surface.components.values().flat_map(|component| component_problems(catalog, component)));
        if let Some(check) = catalog.check.as_ref().filter(|_| errors.is_empty()) {
            errors.extend(check(surface));
        }
    }
    if errors.is_empty() { applied } else { fail(errors) }
}

pub fn read_dynamic<'a>(value: Option<&'a Value>, data_model: impl Into<Option<&'a Value>>) -> Option<&'a Value> {
    match value.and_then(binding_path) {
        Some(path) => read_pointer(data_model, path),
        None => value,
    }
}

pub fn bound_path(component: &A2UIComponent) -> Option<&str> {
    component.prop("value").and_then(binding_path)
}

pub fn build_action(catalog: &A2UICatalog, surface: &A2UISurface, component_id: &str, data_model: &Value, timestamp: &str) -> Option<A2UIAction> {
    let component = surface.components.get(component_id)?;
    if !catalog.components.get(&component.component)?.emits_action {
        return None;
    }
    let parsed = action_prop().parse(component.prop("action")?).ok()?;
    let event = &parsed["event"];
    let mut context = Map::new();
    for (key, value) in event["context"].as_object().into_iter().flatten() {
        if let Some(resolved) = read_dynamic(Some(value), data_model) {
            context.insert(key.clone(), resolved.clone());
        }
    }
    Some(A2UIAction {
        name: event["name"].as_str()?.to_owned(),
        surface_id: surface.surface_id.clone(),
        source_component_id: component_id.to_owned(),
        timestamp: timestamp.to_owned(),
        context,
    })
}
