use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use shared_base::*;

fn compare(cases: &Value, name: &str, call: impl Fn(&[Value]) -> Value) {
    let cases = cases[name].as_array().unwrap_or_else(|| panic!("no cases {name}"));
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let (expected, arguments) = case.as_array().unwrap().split_last().unwrap();
            let found = call(arguments);
            (!jskit::json::equals(&found, expected)).then(|| format!("{name}{} -> {found}, expected {expected}", Value::from(arguments)))
        })
        .collect();
    assert!(!cases.is_empty());
    assert!(wrong.is_empty(), "{name}: {} of {} differ\n{}", wrong.len(), cases.len(), wrong.iter().take(20).cloned().collect::<Vec<_>>().join("\n"));
}

fn seconds(value: &Value) -> f64 {
    value.as_f64().unwrap_or_else(|| value.as_str().unwrap().parse().unwrap())
}

fn local(call: fn(i64) -> String) -> impl Fn(&[Value]) -> Value {
    move |args| {
        let _scope = scoped_locale(Locale::parse(args[0].as_str().unwrap()).unwrap());
        json!(call(args[1].as_i64().unwrap()))
    }
}

fn golden_folder() -> PathBuf {
    std::env::var_os("GOLDEN_DIR").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden"), PathBuf::from)
}

#[test]
fn time_text_matches_the_original() {
    let path = golden_folder().join("time-text.json");
    let cases: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    unsafe { std::env::set_var("TZ", cases["zone"][0][0].as_str().unwrap()) };
    load_catalogs(&[Locale::Ko], SERVER_CATALOGS).unwrap();

    compare(&cases, "pad2", |args| json!(pad2(args[0].as_i64().unwrap())));
    compare(&cases, "localDayStamp", local(local_day_stamp));
    compare(&cases, "localMinuteStamp", local(local_minute_stamp));
    compare(&cases, "monthDay", local(month_day));
    compare(&cases, "localDayTime", local(local_day_time));
    compare(&cases, "monthName", local(month_name));
    compare(&cases, "timerText", |args| json!(timer_text(seconds(&args[0]))));
    compare(&cases, "clockText", |args| json!(clock_text(seconds(&args[0]))));
    compare(&cases, "minuteSecond", |args| json!(minute_second(seconds(&args[0]))));
    compare(&cases, "toISO", |args| json!(to_iso(args[0].as_i64().unwrap())));
    compare(&cases, "parseISOSeconds", |args| json!(parse_iso_seconds(&args[0])));
    compare(&cases, "fromISO", |args| json!(from_iso(args[0].as_str().unwrap())));
    compare(&cases, "isoDate", |args| json!(iso_date().accepts(&args[0])));
}
