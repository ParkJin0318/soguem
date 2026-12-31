use std::cell::RefCell;
use std::rc::Rc;

use jskit::Result;
use jskit::rt::{LocalFuture, ready};
use server_data::sys::exists;
use server_data::{CliLinkState, live_support_directory, server_cli_path, support_directory, sync_cli_link, terminal_cli_path};
use server_host::{AppHost, AppModule};

pub const TERMINAL_CLI_MODULE: &str = "terminalCli";

#[derive(Clone, Debug, Default)]
pub struct TerminalCliOptions {
    pub automatic: Option<bool>,
    pub data_directory: Option<String>,
}

struct TerminalCli {
    automatic: bool,
    path: String,
    target: String,
    reported: RefCell<Option<String>>,
}

impl TerminalCli {
    fn sync(&self) -> Result<()> {
        let result = sync_cli_link(&self.path, &self.target)?;
        let line = match &result.failed {
            Some(failed) => Some(format!("맞추지 못했습니다: {failed}")),
            None if result.state == CliLinkState::Blocked => {
                let found = result.found.as_deref().unwrap_or("다른 것");
                Some(format!("{} 에 {found}이 있어 두었습니다 — 서버의 CLI 는 {}", self.path, self.target))
            }
            None => None,
        };
        if result.changed {
            jskit::console_log!("[cli] 터미널의 soguem 를 서버의 CLI 로 링크했습니다 — {} → {}", self.path, self.target);
        }
        if let Some(line) = line.as_ref().filter(|line| self.reported.borrow().as_ref() != Some(*line)) {
            jskit::console_error!("[cli] {line}");
        }
        self.reported.replace(line);
        Ok(())
    }
}

impl AppModule for TerminalCli {
    fn name(&self) -> &str {
        TERMINAL_CLI_MODULE
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        if self.automatic
            && exists(&self.target)
            && let Err(error) = self.sync()
        {
            jskit::console_error!("[cli] 터미널의 soguem 링크를 맞추지 못했습니다: {error}");
        }
        ready(Ok(()))
    }
}

pub fn install(host: &Rc<AppHost>, options: TerminalCliOptions) -> Rc<dyn AppModule> {
    let data = options.data_directory.unwrap_or_else(support_directory);
    Rc::new(TerminalCli {
        automatic: options.automatic.unwrap_or_else(|| data == live_support_directory()),
        path: terminal_cli_path(Some(&host.home)),
        target: server_cli_path(Some(&data)),
        reported: RefCell::default(),
    })
}
