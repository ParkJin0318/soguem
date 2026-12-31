use std::rc::Rc;

use agent_drivers::JsonObject;
use indexmap::IndexMap;
use jskit::rt::{LocalFuture, boxed};
use jskit::{Result, Value, bail, json};
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning, failure_reason};
use shared_base::t;

use crate::permissions::{permission_holder, with_permission_hints};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DesktopError(pub JsonObject);

impl DesktopError {
    fn word(&self, name: &str) -> String {
        self.0.get(name).map_or_else(|| "undefined".to_owned(), json::display)
    }

    pub fn code(&self) -> String {
        self.word("code")
    }

    pub fn message(&self) -> String {
        self.word("message")
    }

    pub fn details(&self) -> Option<&JsonObject> {
        self.0.get("details")?.as_object()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum DesktopEnvelope {
    Ok { command: String, data: Option<Value> },
    Failed { command: String, error: DesktopError },
}

impl DesktopEnvelope {
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok { .. })
    }

    pub fn error(&self) -> Option<&DesktopError> {
        match self {
            Self::Failed { error, .. } => Some(error),
            Self::Ok { .. } => None,
        }
    }

    pub fn data(&self) -> Option<&Value> {
        match self {
            Self::Ok { data, .. } => data.as_ref(),
            Self::Failed { .. } => None,
        }
    }

    pub fn field(&self, name: &str) -> Option<&Value> {
        self.data()?.as_object()?.get(name)
    }

    pub fn text(&self, name: &str) -> Option<&str> {
        self.field(name)?.as_str()
    }
}

impl Serialize for DesktopEnvelope {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("ok", &self.is_ok())?;
        match self {
            Self::Ok { command, data } => {
                map.serialize_entry("command", command)?;
                if let Some(data) = data {
                    map.serialize_entry("data", data)?;
                }
            }
            Self::Failed { command, error } => {
                map.serialize_entry("command", command)?;
                map.serialize_entry("error", error)?;
            }
        }
        map.end()
    }
}

pub trait DesktopRunning {
    fn run(&self, args: Vec<String>, timeout: Option<f64>) -> LocalFuture<Result<DesktopEnvelope>>;
}

#[derive(Clone, Debug)]
pub struct DesktopUnavailable {
    pub message: String,
}

impl DesktopUnavailable {
    pub fn new() -> Self {
        Self { message: t!("agent-desktop is missing. Install it from the setup status in Settings.") }
    }
}

impl Default for DesktopUnavailable {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for DesktopUnavailable {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.message)
    }
}

impl std::error::Error for DesktopUnavailable {}

pub fn desktop_args(command: &[&str], options: &Value, positionals: &[&str]) -> Vec<String> {
    let mut args: Vec<String> = command.iter().map(|part| (*part).to_owned()).collect();
    for (name, value) in options.as_object().into_iter().flatten() {
        let flag = format!("--{}", name.replace('_', "-"));
        match value {
            Value::Null | Value::Bool(false) => {}
            Value::Bool(true) => args.push(flag),
            Value::Array(items) => args.extend(items.iter().map(|item| format!("{flag}={}", json::display(item)))),
            value => args.push(format!("{flag}={}", json::display(value))),
        }
    }
    if !positionals.is_empty() {
        args.push("--".to_owned());
        args.extend(positionals.iter().map(|part| (*part).to_owned()));
    }
    args
}

pub struct DesktopCliInit {
    pub binary: Rc<dyn Fn() -> Option<String>>,
    pub home: String,
    pub runner: Rc<dyn ProcessRunning>,
}

const DEFAULT_TIMEOUT: f64 = 60.0;

pub struct DesktopCli {
    init: DesktopCliInit,
}

impl DesktopCli {
    pub fn new(init: DesktopCliInit) -> Rc<Self> {
        Rc::new(Self { init })
    }

    fn start(&self, args: &[String], timeout: Option<f64>) -> Result<LocalFuture<Result<ProcessResult>>> {
        let Some(binary) = (self.init.binary)() else { return Err(DesktopUnavailable::new().into()) };
        let argv: Vec<&str> = args.iter().map(String::as_str).collect();
        Ok(self.init.runner.run(
            &binary,
            &argv,
            ProcessRunOptions {
                environment: Some(IndexMap::from([("AGENT_DESKTOP_HOME".to_owned(), self.init.home.clone())])),
                timeout: Some(timeout.unwrap_or(DEFAULT_TIMEOUT)),
                ..ProcessRunOptions::default()
            },
        ))
    }
}

impl DesktopRunning for DesktopCli {
    fn run(&self, args: Vec<String>, timeout: Option<f64>) -> LocalFuture<Result<DesktopEnvelope>> {
        let started = self.start(&args, timeout);
        boxed(async move {
            let result = started?.await?;
            if let Some(envelope) = parse_envelope(&result.stdout) {
                return Ok(with_permission_hints(envelope, &permission_holder(None)));
            }
            let command = args.iter().find(|arg| !arg.starts_with('-')).map_or("", String::as_str);
            bail!("agent-desktop {command}: {}", failure_reason(&result))
        })
    }
}

pub fn parse_envelope(stdout: &str) -> Option<DesktopEnvelope> {
    let value = json::parse(stdout)?;
    let command = value.get("command").and_then(Value::as_str).unwrap_or_default().to_owned();
    match value.get("ok")?.as_bool()? {
        true => Some(DesktopEnvelope::Ok { command, data: value.get("data").cloned() }),
        false => {
            let error = value.get("error")?.as_object()?;
            error.get("code")?.as_str()?;
            Some(DesktopEnvelope::Failed { command, error: DesktopError(error.clone()) })
        }
    }
}
