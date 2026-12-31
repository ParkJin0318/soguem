use indexmap::IndexSet;
use jskit::{Result, Value, bail};
use serde::de::DeserializeOwned;
use serde_json::Map;
use zodlite::{Schema, SchemaError, object, shape, string};

pub fn id_args() -> Schema {
    object(shape! { "id": string() })
}

pub fn parse_args<A: DeserializeOwned>(name: &str, schema: &Schema, args: Option<Value>) -> Result<A> {
    let issues = match checked(schema, args) {
        Ok(parsed) => return Ok(parsed),
        Err(error) => error.issues,
    };
    let paths: IndexSet<String> = issues.iter().map(|issue| issue.at()).filter(|path| !path.is_empty()).collect();
    if paths.is_empty() {
        bail!("잘못된 인자입니다 ({name})");
    }
    bail!("잘못된 인자입니다 ({name}): {}", paths.into_iter().collect::<Vec<_>>().join(", "))
}

fn checked<A: DeserializeOwned>(schema: &Schema, args: Option<Value>) -> Result<A, SchemaError> {
    let value = schema.parse_present(args)?.unwrap_or_else(|| Value::Object(Map::new()));
    serde_json::from_value(value).map_err(|error| SchemaError::custom(error.to_string()))
}
