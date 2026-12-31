use std::rc::Rc;

use indexmap::IndexMap;
use jskit::rt::LocalFuture;
use jskit::{Result, Value, bail, json, text};
use server_data::{ProcessRunOptions, ProcessRunning, failure_reason};
use shared_base::t;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BrowserEnvelope {
    pub success: bool,
    pub data: Option<Value>,
    pub error: Option<String>,
    pub code: Option<String>,
}

pub trait BrowserRunning {
    fn run(&self, args: Vec<String>, timeout: Option<f64>) -> LocalFuture<Result<BrowserEnvelope>>;
}

#[derive(Clone, Debug)]
pub struct BrowserUnavailable {
    pub message: String,
}

impl BrowserUnavailable {
    pub fn new() -> Self {
        Self { message: t!("The built-in browser (agent-browser) isn't installed. Install it from the setup status in Settings.") }
    }

    pub fn because(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl Default for BrowserUnavailable {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for BrowserUnavailable {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.message)
    }
}

impl std::error::Error for BrowserUnavailable {}

pub fn browser_args(command: &[&str], flags: &[&str], positionals: &[&str]) -> Vec<String> {
    let split: &[&str] = if positionals.is_empty() { &[] } else { &["--"] };
    command.iter().chain(flags).chain(split).chain(positionals).map(|part| (*part).to_owned()).collect()
}

pub struct BrowserCliInit {
    pub binary: Rc<dyn Fn() -> Option<String>>,
    pub chrome: Rc<dyn Fn() -> Option<String>>,
    pub home: String,
    pub cwd: String,
    pub socket_directory: String,
    pub runner: Rc<dyn ProcessRunning>,
}

const DEFAULT_TIMEOUT: f64 = 60.0;

pub struct BrowserCli {
    init: BrowserCliInit,
}

impl BrowserCli {
    pub fn new(init: BrowserCliInit) -> Rc<Self> {
        Rc::new(Self { init })
    }

    fn start(&self, args: &[String], timeout: Option<f64>) -> Result<LocalFuture<Result<server_data::ProcessResult>>> {
        let Some(binary) = (self.init.binary)() else { return Err(BrowserUnavailable::new().into()) };
        let Some(chrome) = (self.init.chrome)() else {
            return Err(
                BrowserUnavailable::because(t!("Chrome for Testing isn't installed. Install the built-in browser from the setup status in Settings.")).into()
            );
        };
        let argv: Vec<&str> = std::iter::once("--json").chain(args.iter().map(String::as_str)).collect();
        let environment: IndexMap<String, String> = [
            ("HOME", self.init.home.as_str()),
            ("AGENT_BROWSER_SOCKET_DIR", self.init.socket_directory.as_str()),
            ("AGENT_BROWSER_EXECUTABLE_PATH", chrome.as_str()),
            ("AGENT_BROWSER_NO_VERSION_CHECK", "1"),
            ("AGENT_BROWSER_STREAM_QUALITY", "70"),
            ("AGENT_BROWSER_MAX_OUTPUT", "60000"),
        ]
        .into_iter()
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
        Ok(self.init.runner.run(
            &binary,
            &argv,
            ProcessRunOptions {
                current_directory: Some(self.init.cwd.clone()),
                environment: Some(environment),
                timeout: Some(timeout.unwrap_or(DEFAULT_TIMEOUT)),
                ..ProcessRunOptions::default()
            },
        ))
    }
}

impl BrowserRunning for BrowserCli {
    fn run(&self, args: Vec<String>, timeout: Option<f64>) -> LocalFuture<Result<BrowserEnvelope>> {
        let started = self.start(&args, timeout);
        jskit::rt::boxed(async move {
            let result = started?.await?;
            if let Some(envelope) = parse_envelope(&result.stdout) {
                return Ok(envelope);
            }
            let command = args.iter().find(|arg| !arg.starts_with('-')).map_or("", String::as_str);
            bail!("agent-browser {command}: {}", failure_reason(&result))
        })
    }
}

pub fn parse_envelope(stdout: &str) -> Option<BrowserEnvelope> {
    for line in text::trim(stdout).split('\n').rev() {
        let line = text::trim(line);
        if !line.starts_with('{') {
            continue;
        }
        let Some(value) = json::parse(line) else { continue };
        let Some(success) = value.get("success").and_then(Value::as_bool) else { continue };
        let written = |name: &str| value.get(name).and_then(Value::as_str).map(str::to_owned);
        return Some(BrowserEnvelope {
            success,
            data: value.get("data").filter(|data| !data.is_null()).cloned(),
            error: written("error").filter(|error| !error.is_empty()),
            code: written("code"),
        });
    }
    None
}

impl BrowserEnvelope {
    pub fn field(&self, name: &str) -> Option<&Value> {
        self.data.as_ref()?.get(name)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.field(name)?.as_str()
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.field(name)?.as_f64().filter(|value| value.is_finite())
    }
}
