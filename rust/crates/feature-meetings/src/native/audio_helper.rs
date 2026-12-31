use std::cell::{Cell, RefCell};
use std::ops::ControlFlow;
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Stdio};
use std::rc::Rc;

use futures::StreamExt;
use httpkit::{BodyStream, Bytes};
use indexmap::IndexMap;
use jskit::child::heed_signals;
use jskit::rt::{self, Deferred, LocalFuture, Timer, Unsubscribe, boxed, ready};
use jskit::time::now_ms;
use jskit::{Error, LineBuffer, Result, bail, err, json, num, text};
use serde_json::Value;
use server_data::sys::system_error;
use server_host::{ClientRegistry, HelperProcess, NoClientError};
use shared_base::t;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc;

use crate::async_stream::AsyncStream;
use crate::meeting::recorded_audio;
use crate::ports::{AudioMixing, CallSignaling, ConferencingWindow, MeetingRecording, MixInput, RecordedAudio, RecordingLevels, TrackProbing};

pub type HelperSpawning = Rc<dyn Fn(&[String]) -> Result<Rc<dyn HelperProcess>>>;

const READ_SIZE: usize = 16 * 1024;
const SIGNAL_EXIT_BASE: i32 = 128;

fn exit_code(status: ExitStatus) -> i64 {
    i64::from(status.code().or_else(|| status.signal().map(|signal| SIGNAL_EXIT_BASE + signal)).unwrap_or(1))
}

struct LocalHelperProcess {
    stdout: RefCell<Option<ChildStdout>>,
    exited: Deferred<i64>,
    input: RefCell<Option<mpsc::UnboundedSender<String>>>,
}

async fn feed(mut stdin: ChildStdin, mut lines: mpsc::UnboundedReceiver<String>) {
    while let Some(line) = lines.recv().await {
        if stdin.write_all(line.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
            break;
        }
    }
}

fn body_of(stdout: ChildStdout) -> BodyStream {
    futures::stream::unfold(Some(stdout), |stdout| async move {
        let mut stdout = stdout?;
        let mut chunk = Vec::with_capacity(READ_SIZE);
        match stdout.read_buf(&mut chunk).await {
            Ok(0) => None,
            Ok(_) => Some((Ok(Bytes::from(chunk)), Some(stdout))),
            Err(error) => Some((Err(error.into()), None)),
        }
    })
    .boxed_local()
}

fn spawn_child(helper_path: &str, args: &[String], stdin: Stdio, stderr: Stdio) -> Result<Child> {
    heed_signals(Command::new(helper_path).args(args).stdin(stdin).stdout(Stdio::piped()).stderr(stderr))
        .spawn()
        .map_err(|error| system_error(&error, "posix_spawn", &format!("'{helper_path}'")).into())
}

impl LocalHelperProcess {
    fn spawn(helper_path: &str, args: &[String]) -> Result<Self> {
        let mut child = spawn_child(helper_path, args, Stdio::piped(), Stdio::inherit())?;
        let (sender, receiver) = mpsc::unbounded_channel();
        if let Some(stdin) = child.stdin.take() {
            rt::spawn(feed(stdin, receiver));
        }
        let stdout = RefCell::new(child.stdout.take());
        let exited = rt::start(async move { child.wait().await.map_or(1, exit_code) });
        Ok(LocalHelperProcess { stdout, exited, input: RefCell::new(Some(sender)) })
    }
}

impl HelperProcess for LocalHelperProcess {
    fn stdout(&self) -> BodyStream {
        self.stdout.take().map_or_else(|| futures::stream::empty().boxed_local(), body_of)
    }

    fn exited(&self) -> Deferred<i64> {
        self.exited.clone()
    }

    fn write(&self, data: &str) {
        if let Some(input) = &*self.input.borrow() {
            let _ = input.send(data.to_owned());
        }
    }

    fn close(&self) {
        self.input.take();
    }
}

