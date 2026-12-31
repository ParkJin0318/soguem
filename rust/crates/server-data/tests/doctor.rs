#[path = "support/env.rs"]
mod env_support;

use env_support::Env;
use jskit::rt;
use server_data::integrations::core::doctor::{CheckResult, CheckStatus, check_tools, run_doctor};

fn results() -> Vec<CheckResult> {
    rt::run(run_doctor(Some("env")))
}

fn found(name: &str) -> CheckResult {
    results().into_iter().find(|result| result.name == name).unwrap()
}

#[test]
fn 런타임_프록시_ca_경로_도구_다섯을_이_순서로_보고_실패가_없다() {
    let _env = Env::sandbox();
    let results = results();
    let names: Vec<&str> = results.iter().map(|result| result.name.as_str()).collect();
    assert_eq!(names, ["runtime", "proxy", "tls", "paths", "tools"]);
    for result in &results {
        assert!([CheckStatus::Ok, CheckStatus::Warn].contains(&result.status), "{result:?}");
        assert_ne!(result.detail, "");
    }
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    assert_eq!(results[0].detail, format!("soguem {} · darwin/{arch}", env!("CARGO_PKG_VERSION")));
}

#[test]
fn 도구는_서버가_찾는_path_로_보고_없으면_실패_대신_그_도구가_드는_커맨드를_경고로_알린다() {
    let all = CheckResult { name: "tools".into(), status: CheckStatus::Ok, detail: "git · gh · uv · pandoc (서버의 PATH)".into(), hint: None };
    assert_eq!(check_tools(Some(&|_| true)), all);
    let missing = check_tools(Some(&|name| name != "uv" && name != "gh"));
    assert_eq!(missing.status, CheckStatus::Warn);
    assert_eq!(missing.detail, "서버의 PATH 에 없음: gh(Git 탭의 GitHub 클론), uv(wiki extract·transcribe·add·setup)");
    assert!(missing.hint.unwrap().contains("~/.local/bin·/opt/homebrew/bin·/usr/local/bin"));
}

#[test]
fn 경로는_캐시_폴더를_보인다() {
    let env = Env::sandbox();
    assert_eq!(found("paths").detail, format!("cache={}", env.cache));
}

#[test]
fn 캐시_폴더를_만들_수_없으면_경로가_실패하고_home_xdg_를_보라고_한다() {
    let mut env = Env::sandbox();
    let file = format!("{}/not-a-dir", env.cache);
    std::fs::create_dir_all(&env.cache).unwrap();
    std::fs::write(&file, "").unwrap();
    env.set("SOGUEM_CLI_CACHE_DIR", Some(&format!("{file}/cache")));
    let paths = found("paths");
    assert_eq!(paths.status, CheckStatus::Fail);
    assert!(paths.detail.starts_with("캐시 디렉터리를 만들 수 없습니다:"), "{}", paths.detail);
    assert!(paths.hint.unwrap().contains("XDG_CACHE_HOME"));
}

#[test]
fn 프록시는_https_proxy_가_있으면_그_값을_없으면_직접_연결이라고_보인다() {
    let mut env = Env::sandbox();
    env.set("HTTPS_PROXY", None);
    env.set("https_proxy", None);
    assert_eq!(found("proxy").detail, "HTTPS_PROXY 미설정 (직접 연결)");
    env.set("https_proxy", Some("http://proxy.test:8080"));
    assert_eq!(found("proxy").detail, "HTTPS_PROXY=http://proxy.test:8080");
}

#[test]
fn node_tls_reject_unauthorized_가_0_이면_ca_와_상관없이_경고하고_끄라고_한다() {
    let mut env = Env::sandbox();
    env.set("NODE_TLS_REJECT_UNAUTHORIZED", Some("0"));
    let tls = found("tls");
    assert_eq!((tls.status, tls.detail.as_str()), (CheckStatus::Warn, "NODE_TLS_REJECT_UNAUTHORIZED=0 — 인증서 검증이 꺼져 있습니다"));
    assert!(tls.hint.unwrap().contains("해제하세요"));
}
