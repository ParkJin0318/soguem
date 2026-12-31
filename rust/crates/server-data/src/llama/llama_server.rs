use std::cell::{Cell, RefCell};
use std::fs::File;
use std::process::Stdio;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::child::heed_signals;
use jskit::rt::{self, Deferred, Timer};
use jskit::{Result, err, json, num, text, time};
use serde::Serialize;
use serde::de::DeserializeOwned;
use shared_base::{error_message, t};
use tokio::process::{Child, Command};

use super::models::ModelSpec;
use super::unix_http::unix_request;
use crate::js_space::words;
use crate::process_alive::process_alive;
use crate::process_runner::user_tool_path;
use crate::sys::{exists, join, read_dir, read_text, remove_file, system_error, tmpdir, write_file_with_mode};

pub const IDLE_MS: u64 = 120_000;
const START_TIMEOUT_MS: i64 = 60_000;
const REQUEST_TIMEOUT_MS: u64 = 600_000;
const HEALTH_TIMEOUT_MS: u64 = 2000;
const PREFIX: &str = "soguem-llama-";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlamaError(pub String);

impl std::fmt::Display for LlamaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LlamaError {}

pub fn find_llama_server(env: &IndexMap<String, String>) -> Option<String> {
    if let Some(chosen) = env.get("SOGUEM_LLAMA_SERVER").filter(|path| !path.is_empty()) {
        return Some(chosen.clone());
    }
    let path = user_tool_path(Some(env.get("PATH").map_or("", String::as_str)));
    path.split(':').filter(|directory| !directory.is_empty()).map(|directory| join(&[directory, "llama-server"])).find(|path| exists(path))
}

fn is_llama(pid: i64) -> bool {
    let command = std::process::Command::new("ps").args(["-o", "command=", "-p", &pid.to_string()]).stderr(Stdio::null()).output();
    command.is_ok_and(|output| words(&String::from_utf8_lossy(&output.stdout)).take(2).any(|word| word.ends_with("llama-server")))
}

fn positive_pid(text: &str) -> Option<i64> {
    let pid = num::parse(text);
    (pid > 0.0 && pid.fract() == 0.0).then_some(pid as i64)
}

