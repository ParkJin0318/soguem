mod support;

use serde_json::json;
use ui_session::local::{
    PixelSize, active_mention_query, base64_from_bytes, bytes_from_base64, bytes_from_wire, file_name, first_line, fitted_image_size, language_for_path,
    percent_label, picker_time, pretty_json, tilde_path,
};

#[test]
fn 첫_줄만_보이고_80자를_넘으면_줄인다() {
    assert_eq!(first_line("한 줄"), "한 줄");
    assert_eq!(first_line("\n\n둘째가 첫 줄\n셋째"), "둘째가 첫 줄");
    assert_eq!(first_line(&"가".repeat(80)), "가".repeat(80));
    assert_eq!(first_line(&"가".repeat(81)), format!("{}…", "가".repeat(80)));
    assert_eq!(first_line(&"👨‍👩‍👧".repeat(81)), format!("{}…", "👨‍👩‍👧".repeat(80)));
}

#[test]
fn 퍼센트_표시() {
    assert_eq!(percent_label(0.0), "0%");
    assert_eq!(percent_label(0.004), "<1%");
    assert_eq!(percent_label(0.375), "38%");
    assert_eq!(percent_label(1.0), "100%");
}

#[test]
fn 홈은_물결로_줄이고_파일_이름은_끝_조각이다() {
    assert_eq!(tilde_path("/Users/me/work/app"), "~/work/app");
    assert_eq!(tilde_path("/Users/me"), "~");
    assert_eq!(tilde_path("/opt/tool"), "/opt/tool");
    assert_eq!(file_name("/a/b/c.ts"), "c.ts");
    assert_eq!(file_name("/a/b/"), "b");
}

#[test]
fn 그림은_비율을_지켜_창에_맞추고_실제_크기보다_키우지_않는다() {
    let size = |width, height| PixelSize { width, height };
    let bounds = size(1344.0, 764.0);
    for (natural, fitted) in [
        (size(923.0, 2000.0), size(353.0, 764.0)),
        (size(2000.0, 1250.0), size(1222.0, 764.0)),
        (size(4000.0, 1000.0), size(1344.0, 336.0)),
        (size(420.0, 280.0), size(420.0, 280.0)),
        (size(10.0, 20000.0), size(1.0, 764.0)),
        (size(0.0, 0.0), size(0.0, 0.0)),
    ] {
        assert_eq!(fitted_image_size(natural, bounds), fitted);
    }
}

#[test]
fn 고르는_패널의_시각은_짧은_상대_시각이다() {
    support::korean();
    let now = 1_700_000_000_000;
    assert_eq!(picker_time(None, now), "");
    assert_eq!(picker_time(Some(now - 3 * 60_000), now), "3분 전");
    assert_eq!(picker_time(Some(now - 2 * 3_600_000), now), "2시간 전");
    assert_eq!(picker_time(Some(now + 3 * 86_400_000), now), "3일 후");
    assert_eq!(picker_time(Some(now), now), "0초 후");
    assert_eq!(picker_time(Some(now - 300), now), "0초 전");
    assert_eq!(picker_time(Some(now - 500), now), "0초 전");
    assert_eq!(picker_time(Some(now - 1500), now), "1초 전");
}

#[test]
fn 제이슨은_키_이름순으로_편다() {
    assert_eq!(
        pretty_json(&json!({ "b": 1, "a": { "d": [2, { "z": 1, "y": 2 }], "c": null } })),
        "{\n  \"a\": {\n    \"c\": null,\n    \"d\": [\n      2,\n      {\n        \"y\": 2,\n        \"z\": 1\n      }\n    ]\n  },\n  \"b\": 1\n}"
    );
}

#[test]
fn 확장자로_언어를_고른다() {
    assert_eq!(language_for_path(Some("/a/Main.kt")), "kotlin");
    assert_eq!(language_for_path(Some("/a/view.TSX")), "tsx");
    assert_eq!(language_for_path(Some("/a/x.swift")), "swift");
    assert_eq!(language_for_path(Some("/a/Makefile")), "");
    assert_eq!(language_for_path(Some("/a/.env")), "");
    assert_eq!(language_for_path(None), "");
}

#[test]
fn 입력란_끝의_골뱅이_조각을_찾는다() {
    assert_eq!(active_mention_query("@").as_deref(), Some(""));
    assert_eq!(active_mention_query("이 파일 @src/ap").as_deref(), Some("src/ap"));
    assert_eq!(active_mention_query("줄\n@a").as_deref(), Some("a"));
    assert_eq!(active_mention_query("메일 a@b"), None);
    assert_eq!(active_mention_query("@a 뒤에 글"), None);
    assert_eq!(active_mention_query("없음"), None);
}

const BYTES: [u8; 6] = [0, 1, 2, 250, 255, 128];

#[test]
fn base64_로_갔다가_돌아온다() {
    assert_eq!(bytes_from_base64(&base64_from_bytes(&BYTES)).unwrap(), BYTES);
    let big: Vec<u8> = (0..100_000u32).map(|index| (index % 251) as u8).collect();
    assert_eq!(bytes_from_base64(&base64_from_bytes(&big)).unwrap(), big);
}

#[test]
fn 선_위의_여러_꼴을_받는다() {
    assert_eq!(bytes_from_wire(&json!(base64_from_bytes(&BYTES))).unwrap(), BYTES);
    assert_eq!(bytes_from_wire(&json!(BYTES)).unwrap(), BYTES);
    assert_eq!(bytes_from_wire(&json!({ "0": 0, "1": 1, "2": 2, "3": 250, "4": 255, "5": 128 })).unwrap(), BYTES);
    assert!(bytes_from_wire(&json!(null)).unwrap().is_empty());
}
