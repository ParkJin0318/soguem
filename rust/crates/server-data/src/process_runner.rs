use std::cell::Cell;
use std::fmt;
use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::child::heed_signals;
use jskit::rt::{self, LocalFuture};
use jskit::{Error, Result, err, text};
use serde::{Deserialize, Serialize};
use shared_base::{split_lines, t};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::oneshot;

use crate::sys::{env, homedir, is_file, system_error};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessResult {
    pub exit_code: i64,
    pub stdout: String,
    pub stderr: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdout_bytes: Option<Vec<u8>>,
}

pub fn succeeded(result: &ProcessResult) -> bool {
    result.exit_code == 0
}

const FAILURE_REASON_LIMIT: usize = 300;

pub fn failure_reason(result: &ProcessResult) -> String {
    let last = |output: &str| split_lines(output, true).into_iter().map(text::trim).rfind(|line| !line.is_empty()).map(str::to_owned);
    let line = last(&result.stderr).or_else(|| last(&result.stdout)).unwrap_or_else(|| t!("Exit code {exitCode}", exitCode = result.exit_code));
    if text::len(&line) > FAILURE_REASON_LIMIT { format!("{}…", text::slice(&line, 0, FAILURE_REASON_LIMIT as i64)) } else { line }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProcessRunOptions {
    pub current_directory: Option<String>,
    pub environment: Option<IndexMap<String, String>>,
    pub timeout: Option<f64>,
    pub binary: Option<bool>,
}

const DEFAULT_PROCESS_TIMEOUT: f64 = 1800.0;

pub trait ProcessRunning {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>>;
}

impl<T: ProcessRunning + ?Sized> ProcessRunning for Rc<T> {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        (**self).run(executable, args, options)
    }
}

jskit::string_enum! {
    pub enum ProcessErrorKind { LaunchFailed = "launchFailed", TimedOut = "timedOut" }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcessError {
    pub kind: ProcessErrorKind,
    pub message: String,
    pub detail: String,
}

impl ProcessError {
    pub fn new(kind: ProcessErrorKind, message: impl Into<String>, detail: Option<&str>) -> Self {
        let message = message.into();
        let detail = detail.map_or_else(|| message.clone(), str::to_owned);
        ProcessError { kind, message, detail }
    }

    pub fn launch_failed(detail: &str) -> Self {
        Self::new(ProcessErrorKind::LaunchFailed, format!("launchFailed(\"{detail}\")"), Some(detail))
    }

    pub fn timed_out(executable: &str) -> Self {
        Self::new(ProcessErrorKind::TimedOut, format!("timedOut(\"{executable}\")"), Some(executable))
    }
}

impl fmt::Display for ProcessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ProcessError {}

pub type OnLine = Rc<dyn Fn(&str)>;
pub type OnLaunch = Rc<dyn Fn(Rc<dyn Fn()>)>;

pub trait CancellableProcessRunning: ProcessRunning {
    fn run_streaming(
        &self,
        executable: &str,
        args: &[&str],
        options: ProcessRunOptions,
        on_line: OnLine,
        on_launch: Option<OnLaunch>,
    ) -> LocalFuture<Result<ProcessResult>>;
}

impl<T: CancellableProcessRunning + ?Sized> CancellableProcessRunning for Rc<T> {
    fn run_streaming(
        &self,
        executable: &str,
        args: &[&str],
        options: ProcessRunOptions,
        on_line: OnLine,
        on_launch: Option<OnLaunch>,
    ) -> LocalFuture<Result<ProcessResult>> {
        (**self).run_streaming(executable, args, options, on_line, on_launch)
    }
}

pub fn user_tool_path(path: Option<&str>) -> String {
    let path = path.map_or_else(|| env("PATH").unwrap_or_default(), str::to_owned);
    let mut parts = [format!("{}/.local/bin", homedir()), "/opt/homebrew/bin".to_owned(), "/usr/local/bin".to_owned()].to_vec();
    parts.retain(|directory| !path.contains(directory.as_str()));
    parts.push(path);
    parts.join(":")
}

pub fn is_executable_file(path: &str) -> bool {
    let Ok(name) = std::ffi::CString::new(path) else { return false };
    unsafe { libc::access(name.as_ptr(), libc::X_OK) == 0 && is_file(path) }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ShellProcessRunner;

impl ProcessRunning for ShellProcessRunner {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.run_streaming(executable, args, options, Rc::new(|_| {}), None)
    }
}

impl CancellableProcessRunning for ShellProcessRunner {
    fn run_streaming(
        &self,
        executable: &str,
        args: &[&str],
        options: ProcessRunOptions,
        on_line: OnLine,
        on_launch: Option<OnLaunch>,
    ) -> LocalFuture<Result<ProcessResult>> {
        let child = match launch(executable, args, &options) {
            Ok(child) => child,
            Err(error) => return rt::ready(Err(error)),
        };
        let running = Rc::new(Cell::new(child.id()));
        if let Some(on_launch) = on_launch {
            let target = running.clone();
            on_launch(Rc::new(move || terminate(&target)));
        }
        let executable = executable.to_owned();
        rt::boxed(kept_running(collect(child, running, executable, options, on_line)))
    }
}

fn launch(executable: &str, args: &[&str], options: &ProcessRunOptions) -> Result<Child> {
    let program = if executable.starts_with('/') { executable } else { "/usr/bin/env" };
    let mut command = Command::new(program);
    if !executable.starts_with('/') {
        command.arg(executable);
    }
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(environment) = &options.environment {
        command.envs(environment);
    }
    let path = options.environment.as_ref().and_then(|environment| environment.get("PATH"));
    command.env("PATH", user_tool_path(path.map(String::as_str)));
    if let Some(directory) = &options.current_directory {
        command.current_dir(directory);
    }
    heed_signals(&mut command).spawn().map_err(|error| {
        let reason = system_error(&error, "posix_spawn", &format!("'{program}'"));
        ProcessError::launch_failed(&format!("{executable}: {reason}")).into()
    })
}

pub(crate) fn terminate(running: &Cell<Option<u32>>) {
    if let Some(pid) = running.get() {
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
    }
}

fn kept_running<T: 'static>(work: impl Future<Output = Result<T>> + 'static) -> impl Future<Output = Result<T>> + 'static {
    let (sender, receiver) = oneshot::channel();
    rt::spawn(async move {
        let _ = sender.send(work.await);
    });
    async move { receiver.await.unwrap_or_else(|_| Err(err!("The operation was aborted."))) }
}

