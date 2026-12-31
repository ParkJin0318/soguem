use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use zodlite::{Schema, array, boolean, enumeration, object, record, shape, string, union, unknown};

pub const A2UI_VERSIONS: [&str; 2] = ["v0.9", "v0.9.1"];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct A2UIBinding {
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct A2UIComponent {
    pub id: String,
    pub component: String,
    #[serde(flatten)]
    pub props: Map<String, Value>,
}

impl A2UIComponent {
    pub fn prop(&self, name: &str) -> Option<&Value> {
        self.props.get(name)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2UICreateSurface {
    pub surface_id: String,
    pub catalog_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub send_data_model: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2UIUpdateComponents {
    pub surface_id: String,
    pub components: Vec<A2UIComponent>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2UIUpdateDataModel {
    pub surface_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, deserialize_with = "jskit::json::present", skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2UIDeleteSurface {
    pub surface_id: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum A2UIServerMessage {
    CreateSurface {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        create_surface: A2UICreateSurface,
    },
    UpdateComponents {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        update_components: A2UIUpdateComponents,
    },
    UpdateDataModel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        update_data_model: A2UIUpdateDataModel,
    },
    DeleteSurface {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        version: Option<String>,
        delete_surface: A2UIDeleteSurface,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2UIAction {
    pub name: String,
    pub surface_id: String,
    pub source_component_id: String,
    pub timestamp: String,
    pub context: Map<String, Value>,
}

fn short_text() -> Schema {
    string().min(1).max(80)
}

pub fn a2ui_server_message_schema() -> Schema {
    let version = enumeration(A2UI_VERSIONS).optional();
    let component = object(shape! { "id": short_text(), "component": short_text() }).catchall(unknown());
    union([
        object(shape! {
            "version": version.clone(),
            "createSurface": object(shape! {
                "surfaceId": short_text(),
                "catalogId": string().min(1),
                "sendDataModel": boolean().optional(),
            }),
        })
        .strict(),
        object(shape! {
            "version": version.clone(),
            "updateComponents": object(shape! { "surfaceId": short_text(), "components": array(component).min(1) }),
        })
        .strict(),
        object(shape! {
            "version": version.clone(),
            "updateDataModel": object(shape! {
                "surfaceId": short_text(),
                "path": string().optional(),
                "value": unknown().optional(),
            }),
        })
        .strict(),
        object(shape! { "version": version, "deleteSurface": object(shape! { "surfaceId": short_text() }) }).strict(),
    ])
}

pub fn a2ui_action_schema() -> Schema {
    object(shape! {
        "name": short_text(),
        "surfaceId": short_text(),
        "sourceComponentId": short_text(),
        "timestamp": string(),
        "context": record(unknown()),
    })
}

pub fn message_kind(message: &A2UIServerMessage) -> &'static str {
    match message {
        A2UIServerMessage::CreateSurface { .. } => "createSurface",
        A2UIServerMessage::UpdateComponents { .. } => "updateComponents",
        A2UIServerMessage::UpdateDataModel { .. } => "updateDataModel",
        A2UIServerMessage::DeleteSurface { .. } => "deleteSurface",
    }
}

pub fn message_surface_id(message: &A2UIServerMessage) -> &str {
    match message {
        A2UIServerMessage::CreateSurface { create_surface, .. } => &create_surface.surface_id,
        A2UIServerMessage::UpdateComponents { update_components, .. } => &update_components.surface_id,
        A2UIServerMessage::UpdateDataModel { update_data_model, .. } => &update_data_model.surface_id,
        A2UIServerMessage::DeleteSurface { delete_surface, .. } => &delete_surface.surface_id,
    }
}

pub fn binding_path(value: &Value) -> Option<&str> {
    let object = value.as_object().filter(|object| object.len() == 1)?;
    object.get("path")?.as_str()
}

pub fn is_binding(value: &Value) -> bool {
    binding_path(value).is_some()
}
