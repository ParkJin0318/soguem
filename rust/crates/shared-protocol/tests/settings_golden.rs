mod support;

use jskit::json::{parse, stringify};
use serde_json::Value;
use shared_protocol::{IntegrationSettings, integration_settings_schema, new_integration_settings, summary_model_ref};
use support::{compare, golden, read, text, wire};

fn loaded(saved: &Value) -> Value {
    match integration_settings_schema().parse(saved) {
        Ok(value) => {
            let typed: IntegrationSettings = read(&value);
            assert_eq!(stringify(&wire(&typed)), stringify(&value));
            let again = integration_settings_schema().parse(&parse(&stringify(&value)).unwrap()).unwrap();
            assert_eq!(stringify(&again), stringify(&value));
            value
        }
        Err(error) => {
            let mut paths: Vec<String> = Vec::new();
            for at in error.issues.iter().map(|issue| issue.at()) {
                if !paths.contains(&at) {
                    paths.push(at);
                }
            }
            serde_json::json!({ "refused": paths })
        }
    }
}

#[test]
fn 저장된_설정을_원본과_같은_차례와_값으로_읽고_쓴다() {
    compare(&golden("settings"), "text", |args| stringify(&loaded(&args[0])).into());
}

#[test]
fn 칸마다_좋은_값은_남기고_나쁜_값은_기본값으로_읽는다() {
    let base = wire(&IntegrationSettings::default());
    compare(&golden("settings"), "change", |args| {
        let found = loaded(&args[0]);
        let changed = found.as_object().unwrap_or_else(|| panic!("거절했다 {}", args[0])).iter();
        changed.filter(|(key, value)| base.get(key) != Some(value)).map(|(key, value)| (key.clone(), value.clone())).collect::<serde_json::Map<_, _>>().into()
    });
}

#[test]
fn 읽을_수_없는_설정은_원본과_같은_자리로_거절한다() {
    compare(&golden("settings"), "refused", |args| loaded(&args[0])["refused"].clone());
}

#[test]
fn 요약_모델은_저장된_열쇠를_먼저_쓴다() {
    compare(&golden("settings"), "models", |args| {
        let settings = IntegrationSettings { summary_model: text(&args[0]).to_owned(), claude_model: read(&args[1]), ..Default::default() };
        wire(&summary_model_ref(&settings))
    });
}

#[test]
fn 새_설정은_준_칸만_바꾼다() {
    compare(&golden("settings"), "created", |args| stringify(&wire(&new_integration_settings(read(&args[0])))).into());
}