pub fn local_helper(helper_path: &str) -> HelperSpawning {
    let helper_path = helper_path.to_owned();
    Rc::new(move |args| Ok(Rc::new(LocalHelperProcess::spawn(&helper_path, args)?)))
}

pub fn client_helper(clients: Rc<ClientRegistry>) -> HelperSpawning {
    Rc::new(move |args| clients.current().ok_or_else(NoClientError::new)?.spawn_helper(args))
}

async fn json_lines(mut stream: BodyStream, mut each: impl FnMut(Value) -> ControlFlow<()>) {
    let mut lines = LineBuffer::new();
    while let Some(Ok(chunk)) = stream.next().await {
        for line in lines.push(&chunk) {
            if let Some(value) = json::parse(&line)
                && each(value).is_break()
            {
                return;
            }
        }
    }
}

fn text_of(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_owned)
}

#[derive(Clone)]
pub struct HelperRecorderOptions {
    pub spawn: HelperSpawning,
    pub recordings_directory: String,
    pub boosts_input_volume: Option<bool>,
}

struct RecorderState {
    process: RefCell<Option<Rc<dyn HelperProcess>>>,
    stopped: RefCell<Option<Deferred<Result<RecordedAudio>>>>,
    levels: RefCell<Rc<AsyncStream<RecordingLevels>>>,
    mic_gave_up: RefCell<Option<Rc<dyn Fn()>>>,
}

pub struct HelperRecorder {
    options: HelperRecorderOptions,
    state: Rc<RecorderState>,
}

fn same_process(left: Option<&Rc<dyn HelperProcess>>, right: &Rc<dyn HelperProcess>) -> bool {
    left.is_some_and(|left| std::ptr::addr_eq(Rc::as_ptr(left), Rc::as_ptr(right)))
}

fn level_stream() -> Rc<AsyncStream<RecordingLevels>> {
    Rc::new(AsyncStream::new(Some(1)))
}

impl RecorderState {
    async fn follow(self: Rc<Self>, child: Rc<dyn HelperProcess>, started: Deferred<Result<()>>, stopped: Deferred<Result<RecordedAudio>>) {
        let levels = self.levels.borrow().clone();
        let mut ended = false;
        json_lines(child.stdout(), |event| {
            match event.get("event").and_then(Value::as_str) {
                Some("started") => {
                    started.resolve(Ok(()));
                }
                Some("micGaveUp") => {
                    let listener = self.mic_gave_up.borrow().clone();
                    if let Some(listener) = listener {
                        let _ = rt::attempt(|| listener());
                    }
                }
                Some("level") => {
                    let level = |key: &str| event.get(key).and_then(Value::as_f64);
                    levels.r#yield(RecordingLevels { mic: level("value").unwrap_or_default(), system: level("system") });
                }
                Some("stopped") => {
                    ended = true;
                    stopped.resolve(Ok(recorded_audio(RecordedAudio {
                        system_audio_path: text_of(&event, "system"),
                        mic_path: text_of(&event, "mic"),
                        mic_start_offset: event.get("micStartOffset").and_then(Value::as_f64).unwrap_or_default(),
                    })));
                }
                Some("error") => {
                    ended = true;
                    let error = Error::msg(text_of(&event, "message").unwrap_or_default());
                    started.resolve(Err(error.clone()));
                    stopped.resolve(Err(error));
                }
                _ => {}
            }
            ControlFlow::Continue(())
        })
        .await;
        let code = child.exited().wait().await;
        if !ended {
            let error = err!("{}", t!("The audio helper quit unexpectedly (exit code {code})", code = code));
            started.resolve(Err(error.clone()));
            stopped.resolve(Err(error));
        }
        levels.finish();
        if same_process(self.process.borrow().as_ref(), &child) {
            self.process.take();
        }
    }
}

