use soguem_tools::app::gateway::system::DoctorCheck;
use soguem_tools::commands::system::render_checks;

fn check(name: &str, status: &str, detail: &str, hint: Option<&str>) -> DoctorCheck {
    let mut value = jskit::value!({ "name": name, "status": status, "detail": detail });
    if let Some(hint) = hint {
        value["hint"] = hint.into();
    }
    serde_json::from_value(value).unwrap()
}

fn results() -> Vec<DoctorCheck> {
    vec![
        check("runtime", "ok", "soguem 1.0.0 · darwin/arm64", None),
        check("tls", "warn", "검증 꺼짐", Some("해제하세요")),
        check("calendar.feeds", "skip", "피드 없음", None),
    ]
}

#[test]
fn 이름_폭을_맞추고_hint_는_다음_줄에_화살표로_끝에_결과_한_줄을_단다() {
    assert_eq!(
        render_checks(&results()),
        [
            "✔ runtime         soguem 1.0.0 · darwin/arm64",
            "! tls             검증 꺼짐",
            "                  → 해제하세요",
            "– calendar.feeds  피드 없음",
            "",
            "모든 검사 통과 (건너뜀 1)",
        ]
        .join("\n")
    );
}

#[test]
fn 실패가_하나라도_있으면_실패_수를_센다() {
    let mut failed = results();
    failed.push(check("paths", "fail", "x", None));
    assert!(render_checks(&failed).ends_with("✖ paths           x\n\n실패 1건 · 건너뜀 1"));
}
