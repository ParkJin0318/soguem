use indexmap::IndexMap;
use jskit::{Result, bail};
use shared_base::t;

use crate::binary::{AGENT_BROWSER_VERSION, browser_archive, browser_home, browser_tool_directory, process_arch};

const SETUP_SCRIPT: &str = include_str!("../resources/setup-browser.sh");

#[derive(Clone, Debug, PartialEq)]
pub struct BrowserSetupCommand {
    pub executable: String,
    pub args: Vec<String>,
    pub environment: IndexMap<String, String>,
}

pub fn is_browser_setup(id: &str) -> bool {
    id == "browser"
}

pub fn browser_setup_command(data_directory: &str) -> Result<BrowserSetupCommand> {
    let Some(archive) = browser_archive(process_arch()) else {
        bail!("{}", t!("There is no agent-browser release for this Mac's architecture ({arch}).", arch = process_arch()));
    };
    Ok(BrowserSetupCommand {
        executable: "/bin/bash".to_owned(),
        args: vec!["-c".to_owned(), SETUP_SCRIPT.to_owned()],
        environment: [
            ("AB_URL", archive.url),
            ("AB_SHA256", archive.sha256.to_owned()),
            ("AB_DIR", browser_tool_directory(data_directory)),
            ("AB_VERSION", AGENT_BROWSER_VERSION.to_owned()),
            ("AB_HOME", browser_home(data_directory)),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value))
        .collect(),
    })
}

pub fn browser_setup_note() -> String {
    t!(
        "Downloads agent-browser {AGENT_BROWSER_VERSION} (about 20 MB) from GitHub Releases and verifies its checksum, then uses it to download Chrome for Testing (about 190 MB) into the app data folder. Nothing is added to PATH.",
        AGENT_BROWSER_VERSION = AGENT_BROWSER_VERSION
    )
}
