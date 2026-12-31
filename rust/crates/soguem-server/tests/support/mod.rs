#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::sync::Once;

use jskit::rt::{self, Deferred, LocalFuture, boxed, ready};
use jskit::{Error, Result};
use server_data::{CancellableProcessRunning, OnLaunch, OnLine, ProcessResult, ProcessRunOptions, ProcessRunning};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

pub fn run<T>(work: impl Future<Output = T>) -> T {
    korean();
    rt::run(work)
}

pub async fn settle() {
    for _ in 0..40 {
        rt::tick().await;
    }
}

pub fn exited(exit_code: i64, stdout: &str, stderr: &str) -> ProcessResult {
    ProcessResult { exit_code, stdout: stdout.into(), stderr: stderr.into(), ..Default::default() }
}

pub struct FakeRun {
    pub command: Vec<String>,
    pub line: OnLine,
    pub killed: Rc<Cell<bool>>,
    done: Deferred<Result<ProcessResult>>,
}

impl FakeRun {
    pub fn exit(&self, result: ProcessResult) {
        self.done.resolve(Ok(result));
    }

    pub fn fail(&self, error: impl Into<Error>) {
        self.done.resolve(Err(error.into()));
    }
}

#[derive(Default)]
pub struct FakeRunner {
    pub runs: RefCell<Vec<Rc<FakeRun>>>,
}

impl FakeRunner {
    pub fn at(&self, index: usize) -> Rc<FakeRun> {
        self.runs.borrow()[index].clone()
    }

    pub fn count(&self) -> usize {
        self.runs.borrow().len()
    }

    pub fn first_args(&self) -> Vec<String> {
        self.runs.borrow().iter().map(|run| run.command[1].clone()).collect()
    }
}

impl ProcessRunning for FakeRunner {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.run_streaming(executable, args, options, Rc::new(|_| {}), None)
    }
}

impl CancellableProcessRunning for FakeRunner {
    fn run_streaming(
        &self,
        executable: &str,
        args: &[&str],
        _options: ProcessRunOptions,
        on_line: OnLine,
        on_launch: Option<OnLaunch>,
    ) -> LocalFuture<Result<ProcessResult>> {
        let command = std::iter::once(executable).chain(args.iter().copied()).map(str::to_owned).collect();
        let run = Rc::new(FakeRun { command, line: on_line, killed: Rc::default(), done: Deferred::new() });
        self.runs.borrow_mut().push(run.clone());
        if let Some(on_launch) = on_launch {
            let launched = run.clone();
            on_launch(Rc::new(move || {
                launched.killed.set(true);
                launched.exit(exited(143, "", ""));
            }));
        }
        boxed(async move { run.done.wait().await })
    }
}

pub struct Answering {
    pub calls: RefCell<Vec<Vec<String>>>,
    pub answer: ProcessResult,
}

impl Answering {
    pub fn new(answer: ProcessResult) -> Rc<Self> {
        Rc::new(Self { calls: RefCell::default(), answer })
    }
}

impl ProcessRunning for Answering {
    fn run(&self, executable: &str, args: &[&str], _options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.calls.borrow_mut().push(std::iter::once(executable).chain(args.iter().copied()).map(str::to_owned).collect());
        ready(Ok(self.answer.clone()))
    }
}

impl CancellableProcessRunning for Answering {
    fn run_streaming(
        &self,
        executable: &str,
        args: &[&str],
        options: ProcessRunOptions,
        _on_line: OnLine,
        _on_launch: Option<OnLaunch>,
    ) -> LocalFuture<Result<ProcessResult>> {
        self.run(executable, args, options)
    }
}

#[track_caller]
pub fn matches(actual: impl serde::Serialize, expected: serde_json::Value) {
    let actual = serde_json::to_value(actual).unwrap();
    for (key, value) in expected.as_object().unwrap() {
        assert_eq!(actual.get(key), Some(value), "{key}");
    }
}
