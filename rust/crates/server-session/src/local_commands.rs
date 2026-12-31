use std::rc::Rc;

use indexmap::IndexMap;
use jskit::rt::LocalFuture;
use jskit::{Result, json, text};
use serde_json::json;
use server_data::sys::{dirname, exists, join, mkdir_all, write_file};
use server_data::{ProcessRunOptions, ProcessRunning};
use shared_base::error_message;
use shared_session::{ShellRecord, shell_record_context};

use crate::input_preferences::read_editor_mode;
use crate::settings_files::{SettingsFileSource, set_settings_value, settings_file_path};

const SHELL_TIMEOUT_SECONDS: f64 = 120.0;
const SHELL_OUTPUT_LIMIT: usize = 30_000;

pub type SessionEnvironment = Rc<dyn Fn() -> LocalFuture<IndexMap<String, String>>>;

pub type OpenTerminal = Rc<dyn Fn(&str) -> LocalFuture<Result<()>>>;

pub type ResolveCommand = Rc<dyn Fn(&str, &IndexMap<String, String>) -> Option<String>>;

#[derive(Clone)]
pub struct LocalCommandTools {
    pub home: String,
    pub runner: Rc<dyn ProcessRunning>,
    pub environment: SessionEnvironment,
    pub open_terminal: OpenTerminal,
    pub resolve: Option<ResolveCommand>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellRun {
    pub stdout: String,
    pub stderr: String,
    pub exit_code: i64,
}

pub async fn run_user_shell(tools: &LocalCommandTools, command: &str, cwd: &str) -> ShellRun {
    let environment = (tools.environment)().await;
    let shell = environment.get("SHELL").cloned().unwrap_or_else(|| "/bin/zsh".to_owned());
    let options = ProcessRunOptions {
        current_directory: Some(cwd.to_owned()),
        environment: Some(environment),
        timeout: Some(SHELL_TIMEOUT_SECONDS),
        ..Default::default()
    };
    match tools.runner.run(&shell, &["-c", command], options).await {
        Ok(result) => ShellRun { stdout: result.stdout, stderr: result.stderr, exit_code: result.exit_code },
        Err(error) => ShellRun { stdout: String::new(), stderr: error_message(error), exit_code: -1 },
    }
}

fn tail(output: &str) -> String {
    if text::len(output) <= SHELL_OUTPUT_LIMIT {
        return output.to_owned();
    }
    format!("…\n{}", text::slice_from(output, -(SHELL_OUTPUT_LIMIT as i64)))
}

pub fn shell_context(command: &str, run: &ShellRun) -> String {
    shell_record_context(&ShellRecord { command: command.to_owned(), stdout: tail(&run.stdout), stderr: tail(&run.stderr) })
}

pub fn toggle_vim_mode(home: &str, cwd: &str) -> Result<bool> {
    let on = read_editor_mode(home) != "vim";
    let mode = if on { "vim" } else { "normal" };
    set_settings_value(&settings_file_path(SettingsFileSource::UserSettings, home, cwd), "editorMode", Some(mode.into()))?;
    Ok(on)
}

pub fn keybindings_file(home: &str) -> Result<String> {
    let path = join(&[home, ".claude", "keybindings.json"]);
    if !exists(&path) {
        mkdir_all(&dirname(&path))?;
        let empty = json!({ "$schema": "https://www.schemastore.org/claude-code-keybindings.json", "bindings": [] });
        write_file(&path, format!("{}\n", json::pretty(&empty)))?;
    }
    Ok(path)
}
