use server_data::{is_executable_file, sys};

pub const AGENT_DESKTOP_VERSION: &str = "1.3.1";

const RELEASE: &str = "https://github.com/vercel-labs/agent-desktop/releases/download/v1.3.1";

const EXECUTABLE: &str = "agent-desktop";
const HELPER: &str = "agent-desktop-macos-helper";

#[derive(Clone, Debug, PartialEq)]
pub struct DesktopArchive {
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

pub fn desktop_archive(arch: &str) -> Option<DesktopArchive> {
    let (target, sha256) = match arch {
        "arm64" => ("aarch64-apple-darwin", "9b7b7cfc74892eab46c2c85d6cb7dc4863bf8dab0a222cfcfb8ae4604c69c86c"),
        "x64" => ("x86_64-apple-darwin", "469da10cfb68928c58caff88b92b30526e0ca895ac06bc86b7f533b1d9b309b3"),
        _ => return None,
    };
    Some(DesktopArchive { url: format!("{RELEASE}/agent-desktop-v{AGENT_DESKTOP_VERSION}-{target}.tar.gz"), sha256 })
}

pub fn desktop_tool_directory(data_directory: &str) -> String {
    sys::join(&[data_directory, "tools", "agent-desktop", AGENT_DESKTOP_VERSION])
}

pub fn desktop_binary(data_directory: &str) -> Option<String> {
    let directory = desktop_tool_directory(data_directory);
    let binary = sys::join(&[&directory, EXECUTABLE]);
    (is_executable_file(&binary) && sys::exists(&sys::join(&[&directory, HELPER]))).then_some(binary)
}

pub fn desktop_state_root(data_directory: &str) -> String {
    sys::join(&[data_directory, "agent-desktop"])
}
