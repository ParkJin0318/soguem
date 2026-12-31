use feature_remote::{Admitted, GateInput, GatePolicy, Refused, gate};
use httpkit::{HeaderMap, HeaderName, Method, header_value};

const MAC: &str = "mac.tail1234.ts.net";
const LOCAL: &str = "127.0.0.1:47615";
const LOGIN: &str = "tailscale-user-login";

fn policy() -> GatePolicy {
    GatePolicy { allowed_logins: vec!["me@example.com".to_owned()], allow_localhost: true, funnel_on: false, trusted_hosts: vec![MAC.to_owned()] }
}

fn check_with(headers: &[(&str, &str)], method: Method, upgrade: bool, policy: &GatePolicy) -> Result<Admitted, Refused> {
    let headers: HeaderMap = headers.iter().map(|(name, value)| (HeaderName::from_bytes(name.as_bytes()).unwrap(), header_value(value).unwrap())).collect();
    gate(GateInput { method: &method, headers: &headers, upgrade }, policy)
}

fn check(headers: &[(&str, &str)]) -> Result<Admitted, Refused> {
    check_with(headers, Method::GET, false, &policy())
}

fn refused(result: Result<Admitted, Refused>) -> Option<u16> {
    result.err().map(|refused| refused.status)
}

#[test]
fn 모르는_호스트는_421_dns_리바인딩() {
    assert_eq!(refused(check(&[("host", "evil.example.com")])), Some(421));
}

#[test]
fn serve_로_온_허용_로그인은_들인다_대소문자를_가리지_않는다() {
    let admitted = check(&[("host", MAC), (LOGIN, "Me@Example.com")]);
    assert_eq!(admitted, Ok(Admitted { via_serve: true, login: Some("Me@Example.com".to_owned()) }));
}

#[test]
fn serve_가_host_를_127_0_0_1_로_바꿔_넘겨도_로그인_머리로_serve_임을_안다() {
    assert_eq!(refused(check(&[("host", LOCAL), (LOGIN, "other@example.com")])), Some(403));
}

#[test]
fn 로그인_머리가_없는_serve_요청_태그_기기_은_막는다() {
    assert_eq!(refused(check(&[("host", MAC), ("x-forwarded-for", "100.64.0.2")])), Some(403));
}

#[test]
fn funnel_이_켜져_있으면_허용_로그인이어도_막는다() {
    let policy = GatePolicy { funnel_on: true, ..policy() };
    assert_eq!(refused(check_with(&[("host", MAC), (LOGIN, "me@example.com")], Method::GET, false, &policy)), Some(403));
}

#[test]
fn 이_맥에서_바로_여는_접속은_설정이_허용할_때만() {
    assert_eq!(check(&[("host", LOCAL)]), Ok(Admitted { via_serve: false, login: None }));
    let policy = GatePolicy { allow_localhost: false, ..policy() };
    assert_eq!(refused(check_with(&[("host", LOCAL)], Method::GET, false, &policy)), Some(403));
}

#[test]
fn 소켓과_쓰기_요청은_origin_이_자기_주소일_때만_serve_가_host_를_바꿔도_magicdns_이름으로_알아본다() {
    let socket = |origin| check_with(&[("host", LOCAL), (LOGIN, "me@example.com"), ("origin", origin)], Method::GET, true, &policy());
    assert!(socket("https://mac.tail1234.ts.net").is_ok());
    assert_eq!(refused(socket("https://evil.example.com")), Some(403));
    let written = check_with(&[("host", LOCAL), ("origin", "http://localhost:3000")], Method::POST, false, &policy());
    assert_eq!(refused(written), Some(403));
}

#[test]
fn 읽기_요청은_origin_을_보지_않는다() {
    assert!(check(&[("host", LOCAL), ("origin", "http://localhost:3000")]).is_ok());
}
