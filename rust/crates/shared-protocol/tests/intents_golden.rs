mod support;

use std::collections::BTreeSet;

use jskit::json::{equals, stringify};
use serde_json::{Map, Value};
use shared_protocol::IntentSpec;
use shared_protocol::intents::intent_specs;
use support::{expanded, golden};
use zodlite::SchemaError;

const FILES: [&str; 3] = ["intents-sessions", "intents-tools", "intents-app"];

fn cases() -> Map<String, Value> {
    FILES.iter().flat_map(|name| golden(name)).collect()
}

fn paths(error: &SchemaError) -> Value {
    let mut out: Vec<String> = Vec::new();
    for at in error.issues.iter().map(|issue| issue.at()) {
        if !at.is_empty() && !out.contains(&at) {
            out.push(at);
        }
    }
    out.into()
}

fn check(spec: &IntentSpec, case: &Value, wrong: &mut Vec<String>) {
    let (sent, accepted, expected) = (&case[0], case[1] == true, &case[2]);
    let sent = sent.get("$absent").is_none().then(|| sent.clone());
    let empty = Value::Object(Map::new());
    let ignores_arguments = matches!((spec.parse)(Some(serde_json::json!({ "없는칸": 1 }))), Ok(value) if value == empty);
    let mut differs = |what: &str, found: String| {
        wrong.push(format!(
            "{} {what} {}\n  나온 값 {found}\n  바른 값 {accepted} {expected}",
            spec.name,
            sent.as_ref().map_or_else(|| "없음".to_owned(), stringify)
        ));
    };
    let schema = match (spec.schema)() {
        Some(schema) => schema.parse_present(sent.clone()),
        None => Ok(sent.clone()),
    };
    match &schema {
        Ok(value) if !accepted => differs("틀이 받았다", format!("{value:?}")),
        Ok(value) if stringify(&value.clone().unwrap_or(Value::Null)) != stringify(expected) => differs("틀의 값이 다르다", format!("{value:?}")),
        Err(error) if accepted || paths(error) != *expected => differs("틀이 거절했다", format!("{error:?}")),
        _ => {}
    }
    match (spec.parse)(sent.clone()) {
        Ok(value) if !accepted => differs("인자로 받았다", stringify(&value)),
        Err(error) if accepted => differs("인자로 읽지 못했다", format!("{error:?}")),
        Ok(value) if expected.is_object() && !equals(&value, expected) && !(ignores_arguments && value == empty) => differs("인자가 다르다", stringify(&value)),
        _ => {}
    }
}

#[test]
fn 의도_이름이_서버가_등록하는_이름과_같다() {
    let names = golden("names");
    let expected: BTreeSet<&str> = names["intents"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let found: BTreeSet<&str> = intent_specs().map(|spec| spec.name).collect();
    assert_eq!(found.difference(&expected).collect::<Vec<_>>(), Vec::<&&str>::new(), "원본에 없는 이름");
    assert_eq!(expected.difference(&found).collect::<Vec<_>>(), Vec::<&&str>::new(), "빠진 이름");
    assert_eq!(intent_specs().count(), found.len());
}

#[test]
fn 의도_인자를_원본과_같이_받고_거절한다() {
    let cases = cases();
    let mut wrong = Vec::new();
    let (mut total, mut failed) = (0, 0);
    for spec in intent_specs() {
        let Some(cases) = cases.get(spec.name) else { continue };
        let mut own = Vec::new();
        for case in cases.as_array().unwrap() {
            total += 1;
            check(spec, &expanded(case), &mut own);
        }
        failed += own.len();
        wrong.extend(own.into_iter().take(3));
    }
    assert!(total > 4000);
    assert!(wrong.is_empty(), "{total}개 가운데 {failed}개가 다르다\n{}", wrong.iter().take(40).cloned().collect::<Vec<_>>().join("\n"));
}
