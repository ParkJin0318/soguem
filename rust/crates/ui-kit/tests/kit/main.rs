mod cases;
#[path = "../dom/html.rs"]
mod html;
#[path = "../dom/stage.rs"]
mod stage;

use std::cell::RefCell;
use std::collections::BTreeMap;

use dioxus::prelude::*;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use shared_content::A2UISurface;
use ui_kit::genui::a2ui::{A2UISurfaceView, BASIC_RENDERERS};

#[derive(Clone, Deserialize)]
struct Drawn {
    name: String,
    surface: A2UISurface,
    locked: bool,
    streaming: bool,
    html: String,
}

thread_local! {
    static SHOWN: RefCell<Option<Drawn>> = const { RefCell::new(None) };
}

fn golden<T: DeserializeOwned>(name: &str) -> T {
    let path = format!("{}/tests/golden/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).expect("골든 파일")).expect("골든 꼴")
}

fn without_seats(lines: Vec<String>) -> (Vec<String>, Vec<String>) {
    let mut seats = Vec::new();
    let lines = lines
        .into_iter()
        .map(|line| match line.split_once("--ui-i:") {
            Some((before, rest)) => {
                let end = rest.find(';').unwrap_or(rest.len());
                seats.push(rest[..end].trim().to_owned());
                format!("{before}--ui-i{}", &rest[end..])
            }
            None => line,
        })
        .collect();
    seats.sort();
    (lines, seats)
}

fn difference(name: &str, render: fn() -> Element, wanted: &str) -> Option<String> {
    let Ok(own) = std::panic::catch_unwind(|| stage::Stage::shown(render)) else { return Some(format!("== {name}\n그리다 멈춤")) };
    let ((own, own_seats), (wanted, seats)) = (without_seats(html::outline(&own)), without_seats(html::outline(&html::read(wanted))));
    if own_seats != seats {
        return Some(format!("== {name}\n떠오르는 자리 골든 {seats:?} 결과 {own_seats:?}"));
    }
    let at = (0..own.len().max(wanted.len())).find(|at| own.get(*at) != wanted.get(*at))?;
    let around = |lines: &[String]| lines[at.saturating_sub(6).min(lines.len())..(at + 4).min(lines.len())].join("\n");
    Some(format!("== {name}\n골든:\n{}\n결과:\n{}", around(&wanted), around(&own)))
}

#[test]
fn 부품과_부품_모음이_골든과_같은_마크업을_낸다() {
    let mut wanted: BTreeMap<String, String> = golden("kit");
    let cases = cases::all();
    let wrong: Vec<String> = cases
        .iter()
        .filter_map(|(name, render)| difference(name, *render, &wanted.remove(*name).unwrap_or_else(|| panic!("골든에 없는 경우 {name}"))))
        .collect();
    assert!(wanted.is_empty(), "그리지 않은 경우 {:?}", wanted.keys());
    assert!(wrong.is_empty(), "{}개 중 {}개가 다르다\n{}", cases.len(), wrong.len(), wrong.join("\n"));
}

#[test]
fn 에이전트가_보낸_화면이_골든과_같은_마크업을_낸다() {
    let wanted: Vec<Drawn> = golden("a2ui");
    let count = wanted.len();
    let wrong: Vec<String> = wanted
        .into_iter()
        .filter_map(|case| {
            let name = format!("{} locked={} streaming={}", case.name, case.locked, case.streaming);
            let html = case.html.clone();
            SHOWN.set(Some(case));
            let render = || {
                let case = SHOWN.with_borrow(|shown| shown.clone()).expect("그릴 화면");
                rsx! { A2UISurfaceView { surface: case.surface, registry: &BASIC_RENDERERS, locked: case.locked, streaming: case.streaming } }
            };
            difference(&name, render, &html)
        })
        .collect();
    assert!(wrong.is_empty(), "{count}개 중 {}개가 다르다\n{}", wrong.len(), wrong.join("\n"));
}
