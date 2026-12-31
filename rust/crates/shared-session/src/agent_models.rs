use serde::{Deserialize, Serialize};

use crate::AgentKind;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelRef {
    pub agent: AgentKind,
    pub model: String,
}

pub fn model_key(reference: &ModelRef) -> String {
    format!("{}:{}", reference.agent, reference.model)
}

pub fn parse_model_key(key: &str) -> Option<ModelRef> {
    let (agent, model) = key.split_once(':')?;
    let agent = AgentKind::parse(agent)?;
    (!model.is_empty()).then(|| ModelRef { agent, model: model.to_owned() })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionModelItem {
    pub key: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionModelGroup {
    pub agent: AgentKind,
    pub label: String,
    pub items: Vec<SessionModelItem>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionModelMenu {
    pub groups: Vec<SessionModelGroup>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionExtraChoice {
    pub value: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionExtraOption {
    pub id: String,
    pub label: String,
    pub current: String,
    pub choices: Vec<SessionExtraChoice>,
}
