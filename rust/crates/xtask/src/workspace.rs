use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use jskit::{Result, Value, bail, err};
use sha2::{Digest, Sha256};
use tokio::process::Command;

pub const WASM: &str = "wasm32-unknown-unknown";
const LANES: &str = "SOGUEM_LANES";

pub fn rust_folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2).unwrap_or(Path::new("/")).to_path_buf()
}

pub fn repo_folder() -> PathBuf {
    rust_folder().parent().unwrap_or(Path::new("/")).to_path_buf()
}

pub fn crate_folder(package: &str) -> PathBuf {
    rust_folder().join("crates").join(package)
}

pub fn hash(content: &[u8]) -> String {
    Sha256::digest(content).iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn short_hash(content: &[u8]) -> String {
    hash(content)[..12].to_owned()
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|error| err!("{} 를 읽지 못했습니다: {error}", path.display()))
}

pub fn read_text(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).map_err(|error| err!("{} 를 읽지 못했습니다: {error}", path.display()))
}

pub fn write(path: &Path, content: impl AsRef<[u8]>) -> Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, content).map_err(|error| err!("{} 를 쓰지 못했습니다: {error}", path.display()))
}

pub fn files_under(folder: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).map_err(|error| err!("{} 를 읽지 못했습니다: {error}", folder.display()))? {
            let entry = entry?;
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

pub async fn run(program: impl AsRef<OsStr>, args: impl IntoIterator<Item = impl AsRef<OsStr>>, variables: &[(&str, &Path)]) -> Result<()> {
    let name = Path::new(program.as_ref()).file_name().unwrap_or_default().to_string_lossy().into_owned();
    let output = Command::new(program)
        .args(args)
        .envs(variables.iter().copied())
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|error| err!("{name} 를 실행하지 못했습니다: {error}"))?;
    if !output.status.success() {
        bail!("{name} 가 실패했습니다({})\n{}{}", output.status, String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    }
    Ok(())
}

pub fn cargo() -> Command {
    let mut command = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(rust_folder()).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::inherit()).kill_on_drop(true);
    command
}

pub async fn cargo_output(mut command: Command) -> Result<Output> {
    let failed = |error| err!("cargo 를 실행하지 못했습니다: {error}");
    command.spawn().map_err(failed)?.wait_with_output().await.map_err(failed)
}

pub struct Build<'a> {
    pub package: &'a str,
    pub target: Option<&'a str>,
    pub profile: &'a str,
    pub lane: &'a str,
}

impl Build<'_> {
    pub async fn executable(&self) -> Result<PathBuf> {
        let mut command = cargo();
        command.args(["build", "--message-format=json-render-diagnostics", "--package", self.package, "--profile", self.profile]);
        if std::env::var_os("CI").is_none() {
            command.arg("--quiet");
        }
        if let Some(target) = self.target {
            command.args(["--target", target]);
        }
        if let Some(lanes) = std::env::var_os(LANES) {
            command.env("CARGO_TARGET_DIR", Path::new(&lanes).join(self.lane));
        }
        let output = cargo_output(command).await?;
        if !output.status.success() {
            bail!("{} 빌드가 실패했습니다", self.package);
        }
        built_executable(&String::from_utf8_lossy(&output.stdout), self.package).ok_or_else(|| err!("{} 빌드가 실행본을 남기지 않았습니다", self.package))
    }
}

pub fn built_executable(messages: &str, package: &str) -> Option<PathBuf> {
    messages
        .lines()
        .filter_map(jskit::json::parse)
        .filter(|message| message["reason"] == "compiler-artifact" && message["target"]["name"] == package)
        .filter_map(|message: Value| message["executable"].as_str().map(PathBuf::from))
        .next_back()
}

pub fn size_text(bytes: u64) -> String {
    let kilobytes = bytes as f64 / 1000.0;
    if kilobytes < 1000.0 { format!("{kilobytes:.2} kB") } else { format!("{:.2} MB", kilobytes / 1000.0) }
}
