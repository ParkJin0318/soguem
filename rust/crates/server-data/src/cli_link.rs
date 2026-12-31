use serde::{Deserialize, Serialize};

use jskit::Result;

use crate::sys::{basename, dirname, homedir, join, lstat, mkdir_all, read_bytes, read_link, remove_file, rename, resolve, symlink};

pub fn terminal_cli_path(home: Option<&str>) -> String {
    join(&[&home.map_or_else(homedir, str::to_owned), ".local", "bin", "soguem"])
}

const CLI_MARKS: [&str; 3] = ["/$bunfs/root/soguem", "SOGUEM_CLI_PROXY_FIXED", "x-soguem-protocol"];

jskit::string_enum! {
    pub enum CliLinkState { Linked = "linked", Missing = "missing", Stale = "stale", Blocked = "blocked" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliLinkStatus {
    pub path: String,
    pub target: String,
    pub state: CliLinkState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliLinkResult {
    pub path: String,
    pub target: String,
    pub state: CliLinkState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub found: Option<String>,
    pub changed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
}

pub fn cli_link_status(path: &str, target: &str) -> Result<CliLinkStatus> {
    let status = |state, found: Option<String>| CliLinkStatus { path: path.to_owned(), target: target.to_owned(), state, found };
    let Ok(entry) = lstat(path) else { return Ok(status(CliLinkState::Missing, None)) };
    if entry.is_symlink() {
        let pointed = read_link(path)?;
        if resolve(&[&dirname(path), &pointed]) == resolve(&[target]) {
            return Ok(status(CliLinkState::Linked, None));
        }
        let state = if basename(&pointed) == "soguem" { CliLinkState::Stale } else { CliLinkState::Blocked };
        return Ok(status(state, Some(format!("링크 → {pointed}"))));
    }
    if entry.is_file() && bundled_cli(path) {
        return Ok(status(CliLinkState::Stale, Some("옛 설치 스크립트가 복사한 실행 파일".to_owned())));
    }
    let found = if entry.is_dir() { "폴더" } else { "soguem CLI 가 아닌 파일" };
    Ok(status(CliLinkState::Blocked, Some(found.to_owned())))
}

fn bundled_cli(path: &str) -> bool {
    let Ok(bytes) = read_bytes(path) else { return false };
    CLI_MARKS.iter().all(|mark| bytes.windows(mark.len()).any(|window| window == mark.as_bytes()))
}

fn link_through(staging: &str, path: &str, target: &str) -> Result<()> {
    mkdir_all(&dirname(path))?;
    remove_file(staging)?;
    symlink(target, staging)?;
    rename(staging, path)
}

pub fn sync_cli_link(path: &str, target: &str) -> Result<CliLinkResult> {
    let CliLinkStatus { path: at, target: to, state, found } = cli_link_status(path, target)?;
    if matches!(state, CliLinkState::Linked | CliLinkState::Blocked) {
        return Ok(CliLinkResult { path: at, target: to, state, found, changed: false, failed: None });
    }
    let staging = join(&[&dirname(path), &format!(".soguem.{}", std::process::id())]);
    match link_through(&staging, path, target) {
        Ok(()) => Ok(CliLinkResult { path: at, target: to, state: CliLinkState::Linked, found: None, changed: true, failed: None }),
        Err(error) => {
            remove_file(&staging)?;
            Ok(CliLinkResult { path: at, target: to, state, found, changed: false, failed: Some(error.message()) })
        }
    }
}
