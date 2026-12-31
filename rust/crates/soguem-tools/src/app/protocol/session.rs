use jskit::{Value, string_enum};
use serde::{Deserialize, Serialize};

pub const SESSION_GATE_ENV: &str = "SOGUEM_SESSION_GATE";

string_enum! {
    pub enum SessionGateAgent {
        Claude = "claude",
        Agy = "agy",
    }
}

pub const SESSION_GATE_AGENTS: &[SessionGateAgent] = SessionGateAgent::ALL;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionGateArgs {
    pub key: String,
    pub agent: SessionGateAgent,
    pub payload: Value,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSessionGate {
    pub output: Value,
}
