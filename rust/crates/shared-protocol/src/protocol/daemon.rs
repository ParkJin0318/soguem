use jskit::json;
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use super::cli_errors::CliFailure;
use crate::wire::names;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StateMessage {
    pub topic: String,
    pub rev: i64,
    #[serde(default)]
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EventMessage {
    pub topic: String,
    #[serde(default)]
    pub value: Value,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplyMessage {
    pub id: String,
    pub outcome: Result<Value, String>,
}

impl Serialize for ReplyMessage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serializer.serialize_struct("ReplyMessage", 3)?;
        out.serialize_field("id", &self.id)?;
        out.serialize_field("ok", &self.outcome.is_ok())?;
        match &self.outcome {
            Ok(value) => out.serialize_field("value", value)?,
            Err(error) => out.serialize_field("error", error)?,
        }
        out.end()
    }
}

impl<'de> Deserialize<'de> for ReplyMessage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            id: String,
            ok: bool,
            #[serde(default)]
            value: Value,
            #[serde(default)]
            error: String,
        }
        let Wire { id, ok, value, error } = Wire::deserialize(deserializer)?;
        Ok(ReplyMessage { id, outcome: if ok { Ok(value) } else { Err(error) } })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ServerMessage {
    State(StateMessage),
    Event(EventMessage),
    Reply(ReplyMessage),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename = "intent")]
pub struct IntentMessage {
    pub id: String,
    pub name: String,
    #[serde(default, deserialize_with = "json::present", skip_serializing_if = "Option::is_none")]
    pub args: Option<Value>,
}

pub type ClientMessage = IntentMessage;

pub const STREAM_PATH: &str = "/stream/";

pub const CLI_INTENT_PREFIX: &str = "cli:";

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone)]
pub struct CliCall {
    pub log: std::rc::Rc<dyn Fn(&str)>,
    pub signal: jskit::rt::AbortSignal,
    pub cwd: Option<String>,
}

#[cfg(not(target_arch = "wasm32"))]
impl CliCall {
    pub fn log(&self, text: &str) {
        (self.log)(text);
    }

    pub fn cwd(&self) -> Option<String> {
        self.cwd.clone()
    }
}

names! {
    pub const CLI_CALL_HEADERS: CliCallHeaders {
        cwd: "x-soguem-cwd",
    }
}

pub const CLI_PROTOCOL: i64 = 20;
pub const CLI_PROTOCOL_HEADER: &str = "x-soguem-protocol";

pub const CLI_STREAM_TYPE: &str = "application/x-ndjson";

#[derive(Clone, Debug, PartialEq)]
pub enum CliStreamLine {
    Log(String),
    Tick,
    Value(Value),
    Failure(CliFailure),
}

impl Serialize for CliStreamLine {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Log(text) => {
                let mut out = serializer.serialize_struct("Log", 1)?;
                out.serialize_field("log", text)?;
                out.end()
            }
            Self::Tick => {
                let mut out = serializer.serialize_struct("Tick", 1)?;
                out.serialize_field("tick", &true)?;
                out.end()
            }
            Self::Value(value) => {
                let mut out = serializer.serialize_struct("Value", 2)?;
                out.serialize_field("ok", &true)?;
                out.serialize_field("value", value)?;
                out.end()
            }
            Self::Failure(failure) => failure.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for CliStreamLine {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let line = Value::deserialize(deserializer)?;
        if let Some(text) = line.get("log").and_then(Value::as_str) {
            return Ok(Self::Log(text.to_owned()));
        }
        if line.get("tick") == Some(&Value::Bool(true)) {
            return Ok(Self::Tick);
        }
        if line.get("ok") == Some(&Value::Bool(true)) {
            return Ok(Self::Value(line.get("value").cloned().unwrap_or_default()));
        }
        CliFailure::deserialize(line).map(Self::Failure).map_err(serde::de::Error::custom)
    }
}

pub fn parse_client_message(raw: &str) -> Option<ClientMessage> {
    let mut message = json::parse(raw)?;
    let message = message.as_object_mut()?;
    if message.get("type")?.as_str()? != "intent" {
        return None;
    }
    let id = message.get("id")?.as_str()?.to_owned();
    let name = message.get("name")?.as_str()?.to_owned();
    Some(IntentMessage { id, name, args: message.shift_remove("args") })
}
