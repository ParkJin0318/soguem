use std::cell::{Cell, RefCell};
use std::rc::Rc;

use feature_browser::browser_setup_command;
use feature_desktop::{DesktopSetup, desktop_setup_command};
use feature_meetings::{MeetingEnvironment, MeetingSetupPaths, meeting_setup_command};
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, AbortController, AbortSignal, Deferred, LocalFuture};
use jskit::{Result, bail, text};
use server_data::sys::env;
use server_data::{
    CancellableProcessRunning, ProcessResult, ProcessRunOptions, ShellProcessRunner, WikiPrepareOptions, failure_reason, prepare_wiki_tools, support_directory,
    user_tool_path,
};
use server_engine::which_executable;
use server_knowledge::knowledge_setup_command;
use shared_base::{describe_error, t, tc};
use shared_protocol::{SettingsSetupID, SettingsSetupJob, SettingsSetupJobState};

use crate::assembly::soguem_meeting_profile;

pub const SETTINGS_SETUP_TOPIC: &str = "settings.setup";

const STEP_MARK: &str = "▸ ";
const SETUP_TIMEOUT_SECONDS: f64 = 30.0 * 60.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SetupCommand {
    pub executable: String,
    pub args: Vec<String>,
    pub environment: Option<IndexMap<String, String>>,
}

pub type SetupStep = Rc<dyn Fn(&str)>;
pub type SetupWork = Rc<dyn Fn(SetupStep, AbortSignal) -> LocalFuture<Result<()>>>;

#[derive(Clone)]
pub enum SetupTask {
    Command(SetupCommand),
    Work(SetupWork),
}

#[derive(Clone)]
pub struct SettingsSetupSeams {
    pub command: Rc<dyn Fn(SettingsSetupID) -> Result<SetupTask>>,
    pub runner: Rc<dyn CancellableProcessRunning>,
}

impl Default for SettingsSetupSeams {
    fn default() -> Self {
        Self { command: Rc::new(setup_task), runner: Rc::new(ShellProcessRunner) }
    }
}

#[derive(Clone)]
pub struct SettingsSetupHooks {
    pub changed: Rc<dyn Fn(Vec<SettingsSetupJob>)>,
    pub finished: Rc<dyn Fn(SettingsSetupID) -> LocalFuture<Result<()>>>,
}

fn starting() -> String {
    t!("Starting the install.")
}

fn waiting() -> String {
    t!("Waiting for the previous install to finish.")
}

async fn set_up_wiki_tools(processes: Rc<dyn CancellableProcessRunning>, step: SetupStep, signal: AbortSignal) -> Result<()> {
    let which = |name: &str| which_executable(name, &user_tool_path(None));
    if env("UV").is_none_or(|uv| uv.is_empty()) && which("uv").is_none() {
        if which("brew").is_none() {
            bail!("{}", t!("Neither uv nor Homebrew is installed. Run the install command from https://brew.sh in Terminal, then try again."));
        }
        step(&t!("Installing uv (Homebrew)"));
        let options = ProcessRunOptions { timeout: Some(SETUP_TIMEOUT_SECONDS), ..Default::default() };
        let result = processes.run_streaming("brew", &["install", "uv"], options, Rc::new(|_| {}), None).await?;
        if result.exit_code != 0 {
            bail!("{}", t!("Couldn't install uv. {result}", result = failure_reason(&result)));
        }
    }
    let options = WikiPrepareOptions { step: Some(Rc::new(move |prepared| step(prepared.label))), signal: Some(signal), run: None };
    prepare_wiki_tools(None, options).await?;
    Ok(())
}

pub fn wiki_tools_setup(processes: Rc<dyn CancellableProcessRunning>) -> SetupWork {
    Rc::new(move |step, signal| rt::boxed(set_up_wiki_tools(processes.clone(), step, signal)))
}

fn meeting_command(environment: MeetingEnvironment) -> Result<SetupCommand> {
    let paths = soguem_meeting_profile(None).paths;
    let command = meeting_setup_command(environment, MeetingSetupPaths { support_directory: &paths.support_directory, diarization: &paths.diarization })?;
    Ok(SetupCommand { executable: command.executable, args: command.args, environment: None })
}

fn desktop_command(id: DesktopSetup) -> Result<SetupCommand> {
    let command = desktop_setup_command(id, &support_directory())?;
    Ok(SetupCommand { executable: command.executable, args: command.args, environment: Some(command.environment) })
}

fn setup_task(id: SettingsSetupID) -> Result<SetupTask> {
    let command = match id {
        SettingsSetupID::WikiTools => return Ok(SetupTask::Work(wiki_tools_setup(Rc::new(ShellProcessRunner)))),
        SettingsSetupID::Knowledge => {
            let command = knowledge_setup_command();
            SetupCommand { executable: command.executable, args: command.args, environment: Some(command.environment) }
        }
        SettingsSetupID::Desktop => desktop_command(DesktopSetup::Desktop)?,
        SettingsSetupID::DesktopAccess => desktop_command(DesktopSetup::DesktopAccess)?,
        SettingsSetupID::Browser => {
            let command = browser_setup_command(&support_directory())?;
            SetupCommand { executable: command.executable, args: command.args, environment: Some(command.environment) }
        }
        SettingsSetupID::Transcription => meeting_command(MeetingEnvironment::Transcription)?,
        SettingsSetupID::Diarization => meeting_command(MeetingEnvironment::Diarization)?,
        SettingsSetupID::ScreenCapture => meeting_command(MeetingEnvironment::ScreenCapture)?,
    };
    Ok(SetupTask::Command(command))
}

