use std::collections::HashSet;

use indexmap::IndexMap;
use jskit::{Num, json, num, text};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::json_value::{JsonObject, jarr, jget, jobj, jstr, jstring, jstrings};
use crate::{ElicitationRequest, PermissionDecision, PermissionRequest, PermissionWant, option_of};

jskit::string_enum! {
    pub enum ElicitationFieldType { String = "string", Number = "number", Integer = "integer", Boolean = "boolean" }
    pub enum ElicitationAction { Accept = "accept", Decline = "decline", Cancel = "cancel" }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ElicitationChoice {
    pub value: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ElicitationField {
    pub name: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    pub r#type: ElicitationFieldType,
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<ElicitationChoice>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multiple: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_value: Option<Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PermissionPending {
    #[serde(rename = "requestID")]
    pub request_id: String,
    pub request: PermissionRequest,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PendingInteraction {
    Permission(PermissionPending),
    Elicitation {
        #[serde(rename = "requestID")]
        request_id: String,
        elicitation: ElicitationRequest,
        fields: Vec<ElicitationField>,
    },
    McpApproval {
        #[serde(rename = "requestID")]
        request_id: String,
        server: String,
    },
}

impl PendingInteraction {
    pub fn request_id(&self) -> &str {
        match self {
            PendingInteraction::Permission(PermissionPending { request_id, .. })
            | PendingInteraction::Elicitation { request_id, .. }
            | PendingInteraction::McpApproval { request_id, .. } => request_id,
        }
    }

    pub fn permission(&self) -> Option<&PermissionPending> {
        match self {
            PendingInteraction::Permission(pending) => Some(pending),
            _ => None,
        }
    }
}

pub fn mcp_approval_request_id(server: &str) -> String {
    format!("mcp-approval:{server}")
}

pub fn is_permission_pending(pending: &PendingInteraction) -> bool {
    pending.permission().is_some()
}

pub fn new_permission_pending(request_id: impl Into<String>, request: PermissionRequest) -> PermissionPending {
    PermissionPending { request_id: request_id.into(), request }
}

pub fn pending_tool_use_id(pending: &PendingInteraction) -> Option<&str> {
    pending.permission().map(|pending| pending.request.tool_use_id.as_str())
}

pub fn new_elicitation_pending(request_id: impl Into<String>, elicitation: ElicitationRequest) -> PendingInteraction {
    let fields = elicitation_fields(elicitation.requested_schema.as_ref());
    PendingInteraction::Elicitation { request_id: request_id.into(), elicitation, fields }
}

fn choices_of(property: Option<&Value>) -> Option<Vec<ElicitationChoice>> {
    let values = jstrings(jget(property, &["enum"]));
    if !values.is_empty() {
        let mut names = jstrings(jget(property, &["enumNames"])).into_iter();
        return Some(
            values.into_iter().map(|value| ElicitationChoice { label: names.next().unwrap_or_else(|| value.clone()), value, description: None }).collect(),
        );
    }
    let options = jarr(jget(property, &["oneOf"])).or_else(|| jarr(jget(property, &["anyOf"])))?;
    let choices: Vec<_> = options
        .iter()
        .filter_map(|option| {
            let value = jstring(jget(option, &["const"]))?;
            let label = jstring(jget(option, &["title"])).unwrap_or_else(|| value.clone());
            Some(ElicitationChoice { value, label, description: jstring(jget(option, &["description"])) })
        })
        .collect();
    (!choices.is_empty()).then_some(choices)
}

fn elicitation_fields(schema: Option<&Value>) -> Vec<ElicitationField> {
    let Some(properties) = jobj(jget(schema, &["properties"])) else { return Vec::new() };
    let required: HashSet<String> = jstrings(jget(schema, &["required"])).into_iter().collect();
    properties
        .iter()
        .map(|(name, property)| {
            let raw_type = jstr(jget(property, &["type"]));
            let multiple = raw_type == Some("array");
            ElicitationField {
                name: name.clone(),
                title: jstring(jget(property, &["title"])).unwrap_or_else(|| name.clone()),
                description: jstring(jget(property, &["description"])),
                r#type: raw_type.and_then(ElicitationFieldType::parse).unwrap_or(ElicitationFieldType::String),
                required: required.contains(name),
                choices: choices_of(if multiple { jget(property, &["items"]) } else { Some(property) }),
                multiple: multiple.then_some(true),
                default_value: jget(property, &["default"]).filter(|value| value.is_string() || value.is_number() || value.is_boolean()).cloned(),
            }
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FieldValue {
    Flag(bool),
    Text(String),
}

impl From<bool> for FieldValue {
    fn from(value: bool) -> Self {
        FieldValue::Flag(value)
    }
}

impl From<&str> for FieldValue {
    fn from(value: &str) -> Self {
        FieldValue::Text(value.to_owned())
    }
}

impl From<String> for FieldValue {
    fn from(value: String) -> Self {
        FieldValue::Text(value)
    }
}

pub fn elicitation_content(fields: &[ElicitationField], values: &IndexMap<String, FieldValue>) -> Result<JsonObject, String> {
    let mut content = JsonObject::new();
    for field in fields {
        let raw = values.get(&field.name);
        if field.r#type == ElicitationFieldType::Boolean {
            let value = match raw {
                Some(FieldValue::Flag(value)) => *value,
                _ => field.default_value == Some(Value::Bool(true)),
            };
            content.insert(field.name.clone(), value.into());
            continue;
        }
        let entered = match raw {
            Some(FieldValue::Text(entered)) => text::trim(entered).to_owned(),
            _ => field.default_value.as_ref().map(json::display).unwrap_or_default(),
        };
        if entered.is_empty() {
            if field.required {
                return Err(field.title.clone());
            }
            continue;
        }
        let value = if field.multiple == Some(true) {
            entered.split(", ").map(text::trim).filter(|part| !part.is_empty()).collect()
        } else if matches!(field.r#type, ElicitationFieldType::Number | ElicitationFieldType::Integer) {
            let number = num::parse(&entered);
            if !number.is_finite() || (field.r#type == ElicitationFieldType::Integer && number.fract() != 0.0) {
                return Err(field.title.clone());
            }
            json::to_value(Num(number))
        } else {
            entered.into()
        };
        content.insert(field.name.clone(), value);
    }
    Ok(content)
}

pub fn elicitation_answer(action: ElicitationAction, content: Option<JsonObject>) -> Value {
    match content {
        Some(content) if action == ElicitationAction::Accept => json!({ "action": action, "content": content }),
        _ => json!({ "action": action }),
    }
}

pub fn field_initial_value(field: &ElicitationField) -> FieldValue {
    if field.r#type == ElicitationFieldType::Boolean {
        return FieldValue::Flag(field.default_value == Some(Value::Bool(true)));
    }
    if let Some(value) = &field.default_value {
        return FieldValue::Text(json::display(value));
    }
    let first = field.choices.as_ref().and_then(|choices| choices.first()).filter(|_| field.required);
    FieldValue::Text(first.map(|choice| choice.value.clone()).unwrap_or_default())
}

fn selected(option_id: &str) -> PermissionDecision {
    PermissionDecision::Selected { option_id: option_id.to_owned(), feedback: None }
}

pub fn allow(pending: &PermissionPending) -> Option<PermissionDecision> {
    option_of(&pending.request.options, PermissionWant::Allow).map(|option| selected(&option.option_id))
}

pub fn deny(pending: &PermissionPending) -> PermissionDecision {
    option_of(&pending.request.options, PermissionWant::Reject).map_or(PermissionDecision::Cancelled, |option| selected(&option.option_id))
}

pub fn choose(pending: &PermissionPending, option_id: &str) -> Option<PermissionDecision> {
    pending.request.options.iter().any(|option| option.option_id == option_id).then(|| selected(option_id))
}

pub fn denial_feedback_prompt(feedback: &str) -> String {
    format!("방금 거부한 도구 호출에 대해 이렇게 진행해 주세요:\n{}", text::trim(feedback))
}
