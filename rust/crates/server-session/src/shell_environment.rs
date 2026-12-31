use std::cell::{Cell, RefCell};
use std::process::Stdio;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::child::heed_signals;
use jskit::rt::{self, Deferred, LocalFuture};
use server_data::is_executable_file;
use server_data::sys::{homedir, join, real_path};
use server_engine::{TerminalEnvironmentInput, TerminalShellPlanner};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

pub const BASE_ENVIRONMENT: &[&str] = &["TERM=xterm-256color", "COLORTERM=truecolor"];

const MARKER: &str = "__SOGUEM_SESSION_ENV__";
const SHELL_OWNED_KEYS: &[&str] = &["_", "SHLVL", "PWD", "OLDPWD"];
const CAPTURE_TIMEOUT_MS: u64 = 8_000;

fn passwd_shell() -> Option<String> {
    let mut entry = unsafe { std::mem::zeroed::<libc::passwd>() };
    let mut buffer = vec![0; 4096];
    let mut found = std::ptr::null_mut();
    let status = unsafe { libc::getpwuid_r(libc::getuid(), &mut entry, buffer.as_mut_ptr(), buffer.len(), &mut found) };
    if status != 0 || found.is_null() || entry.pw_shell.is_null() {
        return None;
    }
    let shell = unsafe { std::ffi::CStr::from_ptr(entry.pw_shell) }.to_string_lossy().into_owned();
    (!shell.is_empty()).then_some(shell)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellPlan {
    pub shell: String,
    pub environment: IndexMap<String, String>,
}

#[derive(Clone, Debug, Default)]
pub struct ShellPlanInput {
    pub extra: Option<IndexMap<String, String>>,
    pub inherited: Option<IndexMap<String, String>>,
    pub home: Option<String>,
    pub passwd_shell: Option<Option<String>>,
}

pub fn shell_plan(input: ShellPlanInput) -> ShellPlan {
    let inherited = input
        .inherited
        .unwrap_or_else(|| std::env::vars_os().map(|(key, value)| (key.to_string_lossy().into_owned(), value.to_string_lossy().into_owned())).collect());
    let own_shell = input.passwd_shell.unwrap_or_else(passwd_shell);
    let shell = TerminalShellPlanner::login_shell(own_shell.as_deref(), inherited.get("SHELL").map(String::as_str));
    let entries = TerminalShellPlanner::environment(TerminalEnvironmentInput {
        base: BASE_ENVIRONMENT.iter().map(|entry| (*entry).to_owned()).collect(),
        inherited,
        home: input.home.unwrap_or_else(homedir),
        shell: shell.clone(),
        extra: input.extra.unwrap_or_default(),
    });
    let environment = entries.iter().filter_map(|entry| entry.split_once('=')).map(|(key, value)| (key.to_owned(), value.to_owned())).collect();
    ShellPlan { shell, environment }
}

pub fn parse_environment_dump(stdout: &str) -> Option<IndexMap<String, String>> {
    let (_, dump) = stdout.rsplit_once(MARKER)?;
    let environment: IndexMap<String, String> = dump
        .split('\0')
        .filter_map(|entry| entry.split_once('='))
        .filter(|(key, _)| !key.is_empty() && !SHELL_OWNED_KEYS.contains(key))
        .map(|(key, value)| (key.to_owned(), value.to_owned()))
        .collect();
    (!environment.is_empty()).then_some(environment)
}

pub type ShellRunner = Rc<dyn Fn(&str, &[&str], &IndexMap<String, String>, &str) -> LocalFuture<Option<String>>>;

pub fn spawn_shell_runner() -> ShellRunner {
    Rc::new(|shell, args, environment, cwd| {
        let mut command = Command::new(shell);
        command.args(args).env_clear().envs(environment).current_dir(cwd);
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        rt::boxed(shell_output(command))
    })
}

async fn shell_output(mut command: Command) -> Option<String> {
    let mut child = heed_signals(&mut command).spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let pid = child.id()?;
    let ended = Rc::new(Cell::new(false));
    let timer = rt::set_timeout(CAPTURE_TIMEOUT_MS, {
        let ended = ended.clone();
        move || {
            if !ended.get() {
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
            }
        }
    });
    let mut output = Vec::new();
    let exit = async {
        let status = child.wait().await;
        ended.set(true);
        status
    };
    let (read, exited) = futures::join!(stdout.read_to_end(&mut output), exit);
    timer.clear();
    read.ok()?;
    exited.ok()?;
    Some(server_data::sys::lossy(output))
}

pub struct SessionShellContext {
    runner: ShellRunner,
    plan: Rc<dyn Fn() -> ShellPlan>,
    home: String,
    cached: RefCell<Option<Deferred<IndexMap<String, String>>>>,
}

impl Default for SessionShellContext {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionShellContext {
    pub fn new() -> Self {
        Self::with(spawn_shell_runner(), || shell_plan(ShellPlanInput::default()), &homedir())
    }

    pub fn with(runner: ShellRunner, plan: impl Fn() -> ShellPlan + 'static, home: &str) -> Self {
        Self { runner, plan: Rc::new(plan), home: home.to_owned(), cached: RefCell::new(None) }
    }

    pub fn environment(&self) -> LocalFuture<IndexMap<String, String>> {
        let cached = self.cached.borrow().clone();
        let environment = cached.unwrap_or_else(|| {
            let captured = self.capture();
            self.cached.replace(Some(captured.clone()));
            captured
        });
        rt::boxed(environment.wait())
    }

    pub fn invalidate(&self) {
        self.cached.take();
    }

    fn capture(&self) -> Deferred<IndexMap<String, String>> {
        let ShellPlan { shell, environment } = (self.plan)();
        let script = format!("printf '%s' '{MARKER}'; /usr/bin/env -0");
        let output = (self.runner)(&shell, &["-l", "-i", "-c", &script], &environment, &self.home);
        rt::start(async move { rt::caught(output).await.ok().flatten().as_deref().and_then(parse_environment_dump).unwrap_or(environment) })
    }
}

pub fn resolve_executable(name: &str, path: Option<&str>) -> Option<String> {
    let usable = |candidate: &str| is_executable_file(candidate).then(|| real_path(candidate).ok()).flatten();
    if name.is_empty() {
        return None;
    }
    if name.contains('/') {
        return name.starts_with('/').then(|| usable(name).unwrap_or_else(|| name.to_owned()));
    }
    path.unwrap_or_default().split(':').filter(|directory| !directory.is_empty()).find_map(|directory| usable(&join(&[directory, name])))
}
