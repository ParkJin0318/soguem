#![allow(dead_code)]

use std::path::Path;

use serde_json::{Value, json};
use shared_base::{Locale, SERVER_CATALOGS, load_catalogs, scoped_locale};

pub fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/golden/{name}.json"));
    jskit::json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

pub fn compare(cases: &Value, name: &str, call: impl Fn(&[Value]) -> Value) {
    let cases = cases[name].as_array().unwrap_or_else(|| panic!("no cases {name}"));
    let short = |text: String| text.chars().take(1500).collect::<String>();
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let (expected, arguments) = case.as_array().unwrap().split_last().unwrap();
            let (found, expected) = (jskit::json::stringify(&call(arguments)), jskit::json::stringify(expected));
            (found != expected)
                .then(|| format!("{name}{}\n  found    {}\n  expected {}", short(Value::from(arguments).to_string()), short(found), short(expected)))
        })
        .collect();
    assert!(!cases.is_empty());
    assert!(wrong.is_empty(), "{name}: {} of {} differ\n{}", wrong.len(), cases.len(), wrong.iter().take(8).cloned().collect::<Vec<_>>().join("\n"));
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

pub fn int(value: &Value) -> i64 {
    value.as_i64().unwrap()
}

pub fn float(value: &Value) -> f64 {
    text(value).parse().unwrap()
}

pub fn shown(value: f64) -> String {
    if value == 0.0 && value.is_sign_negative() { "-0".to_owned() } else { jskit::num::to_string(value) }
}

pub fn in_locale<T>(locale: &Value, call: impl FnOnce() -> T) -> T {
    load_catalogs(&[Locale::Ko], SERVER_CATALOGS).unwrap();
    let _scope = scoped_locale(Locale::parse(text(locale)).unwrap());
    call()
}

pub fn korean<T>(call: impl FnOnce() -> T) -> T {
    in_locale(&json!("ko"), call)
}
