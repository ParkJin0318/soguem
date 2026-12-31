use jskit::{Result, json};
use serde_json::Value;

use super::errors::NamedError;

pub fn parse_json(text: &str) -> Result<Value> {
    json::read(text).map_err(|reason| NamedError::new("SyntaxError", &reason).into())
}
