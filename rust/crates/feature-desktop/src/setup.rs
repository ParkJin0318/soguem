use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use indexmap::IndexMap;
use jskit::{Result, bail, json};
use shared_base::t;

use crate::binary::{AGENT_DESKTOP_VERSION, desktop_archive, desktop_binary, desktop_state_root, desktop_tool_directory, process_arch};
use crate::permissions::permission_holder;

const SETUP_SCRIPT: &str = include_str!("../resources/setup-desktop.sh");
const ACCESS_TIMEOUT: Duration = Duration::from_millis(3000);
const DRAIN_TIMEOUT: Duration = Duration::from_millis(500);

jskit::string_enum! {
    pub enum DesktopSetup { Desktop = "desktop", DesktopAccess = "desktopAccess" }
}

pub fn is_desktop_setup(id: &str) -> bool {
    DesktopSetup::parse(id).is_some()
}

#[derive(Clone, Debug, PartialEq)]
pub struct DesktopSetupCommand {
    pub executable: String,
    pub args: Vec<String>,
    pub environment: IndexMap<String, String>,
}

pub fn desktop_setup_command(id: DesktopSetup, data_directory: &str) -> Result<DesktopSetupCommand> {
    if id == DesktopSetup::DesktopAccess {
        let Some(binary) = desktop_binary(data_directory) else { bail!("{}", t!("agent-desktop is missing. Install it first.")) };
        return Ok(DesktopSetupCommand {
            executable: binary,
            args: vec!["permissions".to_owned(), "--guide".to_owned()],
            environment: IndexMap::from([("AGENT_DESKTOP_HOME".to_owned(), desktop_state_root(data_directory))]),
        });
    }
    let Some(archive) = desktop_archive(process_arch()) else {
        bail!("{}", t!("There's no agent-desktop release for this Mac's architecture ({arch}).", arch = process_arch()));
    };
    Ok(DesktopSetupCommand {
        executable: "/bin/bash".to_owned(),
        args: vec!["-c".to_owned(), SETUP_SCRIPT.to_owned()],
        environment: [
            ("AD_URL", archive.url),
            ("AD_SHA256", archive.sha256.to_owned()),
            ("AD_DIR", desktop_tool_directory(data_directory)),
            ("AD_VERSION", AGENT_DESKTOP_VERSION.to_owned()),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect(),
    })
}

pub fn desktop_setup_notes(id: DesktopSetup) -> String {
    match id {
        DesktopSetup::Desktop => t!(
            "Downloads agent-desktop {AGENT_DESKTOP_VERSION} (about 2 MB) from GitHub releases, verifies its checksum and puts it in the app data folder. It isn't added to PATH.",
            AGENT_DESKTOP_VERSION = AGENT_DESKTOP_VERSION
        ),
        DesktopSetup::DesktopAccess => t!(
            "Opens Accessibility in System Settings. Turn on {app} there. agent-desktop and the built-in browser run inside it, so they need no entries of their own. After allowing it, check the setup status again.",
            app = permission_holder(None)
        ),
    }
}

fn permissions_output(binary: &str, data_directory: &str) -> Option<String> {
    let mut child = Command::new(binary)
        .arg("permissions")
        .env("AGENT_DESKTOP_HOME", desktop_state_root(data_directory))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (written, output) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        let _ = written.send(bytes);
    });
    let bytes = output.recv_timeout(ACCESS_TIMEOUT).or_else(|_| {
        let _ = child.kill();
        output.recv_timeout(DRAIN_TIMEOUT)
    });
    let _ = child.kill();
    let _ = child.wait();
    Some(String::from_utf8_lossy(&bytes.ok()?).into_owned())
}

pub fn desktop_access_allowed(binary: &str, data_directory: &str) -> bool {
    let envelope = permissions_output(binary, data_directory).and_then(|text| json::parse(&text));
    envelope.is_some_and(|envelope| envelope["ok"] == true && envelope["data"]["accessibility"]["state"] == "granted")
}