async fn collect(mut child: Child, running: Rc<Cell<Option<u32>>>, executable: String, options: ProcessRunOptions, on_line: OnLine) -> Result<ProcessResult> {
    let stdout = child.stdout.take().ok_or_else(|| err!("{executable}: stdout"))?;
    let stderr = child.stderr.take().ok_or_else(|| err!("{executable}: stderr"))?;
    let read_out = kept_running(read_lines(stdout, on_line));
    let read_err = kept_running(read_all(stderr));
    let waited = running.clone();
    let exited = kept_running(async move {
        let status = child.wait().await;
        waited.set(None);
        status.map_err(Error::from)
    });
    let timeout = (options.timeout.unwrap_or(DEFAULT_PROCESS_TIMEOUT) * 1000.0) as u64;
    let Some(status) = rt::within(timeout, exited).await else {
        terminate(&running);
        return Err(ProcessError::timed_out(&executable).into());
    };
    let status = status?;
    let (out, err) = futures::try_join!(read_out, read_err)?;
    Ok(ProcessResult {
        exit_code: i64::from(status.code().or_else(|| status.signal()).unwrap_or(1)),
        stdout: std::str::from_utf8(&out).unwrap_or_default().to_owned(),
        stderr: String::from_utf8(err).unwrap_or_default(),
        stdout_bytes: (options.binary == Some(true)).then_some(out),
    })
}

async fn read_lines(mut stream: impl AsyncRead + Unpin, on_line: OnLine) -> Result<Vec<u8>> {
    let mut all = Vec::new();
    let mut start = 0;
    let mut scanned = 0;
    let emit = |bytes: &[u8]| {
        if let Ok(line) = std::str::from_utf8(bytes)
            && !line.is_empty()
        {
            on_line(line);
        }
    };
    while stream.read_buf(&mut all).await? > 0 {
        while let Some(newline) = all[scanned..].iter().position(|byte| *byte == b'\n') {
            emit(&all[start..scanned + newline]);
            scanned += newline + 1;
            start = scanned;
        }
        scanned = all.len();
        all.reserve(16 * 1024);
    }
    emit(&all[start..]);
    Ok(all)
}

async fn read_all(mut stream: impl AsyncRead + Unpin) -> Result<Vec<u8>> {
    let mut all = Vec::new();
    stream.read_to_end(&mut all).await?;
    Ok(all)
}
