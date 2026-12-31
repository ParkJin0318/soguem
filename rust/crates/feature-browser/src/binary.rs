use jskit::text;
use server_data::{is_executable_file, sys};
use sha1::{Digest, Sha1};

pub const AGENT_BROWSER_VERSION: &str = "0.45.0";

const RELEASE: &str = "https://github.com/vercel-labs/agent-browser/releases/download/v0.45.0";

const EXECUTABLE: &str = "agent-browser";
const CHROME_APP: &str = "Google Chrome for Testing.app";

#[derive(Clone, Debug, PartialEq)]
pub struct BrowserArchive {
    pub url: String,
    pub sha256: &'static str,
}

pub fn process_arch() -> &'static str {
    match std::env::consts::ARCH {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        other => other,
    }
}

pub fn browser_archive(arch: &str) -> Option<BrowserArchive> {
    let (file, sha256) = match arch {
        "arm64" => ("agent-browser-darwin-arm64", "bdd665cddefcc61488e0ffe383d7aee33d47b7a6b5b36dc75ae10d1e827826f7"),
        "x64" => ("agent-browser-darwin-x64", "4696167af4c90394c1cd1da78d461f39bd074d3e0d686ac57cf67b29e28b2171"),
        _ => return None,
    };
    Some(BrowserArchive { url: format!("{RELEASE}/{file}"), sha256 })
}

pub fn browser_tool_directory(data_directory: &str) -> String {
    sys::join(&[data_directory, "tools", "agent-browser", AGENT_BROWSER_VERSION])
}

pub fn browser_binary(data_directory: &str) -> Option<String> {
    Some(sys::join(&[&browser_tool_directory(data_directory), EXECUTABLE])).filter(|binary| is_executable_file(binary))
}

pub fn browser_state_root(data_directory: &str) -> String {
    sys::join(&[data_directory, "agent-browser"])
}

pub fn browser_home(data_directory: &str) -> String {
    sys::join(&[&browser_state_root(data_directory), "home"])
}

pub fn browser_profile(data_directory: &str) -> String {
    sys::join(&[&browser_state_root(data_directory), "profile"])
}

pub fn browser_chrome(data_directory: &str) -> Option<String> {
    let root = sys::join(&[&browser_home(data_directory), ".agent-browser", "browsers"]);
    let mut names: Vec<String> = sys::read_dir(&root).ok()?.into_iter().filter(|name| name.starts_with("chrome-")).collect();
    names.sort_by(|a, b| text::compare(b, a));
    names.iter().map(|name| sys::join(&[&root, name, CHROME_APP, "Contents", "MacOS", "Google Chrome for Testing"])).find(|binary| sys::exists(binary))
}

pub(crate) fn sha1_hex(source: &str) -> String {
    Sha1::digest(source.as_bytes()).iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn browser_socket_directory(data_directory: &str) -> String {
    let tag = &sha1_hex(data_directory)[..8];
    let preferred = sys::join(&[&sys::tmpdir(), &format!("soguem-ab-{tag}")]);
    if text::len(&preferred) <= 80 {
        return preferred;
    }
    let user = unsafe { libc::getuid() };
    sys::join(&["/tmp", &format!("soguem-ab-{user}-{tag}")])
}
