use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::sync::Once;

use agent_drivers::testing::until_within;
use feature_devices::{ByteStream, SpawnHelper, SpawnOptions, SpawnedHelper};
use futures::StreamExt;
use httpkit::Bytes;
use indexmap::IndexMap;
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Result, regex};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use tokio::sync::mpsc;

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        let home = std::env::temp_dir().join(format!("soguem-devices-home-{}", std::process::id()));
        unsafe {
            std::env::set_var("SOGUEM_HOME", &home);
            std::env::set_var("SOGUEM_CLI_APP_HOME", &home);
        }
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

pub fn run<T>(work: impl Future<Output = T>) -> T {
    korean();
    rt::run(work)
}

pub fn golden(name: &str) -> Value {
    korean();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.json"));
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

pub fn read<T: DeserializeOwned>(value: &Value) -> T {
    T::deserialize(value).unwrap_or_else(|error| panic!("{error}: {value}"))
}

pub fn list(value: &Value) -> &Vec<Value> {
    value.as_array().unwrap_or_else(|| panic!("배열이 아니다: {value}"))
}

pub fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_else(|| panic!("글이 아니다: {value}"))
}

pub fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or_else(|| panic!("수가 아니다: {value}"))
}

pub fn bytes(value: &Value) -> Vec<u8> {
    let source = text(value);
    (0..source.len()).step_by(2).map(|at| u8::from_str_radix(&source[at..at + 2], 16).unwrap()).collect()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn difference(path: &str, actual: &Value, expected: &Value) -> Option<String> {
    match (actual, expected) {
        (Value::Number(left), Value::Number(right)) if left.as_f64() == right.as_f64() => None,
        (Value::Array(left), Value::Array(right)) => left
            .iter()
            .zip(right)
            .enumerate()
            .find_map(|(at, (left, right))| difference(&format!("{path}[{at}]"), left, right))
            .or_else(|| (left.len() != right.len()).then(|| format!("{path}: 길이 {} != {}", left.len(), right.len()))),
        (Value::Object(left), Value::Object(right)) => {
            let (names, wanted): (Vec<_>, Vec<_>) = (left.keys().collect(), right.keys().collect());
            if names != wanted {
                return Some(format!("{path}: 열쇠 {names:?} != {wanted:?}"));
            }
            left.iter().find_map(|(key, value)| difference(&format!("{path}.{key}"), value, &right[key]))
        }
        _ if actual == expected => None,
        _ => Some(format!("{path}:\n  러스트 {actual}\n  원본   {expected}")),
    }
}

#[track_caller]
pub fn same(actual: &impl Serialize, expected: &Value, context: &Value) {
    let actual = serde_json::to_value(actual).unwrap();
    if let Some(difference) = difference("$", &actual, expected) {
        panic!("{difference}\n---\n{context}");
    }
}

fn holds(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => expected.iter().all(|(key, value)| actual.get(key).is_some_and(|actual| holds(actual, value))),
        _ => jskit::json::equals(actual, expected),
    }
}

#[track_caller]
pub fn matches(actual: &impl Serialize, expected: Value) {
    let actual = serde_json::to_value(actual).unwrap();
    assert!(holds(&actual, &expected), "{actual}\n---\n{expected}");
}

#[track_caller]
pub fn failure<T>(result: Result<T>) -> String {
    match result {
        Ok(_) => panic!("던지지 않았다"),
        Err(error) => error.to_string(),
    }
}

#[track_caller]
pub fn contains(text: &str, part: &str) {
    assert!(text.contains(part), "{text:?} 에 {part:?} 가 없다");
}

pub fn temporary(prefix: &str) -> tempfile::TempDir {
    tempfile::Builder::new().prefix(prefix).tempdir().unwrap()
}

pub fn path_of(folder: &tempfile::TempDir) -> String {
    folder.path().to_str().unwrap().to_owned()
}

pub const PATIENCE_MS: u64 = 30_000;

pub async fn until(met: impl Fn() -> bool) -> Result<()> {
    until_within(met, PATIENCE_MS).await
}

pub async fn wait(ms: u64) {
    tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
}

type Pipe = mpsc::UnboundedSender<Bytes>;

fn pipe() -> (RefCell<Option<Pipe>>, RefCell<Option<ByteStream>>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let stream = futures::stream::unfold(receiver, |mut receiver| async move { receiver.recv().await.map(|chunk| (chunk, receiver)) });
    (RefCell::new(Some(sender)), RefCell::new(Some(stream.boxed_local())))
}

pub struct FakeProcess {
    pub command: Vec<String>,
    pub written: RefCell<Vec<String>>,
    pub signals: RefCell<Vec<Option<String>>>,
    pub on_write: RefCell<Option<Rc<dyn Fn(&str)>>>,
    pub on_kill: RefCell<Option<Rc<dyn Fn(Option<&str>)>>>,
    out: RefCell<Option<Pipe>>,
    err: RefCell<Option<Pipe>>,
    stdout: RefCell<Option<ByteStream>>,
    stderr: RefCell<Option<ByteStream>>,
    exited: Deferred<i64>,
}

