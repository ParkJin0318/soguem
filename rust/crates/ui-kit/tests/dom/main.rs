mod cases;
mod html;
mod stage;

use std::collections::BTreeMap;
use std::sync::Once;

use dioxus::prelude::*;

static ZONE: Once = Once::new();

fn golden(name: &str) -> BTreeMap<String, String> {
    let path = format!("{}/tests/golden/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).expect("골든 파일")).expect("골든 꼴")
}

fn first_difference(own: &[String], wanted: &[String]) -> Option<String> {
    let at = (0..own.len().max(wanted.len())).find(|at| own.get(*at) != wanted.get(*at))?;
    let around = |lines: &[String]| lines[at.saturating_sub(4).min(lines.len())..(at + 3).min(lines.len())].join("\n");
    Some(format!("골든:\n{}\n결과:\n{}", around(wanted), around(own)))
}

fn check(name: &str, cases: Vec<(&'static str, fn() -> Element)>) {
    ZONE.call_once(|| unsafe { std::env::set_var("TZ", "Asia/Seoul") });
    let mut golden = golden(name);
    let mut wrong = Vec::new();
    for (case, render) in &cases {
        let wanted = golden.remove(*case).unwrap_or_else(|| panic!("골든에 없는 경우 {case}"));
        match std::panic::catch_unwind(|| stage::Stage::shown(*render)) {
            Ok(own) => {
                wrong.extend(first_difference(&html::outline(&own), &html::outline(&html::read(&wanted))).map(|difference| format!("== {case}\n{difference}")))
            }
            Err(_) => wrong.push(format!("== {case}\n그리다 멈춤")),
        }
    }
    assert!(golden.is_empty(), "그리지 않은 경우 {:?}", golden.keys());
    assert!(wrong.is_empty(), "{}개 중 {}개가 다르다\n{}", cases.len(), wrong.len(), wrong.join("\n"));
}

#[test]
fn 배치와_표시와_목록이_골든과_같은_마크업을_낸다() {
    check("dom-1", cases::first());
}

#[test]
fn 대화와_폼과_표가_골든과_같은_마크업을_낸다() {
    check("dom-2", cases::second());
}
