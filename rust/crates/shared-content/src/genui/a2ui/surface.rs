use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::messages::{A2UIComponent, A2UIServerMessage, message_kind, message_surface_id};
use super::pointer::write_pointer;

pub const ROOT_COMPONENT_ID: &str = "root";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2UISurface {
    pub surface_id: String,
    pub catalog_id: String,
    pub components: IndexMap<String, A2UIComponent>,
    pub data_model: Value,
}

pub type A2UISurfaces = IndexMap<String, A2UISurface>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ApplyResult {
    pub surfaces: A2UISurfaces,
    pub errors: Vec<String>,
    pub touched: Vec<String>,
    pub deleted: Vec<String>,
}

pub fn child_ids(component: &A2UIComponent) -> Vec<String> {
    let children = component.prop("children").and_then(Value::as_array).into_iter().flatten();
    children.chain(component.prop("child")).filter_map(Value::as_str).map(str::to_owned).collect()
}

pub fn apply_messages(surfaces: &A2UISurfaces, messages: &[A2UIServerMessage], partial: bool) -> ApplyResult {
    let mut next = surfaces.clone();
    let mut errors = Vec::new();
    let mut touched = IndexSet::new();
    let mut deleted = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let at = format!("messages[{index}] {}", message_kind(message));
        let id = message_surface_id(message);
        if let A2UIServerMessage::CreateSurface { create_surface, .. } = message {
            if next.contains_key(id) {
                errors.push(format!("{at}: 화면 {id} 는 이미 있습니다. 고치려면 updateComponents·updateDataModel 을, 새 화면이면 다른 surfaceId 를 씁니다"));
                continue;
            }
            let surface = A2UISurface {
                surface_id: id.to_owned(),
                catalog_id: create_surface.catalog_id.clone(),
                components: IndexMap::new(),
                data_model: Value::Object(Map::new()),
            };
            next.insert(id.to_owned(), surface);
            touched.insert(id.to_owned());
            continue;
        }
        let Some(current) = next.get_mut(id) else {
            if !partial {
                errors.push(format!("{at}: 화면 {id} 가 없습니다. 먼저 createSurface 로 엽니다"));
            }
            continue;
        };
        match message {
            A2UIServerMessage::CreateSurface { .. } => {}
            A2UIServerMessage::DeleteSurface { .. } => {
                next.shift_remove(id);
                deleted.push(id.to_owned());
            }
            A2UIServerMessage::UpdateComponents { update_components, .. } => {
                for component in &update_components.components {
                    current.components.insert(component.id.clone(), component.clone());
                }
                touched.insert(id.to_owned());
            }
            A2UIServerMessage::UpdateDataModel { update_data_model, .. } => {
                let path = update_data_model.path.as_deref().unwrap_or("/");
                let written = write_pointer(&current.data_model, path, update_data_model.value.clone());
                current.data_model = if written.is_object() { written } else { Value::Object(Map::new()) };
                touched.insert(id.to_owned());
            }
        }
    }
    ApplyResult { surfaces: next, errors, touched: touched.into_iter().collect(), deleted }
}

pub fn surface_problems(surface: &A2UISurface) -> Vec<String> {
    if !surface.components.contains_key(ROOT_COMPONENT_ID) {
        return vec![format!("화면 {} 에 id 가 \"{ROOT_COMPONENT_ID}\" 인 부품이 없습니다", surface.surface_id)];
    }
    let mut problems = Vec::new();
    for component in surface.components.values() {
        for child in child_ids(component) {
            if !surface.components.contains_key(&child) {
                problems.push(format!("부품 {} 의 자식 {child} 가 없습니다", component.id));
            }
        }
    }
    find_cycles(surface, ROOT_COMPONENT_ID, &mut Vec::new(), &mut IndexSet::new(), &mut problems);
    problems
}

fn find_cycles(surface: &A2UISurface, id: &str, path: &mut Vec<String>, seen: &mut IndexSet<String>, problems: &mut Vec<String>) {
    if path.iter().any(|each| each == id) {
        problems.push(format!("부품 {} → {id} 가 고리를 이룹니다", path.join(" → ")));
        return;
    }
    if !seen.insert(id.to_owned()) {
        return;
    }
    let Some(component) = surface.components.get(id) else { return };
    path.push(id.to_owned());
    for child in child_ids(component) {
        find_cycles(surface, &child, path, seen, problems);
    }
    path.pop();
}

pub fn reachable_components(surface: &A2UISurface) -> Vec<&A2UIComponent> {
    let mut out = Vec::new();
    let mut seen = IndexSet::new();
    let mut waiting = vec![ROOT_COMPONENT_ID.to_owned()];
    while let Some(id) = waiting.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let Some(component) = surface.components.get(&id) else { continue };
        out.push(component);
        waiting.extend(child_ids(component).into_iter().rev());
    }
    out
}