impl FakeProcess {
    pub fn new(command: &[String]) -> Rc<Self> {
        let ((out, stdout), (err, stderr)) = (pipe(), pipe());
        Rc::new(FakeProcess {
            command: command.to_vec(),
            written: RefCell::default(),
            signals: RefCell::default(),
            on_write: RefCell::default(),
            on_kill: RefCell::default(),
            out,
            err,
            stdout,
            stderr,
            exited: Deferred::new(),
        })
    }

    pub fn emit(&self, data: impl AsRef<[u8]>) {
        if let Some(out) = self.out.borrow().as_ref() {
            let _ = out.send(Bytes::copy_from_slice(data.as_ref()));
        }
    }

    pub fn error(&self, text: &str) {
        if let Some(err) = self.err.borrow().as_ref() {
            let _ = err.send(Bytes::copy_from_slice(text.as_bytes()));
        }
    }

    pub fn end(&self, code: i64) {
        if self.ended() {
            return;
        }
        self.out.take();
        self.err.take();
        self.exited.resolve(code);
    }

    pub fn ended(&self) -> bool {
        self.out.borrow().is_none()
    }
}

impl SpawnedHelper for FakeProcess {
    fn stdout(&self) -> ByteStream {
        self.stdout.take().unwrap()
    }

    fn stderr(&self) -> ByteStream {
        self.stderr.take().unwrap()
    }

    fn write(&self, text: &str) {
        self.written.borrow_mut().push(text.to_owned());
        let on_write = self.on_write.borrow().clone();
        if let Some(on_write) = on_write {
            on_write(text);
        }
    }

    fn kill(&self, signal: Option<&str>) {
        self.signals.borrow_mut().push(signal.map(str::to_owned));
        let on_kill = self.on_kill.borrow().clone();
        if let Some(on_kill) = on_kill {
            on_kill(signal);
        }
        self.end(143);
    }

    fn exited(&self) -> Deferred<i64> {
        self.exited.clone()
    }
}

pub type Spawned = Rc<RefCell<Vec<Rc<FakeProcess>>>>;

pub fn fake_spawn(make: impl Fn(&Rc<FakeProcess>) + 'static) -> (SpawnHelper, Spawned) {
    let spawned = Spawned::default();
    let made = spawned.clone();
    let spawn: SpawnHelper = Rc::new(move |command: &[String], _: SpawnOptions| {
        let process = FakeProcess::new(command);
        made.borrow_mut().push(process.clone());
        make(&process);
        Ok(process as Rc<dyn SpawnedHelper>)
    });
    (spawn, spawned)
}

pub fn soon(work: impl FnOnce() + 'static) {
    rt::spawn(async move { work() });
}

#[derive(Default)]
pub struct Reply {
    pub output: String,
    pub code: i64,
}

impl Reply {
    pub fn text(output: &str) -> Option<Reply> {
        Some(Reply { output: output.to_owned(), code: 0 })
    }

    pub fn done() -> Option<Reply> {
        Some(Reply::default())
    }
}

pub type Commands = Rc<RefCell<Vec<String>>>;

pub fn shell_responder(process: &Rc<FakeProcess>, answer: impl Fn(&str) -> Option<Reply> + 'static) -> Commands {
    let commands = Commands::default();
    let (seen, target) = (commands.clone(), Rc::downgrade(process));
    let pattern = regex::js(r#"^([\s\S]*) 2>&1; echo "(__soguem_\w+) (\d+) \$\?"\n$"#, "");
    process.on_write.replace(Some(Rc::new(move |text| {
        let Some(found) = pattern.captures(text).unwrap() else { return };
        let part = |index: usize| found.get(index).unwrap().as_str().to_owned();
        seen.borrow_mut().push(part(1));
        let Some(reply) = answer(&part(1)) else { return };
        let output = if reply.output.is_empty() { String::new() } else { format!("{}\n", reply.output) };
        let line = format!("{output}{} {} {}\n", part(2), part(3), reply.code);
        if let Some(process) = target.upgrade() {
            soon(move || process.emit(line));
        }
    })));
    commands
}

pub fn succeeded(stdout: &str) -> ProcessResult {
    ProcessResult { exit_code: 0, stdout: stdout.to_owned(), stderr: String::new(), stdout_bytes: None }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    pub words: Vec<String>,
    pub environment: Option<IndexMap<String, String>>,
}

type Answer = Box<dyn Fn(&[&str], &ProcessRunOptions) -> ProcessResult>;

pub struct FakeRunner {
    pub calls: RefCell<Vec<Call>>,
    pub answer: RefCell<Answer>,
}

impl FakeRunner {
    pub fn new(answer: impl Fn(&[&str], &ProcessRunOptions) -> ProcessResult + 'static) -> Rc<Self> {
        Rc::new(FakeRunner { calls: RefCell::default(), answer: RefCell::new(Box::new(answer)) })
    }

    pub fn commands(&self) -> Vec<String> {
        self.calls.borrow().iter().map(|call| call.words.join(" ")).collect()
    }
}

impl ProcessRunning for FakeRunner {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        let words = [&[executable], args].concat();
        let environment = options.environment.clone();
        self.calls.borrow_mut().push(Call { words: words.iter().map(|word| (*word).to_owned()).collect(), environment });
        rt::ready(Ok(self.answer.borrow()(&words, &options)))
    }
}