impl HelperRecorder {
    pub fn new(options: HelperRecorderOptions) -> Self {
        let state =
            RecorderState { process: RefCell::default(), stopped: RefCell::default(), levels: RefCell::new(level_stream()), mic_gave_up: RefCell::default() };
        HelperRecorder { options, state: Rc::new(state) }
    }

    fn launch(&self, meeting_id: &str) -> Result<Deferred<Result<()>>> {
        if self.state.process.borrow().is_some() {
            bail!("{}", t!("Already recording"));
        }
        let mut command = vec!["record".to_owned(), self.options.recordings_directory.clone(), meeting_id.to_owned()];
        if self.options.boosts_input_volume == Some(false) {
            command.push("--no-boost".to_owned());
        }
        let child = (self.options.spawn)(&command)?;
        let (started, stopped) = (Deferred::new(), Deferred::new());
        self.state.process.replace(Some(child.clone()));
        self.state.levels.replace(level_stream());
        self.state.stopped.replace(Some(stopped.clone()));
        rt::spawn(self.state.clone().follow(child, started.clone(), stopped));
        Ok(started)
    }

    fn send(&self, command: &str) {
        let process = self.state.process.borrow().clone();
        if let Some(process) = process {
            process.write(&format!("{command}\n"));
        }
    }
}

impl MeetingRecording for HelperRecorder {
    fn start(&self, meeting_id: &str) -> LocalFuture<Result<()>> {
        match self.launch(meeting_id) {
            Ok(started) => boxed(async move { started.wait().await }),
            Err(error) => ready(Err(error)),
        }
    }

    fn stop(&self) -> LocalFuture<Result<RecordedAudio>> {
        let stopped = self.state.stopped.borrow().clone().filter(|_| self.state.process.borrow().is_some());
        let Some(stopped) = stopped else { return ready(Err(err!("{}", t!("Not recording")))) };
        self.send("stop");
        boxed(async move { stopped.wait().await })
    }

    fn levels(&self) -> Option<Rc<AsyncStream<RecordingLevels>>> {
        Some(self.state.levels.borrow().clone())
    }

    fn set_paused(&self, paused: bool) {
        self.send(if paused { "pause" } else { "resume" });
    }

    fn on_mic_gave_up(&self, listener: Rc<dyn Fn()>) {
        self.state.mic_gave_up.replace(Some(listener));
    }

    fn retry_mic(&self) {
        self.send("retry-mic");
    }
}

fn read_answer(stdout: &str, command: &str, unanswered: impl FnOnce() -> String) -> Result<Value> {
    let last = text::trim(stdout).rsplit('\n').next().unwrap_or_default();
    let value = json::parse(last).ok_or_else(|| err!("{}", unanswered()))?;
    if !value.is_object() && !value.is_array() {
        bail!("{}", t!("Couldn't read the audio helper's response ({args})", args = command));
    }
    match text_of(&value, "error") {
        Some(error) => bail!("{error}"),
        None => Ok(value),
    }
}

fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

fn call(helper_path: &str, args: &[&str]) -> LocalFuture<Result<Value>> {
    let command = args.first().copied().unwrap_or_default().to_owned();
    let running = spawn_child(helper_path, &owned(args), Stdio::null(), Stdio::piped()).map(Child::wait_with_output);
    boxed(async move {
        let output = running?.await?;
        let stdout = String::from_utf8_lossy(&output.stdout);
        read_answer(&stdout, &command, || {
            let stderr = String::from_utf8_lossy(&output.stderr);
            t!(
                "The audio helper didn't respond ({args}, exit code {code}): {stderr}",
                args = command.as_str(),
                code = exit_code(output.status),
                stderr = text::trim(&stderr),
            )
        })
    })
}

