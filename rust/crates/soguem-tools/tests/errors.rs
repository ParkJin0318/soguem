use jskit::Error;
use soguem_tools::core::errors::{
    ApiError, NamedError, api_error, app_unavailable_error, auth_error, dry_run_abort, report_error, usage_error, wt_error, wt_error_of,
};
use soguem_tools::core::io::{MemoryIOInput, Written, memory_io};

fn exit_code(error: &Error) -> i32 {
    wt_error_of(error).unwrap().exit_code
}

fn hint(error: &Error) -> Option<String> {
    wt_error_of(error).unwrap().hint.clone()
}

fn api(status: u16) -> Error {
    api_error("Confluence", status, "https://x.test/a", "", None)
}

fn written(stdout: &str, stderr: &str) -> Written {
    Written { stdout: stdout.to_owned(), stderr: stderr.to_owned() }
}

#[test]
fn 사용법_2_자격증명_3_앱_미기동_4_dry_run_멈춤_0_그_밖은_1() {
    let errors = [usage_error("x", None), auth_error("x", None), app_unavailable_error("x", None), dry_run_abort("x"), wt_error("x", None)];
    assert_eq!(errors.each_ref().map(exit_code), [2, 3, 4, 0, 1]);
}

#[test]
fn api_error_는_401_403_이면_자격증명_3_나머지는_1_이다() {
    assert_eq!([401, 403, 404, 429, 500].map(|status| exit_code(&api(status))), [3, 3, 1, 1, 1]);
}

#[test]
fn 상태마다_다음에_할_일을_고른다() {
    let of = |status| hint(&api(status));
    assert_eq!(of(401).unwrap(), "Confluence 자격증명이 없거나 만료되었습니다. `soguem auth login confluence`로 다시 등록하세요.");
    assert!(of(403).unwrap().contains("`soguem doctor`"));
    assert!(of(404).unwrap().contains("접근 권한을 확인하세요"));
    assert!(of(429).unwrap().contains("레이트 리밋"));
    assert_eq!(of(503).unwrap(), "원격 서비스 장애입니다. 잠시 후 재시도하세요.");
    assert_eq!(of(400), None);
    assert_eq!(hint(&api_error("Confluence", 400, "https://x.test", "", Some("직접 준 안내"))).unwrap(), "직접 준 안내");
}

#[test]
fn 메시지는_토큰류_쿼리를_가린_주소와_600_자로_자른_본문이다() {
    let error = api_error("Confluence", 500, "https://x.test/a?token=abc", &"가".repeat(700), None);
    assert_eq!(error.message(), format!("Confluence API 500 — https://x.test/a?token=%C2%ABredacted%C2%BB\n{}…", "가".repeat(600)));
    let error = error.downcast_ref::<ApiError>().unwrap();
    assert_eq!(
        (error.service.as_str(), error.status, error.url.as_str(), jskit::text::len(&error.body)),
        ("Confluence", 500, "https://x.test/a?token=abc", 700)
    );
}

#[test]
fn wt_error_는_error_hint_두_줄을_stderr_에_쓰고_그_종료_코드를_돌려준다() {
    let io = memory_io(MemoryIOInput::default());
    assert_eq!(report_error(&auth_error("토큰 없음", Some("login 하세요")), io.as_ref()), 3);
    assert_eq!(io.written(), written("", "error: 토큰 없음\nhint:  login 하세요\n"));
}

#[test]
fn dry_run_멈춤은_오류가_아니라_stdout_에_쓰고_0_이다() {
    let io = memory_io(MemoryIOInput::default());
    assert_eq!(report_error(&dry_run_abort("--confirm 을 붙이면 실행합니다"), io.as_ref()), 0);
    assert_eq!(io.written(), written("--confirm 을 붙이면 실행합니다\n", ""));
}

#[test]
fn 모르는_오류는_이름과_메시지를_쓰고_1_이다() {
    let io = memory_io(MemoryIOInput::default());
    assert_eq!(report_error(&jskit::err!("터짐"), io.as_ref()), 1);
    assert!(io.written().stderr.starts_with("error: Error: 터짐\n"));
}

#[test]
fn 스택이_빈_오류도_이름과_메시지를_쓴다_빈_error_한_줄로_끝나지_않게() {
    let io = memory_io(MemoryIOInput::default());
    let timeout: Error = NamedError::new("TimeoutError", "The operation timed out.").into();
    assert_eq!(report_error(&timeout, io.as_ref()), 1);
    assert_eq!(io.written().stderr, "error: TimeoutError: The operation timed out.\n");
}
