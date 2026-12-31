use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use shared_base::Locale;
use shared_base::locales::{UI_CATALOGS, load_catalogs};
use view_remote::{RemoteFormPatch, checks, clock, last_seen, pair_url, qr_code, qr_svg, split_logins};

fn golden() -> Value {
    let path = format!("{}/tests/golden/remote.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn list<'a>(value: &'a Value, name: &str) -> &'a [Value] {
    value[name].as_array().unwrap()
}

#[test]
fn 큐알은_npm_qrcode_와_같은_판과_마스크와_그림을_낸다() {
    let golden = golden();
    for case in list(&golden, "codes") {
        let text = case["text"].as_str().unwrap();
        let code = qr_code(text).unwrap();
        let svg = qr_svg(text).unwrap();
        let seen = json!([
            code.version().value(),
            code.mask().value(),
            code.size(),
            Sha256::digest(&svg).iter().map(|byte| format!("{byte:02x}")).collect::<String>()
        ]);
        assert_eq!(seen, json!([case["version"], case["mask"], case["size"], case["hash"]]), "{text:?}");
        if let Some(expected) = case.get("svg") {
            assert_eq!(svg, expected.as_str().unwrap());
        }
    }
    for case in list(&golden, "refused") {
        assert_eq!(qr_svg(case["text"].as_str().unwrap()).is_none(), case["refused"].as_bool().unwrap());
    }
}

#[test]
fn 등록_코드를_주소에_싣는다() {
    for case in list(&golden(), "links") {
        assert_eq!(pair_url(case["base"].as_str().unwrap(), case["code"].as_str()), case["url"].as_str().unwrap(), "{case}");
    }
}

#[test]
fn 시각과_점검_줄은_원본과_같다() {
    unsafe { std::env::set_var("TZ", "Asia/Seoul") };
    load_catalogs(&[Locale::Ko], UI_CATALOGS).unwrap();
    let golden = golden();
    for (locale, cases) in golden["texted"].as_object().unwrap() {
        let _scope = shared_base::scoped_locale(serde_json::from_value(json!(locale)).unwrap());
        for case in list(cases, "stamps") {
            let iso = case["iso"].as_str().unwrap();
            assert_eq!(json!([clock(iso), last_seen(iso)]), json!([case["clock"], case["seen"]]), "{locale} {iso}");
        }
        for case in list(cases, "checks") {
            let status = serde_json::from_value(case["status"].clone()).unwrap();
            assert_eq!(serde_json::to_value(checks(&status)).unwrap(), case["checks"], "{locale} {}", case["status"]);
        }
    }
}

#[test]
fn 로그인_목록은_쉼표로_나누고_바꾼_값만_싣는다() {
    assert_eq!(split_logins(" a@b.c , ,\u{a0}d@e.f"), ["a@b.c", "", "d@e.f"]);
    assert_eq!(split_logins(""), [""]);
    let patch = RemoteFormPatch { remote_allow_localhost: Some(false), ..RemoteFormPatch::default() };
    assert_eq!(serde_json::to_value(patch).unwrap(), json!({ "remoteAllowLocalhost": false }));
}
