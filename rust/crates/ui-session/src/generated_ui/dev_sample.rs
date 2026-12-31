use std::sync::LazyLock;

use serde_json::Value;

static SAMPLES: LazyLock<Value> = LazyLock::new(|| serde_json::from_str(include_str!("dev_sample.json")).expect("dev_sample.json"));

pub fn sample_generated_ui() -> Value {
    SAMPLES["ui"].clone()
}

pub fn sample_table() -> Value {
    SAMPLES["table"].clone()
}
