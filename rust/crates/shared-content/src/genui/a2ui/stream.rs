use serde_json::{Map, Value};

use super::messages::{A2UIComponent, A2UICreateSurface, A2UIServerMessage, A2UIUpdateComponents, A2UIUpdateDataModel};
use super::partial_json::parse_partial_json;
use super::surface::{A2UISurface, A2UISurfaces, apply_messages};

fn text(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key)?.as_str().map(str::to_owned)
}

fn partial_component(value: &Value) -> Option<A2UIComponent> {
    let mut props = value.as_object()?.clone();
    let (id, component) = (text(&props, "id")?, text(&props, "component")?);
    props.shift_remove("id");
    props.shift_remove("component");
    Some(A2UIComponent { id, component, props })
}

fn partial_create(entry: &Map<String, Value>) -> Option<A2UIServerMessage> {
    let create = entry.get("createSurface")?.as_object()?;
    let create_surface = A2UICreateSurface { surface_id: text(create, "surfaceId")?, catalog_id: text(create, "catalogId")?, send_data_model: None };
    Some(A2UIServerMessage::CreateSurface { version: None, create_surface })
}

fn partial_update(entry: &Map<String, Value>) -> Option<A2UIServerMessage> {
    let update = entry.get("updateComponents")?.as_object()?;
    let components = update.get("components").and_then(Value::as_array).into_iter().flatten();
    let update_components = A2UIUpdateComponents { surface_id: text(update, "surfaceId")?, components: components.filter_map(partial_component).collect() };
    Some(A2UIServerMessage::UpdateComponents { version: None, update_components })
}

fn partial_data(entry: &Map<String, Value>) -> Option<A2UIServerMessage> {
    let data = entry.get("updateDataModel")?.as_object()?;
    let update_data_model = A2UIUpdateDataModel { surface_id: text(data, "surfaceId")?, path: text(data, "path"), value: Some(data.get("value")?.clone()) };
    Some(A2UIServerMessage::UpdateDataModel { version: None, update_data_model })
}

fn partial_message(value: &Value) -> Option<A2UIServerMessage> {
    let entry = value.as_object()?;
    partial_create(entry).or_else(|| partial_update(entry)).or_else(|| partial_data(entry))
}

pub fn preview_messages(partial_input: &str) -> Vec<A2UIServerMessage> {
    let parsed = parse_partial_json(partial_input);
    let messages = parsed.as_ref().and_then(|parsed| parsed.get("messages")).and_then(Value::as_array);
    messages.into_iter().flatten().filter_map(partial_message).collect()
}

pub fn preview_surfaces(surfaces: &A2UISurfaces, partial_input: &str) -> Vec<A2UISurface> {
    let mut applied = apply_messages(surfaces, &preview_messages(partial_input), true);
    applied.touched.iter().filter_map(|id| applied.surfaces.shift_remove(id)).collect()
}
