use jskit::string_enum;
use serde::{Deserialize, Serialize};
use soguem_tools::core::paths::cache_dir;

use super::tls::ca_summary;
use crate::process_runner::{is_executable_file, user_tool_path};
use crate::sys::env;

string_enum! {
    pub enum CheckStatus {
        Ok = "ok",
        Warn = "warn",
        Fail = "fail",
        Skip = "skip",
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl CheckResult {
    fn new(name: &str, status: CheckStatus, detail: impl Into<String>) -> Self {
        CheckResult { name: name.to_owned(), status, detail: detail.into(), hint: None }
    }

    fn hint(self, hint: &str) -> Self {
        CheckResult { hint: Some(hint.to_owned()), ..self }
    }
}

pub async fn run_doctor(only: Option<&str>) -> Vec<CheckResult> {
    if only.is_some_and(|group| !group.is_empty() && group != "env") {
        return Vec::new();
    }
    vec![check_runtime(), check_proxy(), check_ca(), check_paths(), check_tools(None)]
}

fn check_runtime() -> CheckResult {
    let platform = if cfg!(target_os = "macos") { "darwin" } else { std::env::consts::OS };
    let arch = match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    };
    CheckResult::new("runtime", CheckStatus::Ok, format!("soguem {} · {platform}/{arch}", env!("CARGO_PKG_VERSION")))
}

fn check_proxy() -> CheckResult {
    let filled = |name: &str| env(name).filter(|value| !value.is_empty());
    let detail = match filled("HTTPS_PROXY").or_else(|| filled("https_proxy")) {
        None => "HTTPS_PROXY 미설정 (직접 연결)".to_owned(),
        Some(proxy) => format!("HTTPS_PROXY={proxy}"),
    };
    CheckResult::new("proxy", CheckStatus::Ok, detail)
}

fn check_ca() -> CheckResult {
    let summary = ca_summary();
    if env("NODE_TLS_REJECT_UNAUTHORIZED").as_deref() == Some("0") {
        return CheckResult::new("tls", CheckStatus::Warn, "NODE_TLS_REJECT_UNAUTHORIZED=0 — 인증서 검증이 꺼져 있습니다")
            .hint("soguem는 시스템이 신뢰하는 CA를 직접 실어 보내므로 이 값은 필요 없습니다. 해제하세요.");
    }
    if summary.total == 0 {
        let (status, detail) = if env("SOGUEM_CLI_CA_AUTO").as_deref() == Some("0") {
            (CheckStatus::Warn, "SOGUEM_CLI_CA_AUTO=0 — CA 자동 수집이 꺼져 있습니다 (기본 신뢰 목록만 사용)")
        } else {
            (CheckStatus::Ok, "추가 CA 없음 (기본 신뢰 목록만 사용)")
        };
        return CheckResult::new("tls", status, detail).hint("사내 프록시 환경이라면 `SOGUEM_CLI_CA_BUNDLE=<CA 번들 경로>`로 직접 지정하세요.");
    }
    let sources: Vec<String> = summary.sources.iter().map(|source| format!("{}({})", shorten_ca_label(&source.label), source.count)).collect();
    CheckResult::new("tls", CheckStatus::Ok, format!("CA {}개 · {}", summary.total, sources.join(" + ")))
}

fn shorten_ca_label(label: &str) -> String {
    match env("HOME").filter(|home| !home.is_empty()).and_then(|home| label.strip_prefix(&home)) {
        Some(rest) => format!("~{rest}"),
        None => label.to_owned(),
    }
}

fn check_paths() -> CheckResult {
    match cache_dir() {
        Ok(folder) => CheckResult::new("paths", CheckStatus::Ok, format!("cache={folder}")),
        Err(error) => CheckResult::new("paths", CheckStatus::Fail, format!("캐시 디렉터리를 만들 수 없습니다: Error: {error}"))
            .hint("HOME 권한 또는 XDG_CACHE_HOME 설정을 확인하세요."),
    }
}

const TOOLS: [(&str, &str); 4] =
    [("git", "wiki check·verify·hook"), ("gh", "Git 탭의 GitHub 클론"), ("uv", "wiki extract·transcribe·add·setup"), ("pandoc", "wiki add 의 docx")];

pub fn which(name: &str, path: &str) -> Option<String> {
    if name.contains('/') {
        return is_executable_file(name).then(|| name.to_owned());
    }
    path.split(':').filter(|folder| !folder.is_empty()).map(|folder| format!("{folder}/{name}")).find(|file| is_executable_file(file))
}

pub fn check_tools(found: Option<&dyn Fn(&str) -> bool>) -> CheckResult {
    let missing: Vec<String> = TOOLS
        .iter()
        .filter(|(name, _)| !found.map_or_else(|| which(name, &user_tool_path(None)).is_some(), |found| found(name)))
        .map(|(name, uses)| format!("{name}({uses})"))
        .collect();
    if missing.is_empty() {
        return CheckResult::new("tools", CheckStatus::Ok, format!("{} (서버의 PATH)", TOOLS.map(|(name, _)| name).join(" · ")));
    }
    CheckResult::new("tools", CheckStatus::Warn, format!("서버의 PATH 에 없음: {}", missing.join(", ")))
        .hint("서버는 셸의 PATH 대신 ~/.local/bin·/opt/homebrew/bin·/usr/local/bin 을 더해 찾습니다. 다른 자리에 깔았다면 그 가운데 한 곳에 링크하세요.")
}