pub struct SettingsSetup {
    hooks: SettingsSetupHooks,
    seams: SettingsSetupSeams,
    jobs: RefCell<IndexMap<SettingsSetupID, SettingsSetupJob>>,
    cancels: RefCell<IndexMap<SettingsSetupID, AbortController>>,
    queue: RefCell<Deferred<()>>,
    closed: Cell<bool>,
}

impl SettingsSetup {
    pub fn new(hooks: SettingsSetupHooks, seams: SettingsSetupSeams) -> Rc<Self> {
        Rc::new(Self {
            hooks,
            seams,
            jobs: RefCell::default(),
            cancels: RefCell::default(),
            queue: RefCell::new(Deferred::resolved(())),
            closed: Cell::new(false),
        })
    }

    pub fn value(&self) -> Vec<SettingsSetupJob> {
        self.jobs.borrow().values().cloned().collect()
    }

    fn is_running(&self, id: SettingsSetupID) -> bool {
        self.jobs.borrow().get(&id).is_some_and(|job| job.state == SettingsSetupJobState::Running)
    }

    pub fn start(self: &Rc<Self>, id: SettingsSetupID) {
        if self.closed.get() || self.is_running(id) {
            return;
        }
        self.set(id, SettingsSetupJobState::Running, starting());
        rt::spawn(self.run(id));
    }

    pub fn provision(self: &Rc<Self>, ids: &[SettingsSetupID]) -> Deferred<()> {
        let mut fresh: IndexSet<SettingsSetupID> = ids.iter().copied().collect();
        fresh.retain(|id| !self.is_running(*id));
        if self.closed.get() || fresh.is_empty() {
            return self.queue.borrow().clone();
        }
        for id in &fresh {
            self.set(*id, SettingsSetupJobState::Running, waiting());
        }
        let (this, previous) = (self.clone(), self.queue.borrow().clone());
        let queued = rt::start(async move {
            previous.ended().await;
            for id in fresh {
                if this.closed.get() {
                    return;
                }
                this.set(id, SettingsSetupJobState::Running, starting());
                this.run(id).await;
            }
        });
        *self.queue.borrow_mut() = queued.clone();
        queued
    }

    pub fn shutdown(&self) {
        self.closed.set(true);
        let cancels: Vec<AbortController> = self.cancels.borrow().values().cloned().collect();
        for cancel in cancels {
            cancel.abort();
        }
    }

    fn step(self: &Rc<Self>, id: SettingsSetupID) -> SetupStep {
        let this = self.clone();
        Rc::new(move |detail| this.set(id, SettingsSetupJobState::Running, detail.to_owned()))
    }

    fn launch(self: &Rc<Self>, id: SettingsSetupID, command: SetupCommand, signal: AbortSignal) -> LocalFuture<Result<ProcessResult>> {
        let step = self.step(id);
        let args: Vec<&str> = command.args.iter().map(String::as_str).collect();
        self.seams.runner.run_streaming(
            &command.executable,
            &args,
            ProcessRunOptions { timeout: Some(SETUP_TIMEOUT_SECONDS), environment: command.environment, ..Default::default() },
            Rc::new(move |line| {
                if let Some(detail) = line.strip_prefix(STEP_MARK) {
                    step(text::trim(detail));
                }
            }),
            Some(Rc::new(move |kill| {
                signal.on_abort(move || kill());
            })),
        )
    }

    fn run(self: &Rc<Self>, id: SettingsSetupID) -> LocalFuture<()> {
        let cancel = AbortController::new();
        self.cancels.borrow_mut().insert(id, cancel.clone());
        let work: LocalFuture<Result<Option<String>>> = match (self.seams.command)(id) {
            Ok(SetupTask::Work(work)) => {
                let working = work(self.step(id), cancel.signal.clone());
                rt::boxed(async move { working.await.map(|()| None) })
            }
            Ok(SetupTask::Command(command)) => {
                let running = self.launch(id, command, cancel.signal.clone());
                rt::boxed(async move {
                    let result = running.await?;
                    Ok((result.exit_code != 0).then(|| t!("Couldn't install. {result}", result = failure_reason(&result))))
                })
            }
            Err(error) => {
                self.cancels.borrow_mut().shift_remove(&id);
                self.fail(id, t!("Couldn't install. {error}", error = describe_error(&error)));
                return rt::ready(());
            }
        };
        let this = self.clone();
        rt::boxed(async move {
            let problem = rt::caught(work).await.flatten().unwrap_or_else(|error| Some(t!("Couldn't install. {error}", error = describe_error(&error))));
            this.cancels.borrow_mut().shift_remove(&id);
            if let Some(problem) = problem {
                this.fail(id, problem);
                return;
            }
            this.set(id, SettingsSetupJobState::Done, tc!("settings-setup", "Installed."));
            if this.closed.get() {
                return;
            }
            if let Err(error) = rt::caught(async { (this.hooks.finished)(id).await }).await.flatten() {
                jskit::console_error!("[settings-setup] {id} 설치 뒤 재조립 실패: {}", describe_error(&error));
            }
        })
    }

    fn fail(&self, id: SettingsSetupID, detail: String) {
        self.set(id, SettingsSetupJobState::Failed, detail);
    }

    fn set(&self, id: SettingsSetupID, state: SettingsSetupJobState, detail: String) {
        self.jobs.borrow_mut().insert(id, SettingsSetupJob { id, state, detail });
        if !self.closed.get() {
            (self.hooks.changed)(self.value());
        }
    }
}
