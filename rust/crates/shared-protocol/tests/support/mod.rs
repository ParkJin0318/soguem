#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Once;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

fn golden_folder() -> PathBuf {
    std::env::var_os("GOLDEN_DIR").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden"), PathBuf::from)
}

pub fn golden(name: &str) -> Map<String, Value> {
    korean();
    let path = golden_folder().join(format!("{name}.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

pub fn expanded(value: &Value) -> Value {
    match value {
        Value::Object(map) => match map.get("$repeat") {
            Some(repeat) => repeat[0].as_str().unwrap().repeat(repeat[1].as_u64().unwrap() as usize).into(),
            None => map.iter().map(|(key, each)| (key.clone(), expanded(each))).collect::<Map<_, _>>().into(),
        },
        Value::Array(list) => list.iter().map(expanded).collect::<Vec<_>>().into(),
        value => value.clone(),
    }
}

pub fn read<T: DeserializeOwned>(value: &Value) -> T {
    T::deserialize(value).unwrap_or_else(|error| panic!("{error}: {value}"))
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_else(|| panic!("글이 아니다: {value}"))
}

pub fn bytes(value: &Value) -> Vec<u8> {
    STANDARD.decode(text(value)).unwrap()
}

pub fn encoded(bytes: impl AsRef<[u8]>) -> String {
    STANDARD.encode(bytes)
}

pub fn wire<T: Serialize>(value: &T) -> Value {
    jskit::json::to_value(value)
}

pub fn compare(cases: &Map<String, Value>, name: &str, call: impl Fn(&[Value]) -> Value) {
    let cases = cases[name].as_array().unwrap();
    assert!(!cases.is_empty(), "{name} 사례가 없다");
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let case = expanded(case);
            let (expected, arguments) = case.as_array().unwrap().split_last().unwrap();
            let found = call(arguments);
            (jskit::json::stringify(&found) != jskit::json::stringify(expected))
                .then(|| format!("{}\n  나온 값 {found}\n  바른 값 {expected}", Value::from(arguments)))
        })
        .collect();
    assert!(wrong.is_empty(), "{name}: {}개 가운데 {}개가 다르다\n{}", cases.len(), wrong.len(), wrong.iter().take(8).cloned().collect::<Vec<_>>().join("\n"));
}
