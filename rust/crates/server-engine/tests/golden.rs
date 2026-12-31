use std::path::Path;

use serde_json::{Value, json};
use server_engine::*;

fn golden(name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn compare(cases: &Value, call: impl Fn(&[Value]) -> Vec<Value>) {
    let cases = cases.as_array().unwrap();
    assert!(!cases.is_empty());
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|case| {
            let case = case.as_array().unwrap();
            let found = call(case);
            let expected = &case[case.len() - found.len()..];
            (found != expected).then(|| format!("{} -> {}, expected {}", case[0], json!(found), json!(expected)))
        })
        .collect();
    assert!(wrong.is_empty(), "{} of {} differ\n{}", wrong.len(), cases.len(), wrong.iter().take(20).cloned().collect::<Vec<_>>().join("\n"));
}

fn bits(flags: &[bool]) -> String {
    flags.iter().map(|flag| if *flag { '1' } else { '0' }).collect()
}

#[test]
fn 셸_명령의_판정이_원본과_같다() {
    compare(&golden("shell"), |case| {
        let command = case[0].as_str().unwrap();
        let flags = bits(&[has_gh_send(command), has_desktop_action(command), has_browser_action(command)]);
        let confirmed = match confirmed_soguem_call(command) {
            Some(ConfirmedCall::External) => 'e',
            Some(ConfirmedCall::Local) => 'l',
            None => 'n',
        };
        vec![json!(format!("{flags}{confirmed}"))]
    });
}

#[test]
fn 셸_명령의_낱말과_히어독이_원본과_같다() {
    compare(&golden("words"), |case| {
        let command = case[0].as_str().unwrap();
        let segments = shell_segments(command).map(|segments| {
            segments
                .iter()
                .map(|segment| json!([segment.words, bits(&segment.expanded), segment.end.map(String::from).unwrap_or_default()]))
                .collect::<Vec<_>>()
        });
        vec![json!(segments), json!(without_literal_heredocs(command))]
    });
}

#[test]
fn 파일_이름_순위와_시작_시각이_원본과_같다() {
    let misc = golden("misc");
    let paths: Vec<String> = serde_json::from_value(misc["paths"].clone()).unwrap();
    compare(&misc["rank"], |case| {
        let limit = case[1].as_u64().map(|limit| limit as usize);
        vec![json!(FileMention::rank(case[0].as_str().unwrap(), &paths, limit))]
    });
    compare(&misc["proc"], |case| vec![json!(ClaudeSessionRegistry::parse_proc_start(case[0].as_str().unwrap()))]);
}
