use std::any::TypeId;
use std::rc::Rc;

use jskit::{Error, Result};
use serde::de::DeserializeOwned;
use serde_json::Value;

#[derive(Clone, Debug)]
pub enum Payload {
    Text(Rc<str>),
    Json(Rc<Value>),
}

impl Payload {
    pub fn null() -> Self {
        Payload::from(Value::Null)
    }

    pub fn parse<T: DeserializeOwned + 'static>(&self) -> Result<T> {
        let parse = |text: &str| serde_json::from_str(text).map_err(Error::from);
        if TypeId::of::<T>() == TypeId::of::<()>() {
            return parse("null");
        }
        match self {
            Payload::Text(text) => parse(text),
            Payload::Json(value) => parse(&value.to_string()),
        }
    }

    pub fn value(&self) -> Value {
        match self {
            Payload::Text(text) => serde_json::from_str(text).unwrap_or_default(),
            Payload::Json(value) => (**value).clone(),
        }
    }
}

impl From<Value> for Payload {
    fn from(value: Value) -> Self {
        Payload::Json(Rc::new(value))
    }
}

impl PartialEq for Payload {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Payload::Text(left), Payload::Text(right)) if left == right => true,
            _ => jskit::json::equals(&self.value(), &other.value()),
        }
    }
}