fn call_via(spawn: &HelperSpawning, args: &[&str]) -> LocalFuture<Result<Value>> {
    let command = args.first().copied().unwrap_or_default().to_owned();
    let child = match spawn(&owned(args)) {
        Ok(child) => child,
        Err(error) => return ready(Err(error)),
    };
    child.close();
    boxed(async move {
        let mut stdout = Vec::new();
        let mut stream = child.stdout();
        while let Some(chunk) = stream.next().await {
            stdout.extend_from_slice(&chunk?);
        }
        let code = child.exited().wait().await;
        read_answer(&String::from_utf8_lossy(&stdout), &command, || {
            t!("The audio helper didn't respond ({args}, exit code {code})", args = command.as_str(), code = code)
        })
    })
}

#[derive(Clone, Debug)]
pub struct HelperMixer {
    helper_path: String,
}

impl HelperMixer {
    pub fn new(helper_path: &str) -> Self {
        HelperMixer { helper_path: helper_path.to_owned() }
    }
}

impl AudioMixing for HelperMixer {
    fn mix_for_transcription(&self, input: MixInput) -> LocalFuture<Result<Option<String>>> {
        let offset = num::to_string(input.mic_start_offset);
        let mut args = vec!["mix", "--offset", &offset];
        if let Some(system) = &input.system {
            args.extend(["--system", system]);
        }
        if let Some(mic) = &input.mic {
            args.extend(["--mic", mic]);
        }
        let calling = call(&self.helper_path, &args);
        boxed(async move { Ok(text_of(&calling.await?, "output")) })
    }
}

#[derive(Clone, Debug)]
pub struct HelperProbe {
    helper_path: String,
}

impl HelperProbe {
    pub fn new(helper_path: &str) -> Self {
        HelperProbe { helper_path: helper_path.to_owned() }
    }

    fn probe(&self, path: Option<&str>) -> LocalFuture<Option<Value>> {
        let calling = path.map(|path| call(&self.helper_path, &["probe", path]));
        boxed(async move { calling?.await.ok() })
    }
}

impl TrackProbing for HelperProbe {
    fn has_speech(&self, path: Option<&str>) -> LocalFuture<Result<bool>> {
        let probing = self.probe(path);
        boxed(async move { Ok(probing.await.is_some_and(|probed| probed.get("hasSpeech") == Some(&Value::Bool(true)))) })
    }

    fn duration(&self, path: Option<&str>) -> LocalFuture<Result<Option<f64>>> {
        let probing = self.probe(path);
        boxed(async move { Ok(probing.await.and_then(|probed| probed.get("duration")?.as_f64()).filter(|duration| *duration > 0.0)) })
    }
}

const WATCH_RESTART_CAP_SECONDS: u64 = 60;
const WATCH_HEALTHY_SECONDS: f64 = 60.0;

struct SignalWatch {
    self_bundle_id: String,
    watch_spawn: HelperSpawning,
    observers: RefCell<IndexMap<u64, Rc<dyn Fn()>>>,
    next_observer: Cell<u64>,
    watcher: RefCell<Option<Rc<dyn HelperProcess>>>,
    restart: RefCell<Option<Timer>>,
    failures: Cell<u32>,
    mic_app: RefCell<Option<String>>,
}

#[derive(Clone)]
pub struct HelperCallSignals {
    helper_path: String,
    windows: Option<HelperSpawning>,
    watch: Rc<SignalWatch>,
}

impl SignalWatch {
    fn args(&self) -> Vec<&str> {
        if self.self_bundle_id.is_empty() { vec!["signals"] } else { vec!["signals", "--self", &self.self_bundle_id] }
    }

    fn is_watching(&self, child: &Rc<dyn HelperProcess>) -> bool {
        same_process(self.watcher.borrow().as_ref(), child)
    }

    fn start(self: &Rc<Self>) {
        self.restart.take();
        let mut args = self.args();
        args.push("--watch");
        let Ok(child) = (self.watch_spawn)(&owned(&args)) else {
            self.schedule_restart(false);
            return;
        };
        self.watcher.replace(Some(child.clone()));
        rt::spawn(self.clone().follow(child));
    }