fn terminate(pid: i64) {
    if let Ok(pid) = libc::pid_t::try_from(pid) {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
}

pub fn reap_orphans(directory: Option<&str>) -> Result<i64> {
    let directory = directory.map_or_else(tmpdir, str::to_owned);
    let mut reaped = 0;
    for name in read_dir(&directory).unwrap_or_default() {
        let Some((stem, kind)) = name.rsplit_once('.').filter(|(stem, kind)| stem.starts_with(PREFIX) && matches!(*kind, "log" | "pid")) else {
            continue;
        };
        let Some(owner) = stem.rsplit('-').next().and_then(positive_pid) else { continue };
        if process_alive(owner) {
            continue;
        }
        if kind == "log" {
            remove_file(&join(&[&directory, &name]))?;
            continue;
        }
        let base = join(&[&directory, stem]);
        let child = read_text(&format!("{base}.pid")).ok().and_then(|pid| positive_pid(jskit::text::trim(&pid)));
        if let Some(child) = child.filter(|child| process_alive(*child) && is_llama(*child)) {
            terminate(child);
            reaped += 1;
        }
        for suffix in [".pid", ".sock", ".log"] {
            remove_file(&format!("{base}{suffix}"))?;
        }
    }
    Ok(reaped)
}

#[derive(Clone)]
pub struct LlamaServerInit {
    pub name: String,
    pub model: ModelSpec,
    pub model_path: Rc<dyn Fn() -> String>,
    pub executable: Option<Rc<dyn Fn() -> Option<String>>>,
    pub idle_ms: Option<u64>,
    pub directory: Option<String>,
}

impl LlamaServerInit {
    pub fn new(name: impl Into<String>, model: ModelSpec, model_path: impl Fn() -> String + 'static) -> Self {
        LlamaServerInit { name: name.into(), model, model_path: Rc::new(model_path), executable: None, idle_ms: None, directory: None }
    }
}

struct Running {
    pid: i64,
    child: RefCell<Child>,
    socket: String,
}

impl Running {
    fn alive(&self) -> bool {
        matches!(self.child.borrow_mut().try_wait(), Ok(None))
    }

    fn stop(&self) {
        if self.alive() {
            terminate(self.pid);
        }
        let base = self.socket.trim_end_matches(".sock");
        for suffix in [".sock", ".pid"] {
            let _ = remove_file(&format!("{base}{suffix}"));
        }
    }
}

type Starting = Deferred<Result<Rc<Running>>>;

pub struct LlamaServer {
    init: LlamaServerInit,
    running: RefCell<Option<Rc<Running>>>,
    starting: RefCell<Option<Starting>>,
    idle_timer: RefCell<Option<Timer>>,
    inflight: Cell<usize>,
}

struct Inflight(Rc<LlamaServer>);

impl Drop for Inflight {
    fn drop(&mut self) {
        self.0.inflight.set(self.0.inflight.get() - 1);
        self.0.arm_idle();
    }
}

impl LlamaServer {
    pub fn new(init: LlamaServerInit) -> Rc<Self> {
        Rc::new(LlamaServer { init, running: RefCell::default(), starting: RefCell::default(), idle_timer: RefCell::default(), inflight: Cell::new(0) })
    }

    pub fn name(&self) -> &str {
        &self.init.name
    }

    pub fn pid(&self) -> Option<i64> {
        self.running.borrow().as_ref().map(|running| running.pid)
    }

    pub fn is_running(&self) -> bool {
        self.running.borrow().as_ref().is_some_and(|running| running.alive())
    }

    fn base(&self) -> String {
        let directory = self.init.directory.clone().unwrap_or_else(tmpdir);
        join(&[&directory, &format!("{PREFIX}{}-{}", self.init.name, std::process::id())])
    }

    fn idle_ms(&self) -> u64 {
        self.init.idle_ms.unwrap_or(IDLE_MS)
    }

    async fn start(&self) -> Result<Rc<Running>> {
        let executable = match &self.init.executable {
            Some(executable) => executable(),
            None => find_llama_server(&crate::postgres::distribution::process_env()),
        };
        let Some(executable) = executable else {
            return Err(LlamaError(t!("llama-server isn't installed. Install it with brew install llama.cpp.")).into());
        };
        reap_orphans(self.init.directory.as_deref())?;
        let base = self.base();
        let (socket, log_path) = (format!("{base}.sock"), format!("{base}.log"));
        remove_file(&socket)?;
        let running = Rc::new(self.launch(&executable, &socket, &log_path)?);
        write_file_with_mode(&format!("{base}.pid"), running.pid.to_string(), 0o600)?;
        let deadline = time::now_ms() + START_TIMEOUT_MS;
        while !healthy(&socket).await {
            if !running.alive() || time::now_ms() > deadline {
                let log = read_text(&log_path).unwrap_or_default();
                let tail = text::slice_from(&log, -600);
                running.stop();
                return Err(LlamaError(t!("llama-server ({name}) didn't start: {tail}", name = &self.init.name, tail = tail)).into());
            }
            rt::sleep(20).await;
        }
        Ok(running)
    }

    fn launch(&self, executable: &str, socket: &str, log_path: &str) -> Result<Running> {
        let named = |error: std::io::Error| system_error(&error, "open", &format!("'{log_path}'"));
        let log = File::create(log_path).map_err(named)?;
        let mut command = Command::new(executable);
        command
            .args(["-m", &(self.init.model_path)(), "--host", socket, "--sleep-idle-seconds", &self.idle_ms().div_ceil(1000).to_string()])
            .args(self.init.model.args)
            .env("MallocSpaceEfficient", "1")
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(named)?)
            .stderr(log);
        let child = heed_signals(&mut command).spawn().map_err(|error| system_error(&error, "posix_spawn", &format!("'{executable}'")))?;
        let pid = child.id().map_or(0, i64::from);
        Ok(Running { pid, child: RefCell::new(child), socket: socket.to_owned() })
    }

    async fn ensure(self: &Rc<Self>) -> Result<Rc<Running>> {
        if self.is_running() {
            return Ok(self.running.borrow().clone().expect("checked above"));
        }
        self.running.replace(None);
        let held = self.starting.borrow().clone();
        let starting = held.unwrap_or_else(|| {
            let server = self.clone();
            let starting = rt::start(async move {
                let started = rt::caught(server.start()).await.flatten();
                server.starting.replace(None);
                started
            });
            self.starting.replace(Some(starting.clone()));
            starting
        });
        let running = starting.wait().await?;
        self.running.replace(Some(running.clone()));
        Ok(running)
    }

    pub async fn post<T: DeserializeOwned>(self: &Rc<Self>, path: &str, body: &(impl Serialize + ?Sized)) -> Result<T> {
        self.inflight.set(self.inflight.get() + 1);
        let _inflight = Inflight(self.clone());
        if let Some(timer) = &*self.idle_timer.borrow() {
            timer.clear();
        }
        let running = self.ensure().await?;
        let name = &self.init.name;
        let response = unix_request(&running.socket, "POST", path, Some(&json::stringify(body)), Some(REQUEST_TIMEOUT_MS))
            .await
            .map_err(|error| LlamaError(format!("llama-server({name}) {path}: {}", error_message(error))))?;
        if response.status != 200 {
            let shown = text::slice(&response.body, 0, 300);
            return Err(LlamaError(format!("llama-server({name}) {path} {}: {shown}", response.status)).into());
        }
        serde_json::from_str(&response.body).map_err(|error| json::read(&response.body).err().map_or_else(|| error.into(), |reason| err!("{reason}")))
    }

    pub async fn tokenize(self: &Rc<Self>, text: &str, special: Option<bool>) -> Result<Vec<i64>> {
        #[derive(serde::Deserialize)]
        struct Tokens {
            tokens: Vec<i64>,
        }
        let body = jskit::value!({ "content": text, "add_special": false, "parse_special": special.unwrap_or(true) });
        Ok(self.post::<Tokens>("/tokenize", &body).await?.tokens)
    }

    fn arm_idle(self: &Rc<Self>) {
        if self.inflight.get() > 0 {
            return;
        }
        let server = Rc::downgrade(self);
        let timer = rt::set_timeout(self.idle_ms(), move || {
            if let Some(server) = server.upgrade() {
                server.close();
            }
        });
        if let Some(earlier) = self.idle_timer.replace(Some(timer)) {
            earlier.clear();
        }
    }

    pub fn close(&self) {
        if let Some(timer) = self.idle_timer.take() {
            timer.clear();
        }
        if let Some(running) = self.running.take() {
            running.stop();
        }
    }
}

async fn healthy(socket: &str) -> bool {
    unix_request(socket, "GET", "/health", None, Some(HEALTH_TIMEOUT_MS)).await.is_ok_and(|response| response.status == 200)
}
