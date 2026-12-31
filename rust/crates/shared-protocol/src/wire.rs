use jskit::json;
use serde::de::{DeserializeOwned, IgnoredAny};
use serde::ser::SerializeStruct;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};
use zodlite::{Schema, SchemaError};

pub trait Topic {
    const NAME: &'static str;
    type Value: Serialize + DeserializeOwned + 'static;
}

pub trait KeyedTopic {
    const PREFIX: &'static str;
    type Value: Serialize + DeserializeOwned + 'static;

    fn topic(id: &str) -> String {
        format!("{}{id}", Self::PREFIX)
    }
}

pub trait Event {
    const NAME: &'static str;
    type Value: Serialize + DeserializeOwned + 'static;
}

pub trait KeyedEvent {
    const PREFIX: &'static str;
    type Value: Serialize + DeserializeOwned + 'static;

    fn topic(id: &str) -> String {
        format!("{}{id}", Self::PREFIX)
    }
}

pub trait Intent {
    const NAME: &'static str;
    type Args: Serialize + DeserializeOwned + 'static;
    type Result: Serialize + DeserializeOwned + 'static;

    fn schema() -> Option<Schema>;

    fn parse(args: Option<Value>) -> Result<Self::Args, SchemaError> {
        let args = match Self::schema() {
            Some(schema) => schema.parse_present(args)?,
            None => args,
        };
        serde_json::from_value(args.unwrap_or_else(|| Value::Object(Map::new()))).map_err(|error| SchemaError::custom(error.to_string()))
    }
}

#[derive(Clone, Copy)]
pub struct IntentSpec {
    pub name: &'static str,
    pub schema: fn() -> Option<Schema>,
    pub parse: fn(Option<Value>) -> Result<Value, SchemaError>,
}

impl IntentSpec {
    pub const fn of<I: Intent>() -> Self {
        IntentSpec { name: I::NAME, schema: I::schema, parse: |args| I::parse(args).map(json::to_value) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NoArgs;

impl Serialize for NoArgs {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_struct("NoArgs", 0)?.end()
    }
}

impl<'de> Deserialize<'de> for NoArgs {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        IgnoredAny::deserialize(deserializer).map(|_| NoArgs)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IDArgs {
    pub id: String,
}

macro_rules! names {
    ($($vis:vis const $name:ident: $kind:ident { $($field:ident: $text:literal),+ $(,)? })+) => {$(
        #[derive(Clone, Copy, Debug)]
        $vis struct $kind { $(pub $field: &'static str),+ }

        $vis const $name: $kind = $kind { $($field: $text),+ };
    )+};
}

macro_rules! wire_types {
    ($trait:ident::$key:ident, $list:ident { $($marker:ident: $value:ty = $name:expr;)+ }) => {
        $(
            #[derive(Clone, Copy, Debug)]
            pub struct $marker;

            impl $trait for $marker {
                const $key: &'static str = $name;
                type Value = $value;
            }
        )+

        pub const $list: &[&str] = &[$(<$marker as $trait>::$key),+];
    };
}

pub(crate) use {names, wire_types};