    async fn follow(self: Rc<Self>, child: Rc<dyn HelperProcess>) {
        let started_at = now_ms();
        json_lines(child.stdout(), |event| {
            if !self.is_watching(&child) {
                return ControlFlow::Break(());
            }
            self.update(text_of(&event, "micApp"));
            ControlFlow::Continue(())
        })
        .await;
        child.exited().wait().await;
        if self.is_watching(&child) {
            self.watcher.take();
            self.update(None);
            self.schedule_restart((now_ms() - started_at) as f64 / 1000.0 >= WATCH_HEALTHY_SECONDS);
        }
    }

    fn stop(&self) {
        if let Some(restart) = self.restart.take() {
            restart.clear();
        }
        if let Some(child) = self.watcher.take() {
            child.close();
        }
        self.mic_app.take();
        self.failures.set(0);
    }

    fn schedule_restart(self: &Rc<Self>, healthy: bool) {
        if self.observers.borrow().is_empty() {
            return;
        }
        let failures = if healthy { 1 } else { self.failures.get().saturating_add(1) };
        self.failures.set(failures);
        let delay = 1u64.checked_shl(failures - 1).unwrap_or(u64::MAX).min(WATCH_RESTART_CAP_SECONDS);
        let watch = self.clone();
        self.restart.replace(Some(rt::set_timeout(delay * 1000, move || watch.start())));
    }

    fn update(&self, mic_app: Option<String>) {
        if *self.mic_app.borrow() == mic_app {
            return;
        }
        self.mic_app.replace(mic_app);
        let observers: Vec<Rc<dyn Fn()>> = self.observers.borrow().values().cloned().collect();
        for observer in observers {
            observer();
        }
    }
}

impl HelperCallSignals {
    pub fn new(helper_path: &str, self_bundle_id: &str, windows: Option<HelperSpawning>, watch_spawn: Option<HelperSpawning>) -> Self {
        let watch = SignalWatch {
            self_bundle_id: self_bundle_id.to_owned(),
            watch_spawn: watch_spawn.unwrap_or_else(|| local_helper(helper_path)),
            observers: RefCell::default(),
            next_observer: Cell::new(0),
            watcher: RefCell::default(),
            restart: RefCell::default(),
            failures: Cell::new(0),
            mic_app: RefCell::default(),
        };
        HelperCallSignals { helper_path: helper_path.to_owned(), windows, watch: Rc::new(watch) }
    }
}

impl CallSignaling for HelperCallSignals {
    fn conferencing_app_on_microphone(&self) -> LocalFuture<Result<Option<String>>> {
        if !self.watch.observers.borrow().is_empty() {
            return ready(Ok(self.watch.mic_app.borrow().clone()));
        }
        let calling = call(&self.helper_path, &self.watch.args());
        boxed(async move { Ok(calling.await.ok().and_then(|answer| text_of(&answer, "micApp"))) })
    }

    fn conferencing_window(&self, bundle_id: &str) -> LocalFuture<Result<Option<ConferencingWindow>>> {
        let args = ["window", bundle_id];
        let calling = self.windows.as_ref().map_or_else(|| call(&self.helper_path, &args), |windows| call_via(windows, &args));
        let window = |answer: Value| Some(ConferencingWindow { app_name: text_of(&answer, "appName")?, title: text_of(&answer, "title").unwrap_or_default() });
        boxed(async move { Ok(calling.await.ok().and_then(window)) })
    }

    fn observe(&self, on_change: Rc<dyn Fn()>) -> Option<Unsubscribe> {
        let watch = self.watch.clone();
        let key = watch.next_observer.replace(watch.next_observer.get() + 1);
        watch.observers.borrow_mut().insert(key, on_change);
        if watch.observers.borrow().len() == 1 {
            watch.start();
        }
        Some(Rc::new(move || {
            let removed = watch.observers.borrow_mut().shift_remove(&key);
            if removed.is_some() && watch.observers.borrow().is_empty() {
                watch.stop();
            }
        }))
    }
}
