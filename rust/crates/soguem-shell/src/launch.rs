use std::env;
use std::path::{Path, PathBuf};

use jskit::{Result, err};
use sha2::{Digest, Sha256};
use shared_protocol::{SERVER_APP, SERVER_BUILD_STAMP, parse_build_stamp, server_app_executable, shell_data_folder};

use crate::server_connection::{EnsureCommand, ServerLaunch};

#[derive(Clone, Debug, PartialEq)]
pub struct ShellPlace {
    pub executable: PathBuf,
    pub repo_root: PathBuf,
    pub app_data: PathBuf,
    pub soguem_home: Option<String>,
    pub server_program: Option<String>,
    pub ui_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct UiSource {
    pub dev_url: Option<String>,
    pub folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ShellLaunch {
    pub server: ServerLaunch,
    pub data_folder: PathBuf,
    pub ui: UiSource,
}

fn variable(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.is_empty())
}

fn text(path: impl AsRef<Path>) -> String {
    path.as_ref().to_string_lossy().into_owned()
}

fn app_bundle(executable: &Path) -> PathBuf {
    let bundle = executable.ancestors().find(|path| path.extension().is_some_and(|extension| extension == "app"));
    bundle.unwrap_or(Path::new("/")).to_path_buf()
}

fn bundle_build(resources: &Path, server: &str) -> Result<String> {
    let stamp = std::fs::read_to_string(resources.join("server").join(SERVER_BUILD_STAMP)).ok();
    if let Some(stamped) = stamp.as_deref().and_then(parse_build_stamp) {
        return Ok(stamped);
    }
    let digest = Sha256::digest(std::fs::read(server)?);
    Ok(digest.iter().take(6).map(|byte| format!("{byte:02x}")).collect())
}

impl ShellPlace {
    pub fn from_environment() -> Result<Self> {
        let home = variable("HOME").ok_or_else(|| err!("HOME 이 없습니다"))?;
        Ok(ShellPlace {
            executable: env::current_exe()?,
            repo_root: Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..").components().fold(PathBuf::new(), |path, part| match part {
                std::path::Component::ParentDir => path.parent().map(Path::to_path_buf).unwrap_or_default(),
                part => path.join(part),
            }),
            app_data: Path::new(&home).join("Library").join("Application Support"),
            soguem_home: variable("SOGUEM_HOME"),
            server_program: variable("SOGUEM_SERVER_BIN"),
            ui_url: variable("SOGUEM_UI_URL"),
        })
    }

    fn resources(&self) -> Option<PathBuf> {
        let resources = self.executable.parent()?.parent()?.join("Resources");
        Path::new(&bundled_server(&resources)).exists().then_some(resources)
    }

    pub fn launch(&self) -> Result<ShellLaunch> {
        let live_home = self.app_data.join("soguem");
        let resources = self.resources();
        let server = match &resources {
            Some(resources) => self.bundle_launch(resources, &live_home)?,
            None => self.repo_launch(),
        };
        let data_folder = self.app_data.join(shell_data_folder(&server.home, &text(&live_home)));
        let folder = resources.map_or_else(|| self.repo_root.join("rust").join("dist").join("ui"), |resources| resources.join("ui"));
        Ok(ShellLaunch { server, data_folder, ui: UiSource { dev_url: self.ui_url.clone(), folder } })
    }

    fn bundle_launch(&self, resources: &Path, live_home: &Path) -> Result<ServerLaunch> {
        let server = bundled_server(resources);
        let live = resources.join("live").exists();
        Ok(ServerLaunch {
            home: if live { text(live_home) } else { text(self.app_data.join("soguem-dev")) },
            bundle_build: Some(bundle_build(resources, &server)?),
            ensure: EnsureCommand { command: server, args: ["service", "ensure", "--from-bundle", &text(resources)].map(str::to_owned).to_vec() },
            helper: Some(text(resources.join("bin").join("meeting-audio"))),
            bundle: text(app_bundle(&self.executable)),
            fresh: false,
        })
    }

    fn repo_launch(&self) -> ServerLaunch {
        let beside = |name: &str| text(self.executable.with_file_name(name));
        ServerLaunch {
            home: self.soguem_home.clone().unwrap_or_else(|| text(self.app_data.join("soguem-dev"))),
            ensure: EnsureCommand {
                command: self.server_program.clone().unwrap_or_else(|| beside("soguem-server")),
                args: ["service", "ensure", "--from-repo", &text(&self.repo_root)].map(str::to_owned).to_vec(),
            },
            helper: Some(beside("meeting-audio")),
            bundle: text(app_bundle(&self.executable)),
            fresh: true,
            bundle_build: None,
        }
    }
}

fn bundled_server(resources: &Path) -> String {
    server_app_executable(&text(resources.join("bin").join(SERVER_APP.bundle)))
}
