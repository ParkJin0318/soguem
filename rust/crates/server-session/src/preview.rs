use std::cell::RefCell;
use std::process::Stdio;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::child::heed_signals;
use jskit::regex::{RegexExt, js};
use jskit::rt::{self, LocalFuture};
use jskit::time::now_ms;
use jskit::{Result, bail, err, json};
use serde_json::{Value, json};
use server_data::sys::{dirname, exists, join, mkdir_all, read_text, resolve, system_error, write_file};
use shared_base::{error_message, t};
use shared_session::{
    LAUNCH_FILE, LaunchConfiguration, LaunchFile, PREVIEW_SERVER_LIMIT, PreviewServerState, PreviewServerStatus, PreviewState, parse_launch_file,
};
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::process::Command;

use crate::local_commands::SessionEnvironment;
use crate::shell_environment::resolve_executable;

const LOG_LINES: usize = 1_000;
const READY_TIMEOUT_MS: i64 = 90_000;
const POLL_MS: u64 = 300;
const CONNECT_TIMEOUT_MS: u64 = 1_000;
const KILL_AFTER_MS: u64 = 3_000;
const LAST_OUTPUT_MS: u64 = 100;
const DEFAULT_PORT: i64 = 3000;
const PORT_TRIES: i64 = 100;
const FAILURE_LINES: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopSignal {
    Terminate,
    Kill,
}

pub trait SpawnedServer {
    fn pid(&self) -> Option<i64>;
    fn on_output(&self, listener: Box<dyn Fn(&str)>);
    fn on_exit(&self, listener: Box<dyn Fn(Option<i64>)>);
    fn kill(&self, signal: StopSignal);
}

pub struct SpawnOptions {
    pub cwd: String,
    pub env: IndexMap<String, String>,
}

pub trait PreviewSeams {
    fn spawn(&self, command: &str, args: &[String], options: SpawnOptions) -> Result<Rc<dyn SpawnedServer>> {
        Ok(ServerProcess::spawn(command, args, options))
    }

    fn listening(&self, port: i64) -> LocalFuture<bool> {
        rt::boxed(async move {
            let Ok(port) = u16::try_from(port) else { return false };
            matches!(rt::within(CONNECT_TIMEOUT_MS, TcpStream::connect(("127.0.0.1", port))).await, Some(Ok(_)))
        })
    }

    fn free(&self, port: i64) -> LocalFuture<bool> {
        rt::boxed(async move {
            let Ok(port) = u16::try_from(port) else { return false };
            TcpListener::bind(("127.0.0.1", port)).await.is_ok()
        })
    }
}

pub struct SystemSeams;

impl PreviewSeams for SystemSeams {}

#[derive(Default)]
struct ServerProcess {
    pid: Option<u32>,
    outputs: RefCell<Vec<Rc<dyn Fn(&str)>>>,
    exits: RefCell<Vec<Rc<dyn Fn(Option<i64>)>>>,
}

impl ServerProcess {
    fn spawn(program: &str, args: &[String], options: SpawnOptions) -> Rc<Self> {
        let mut command = Command::new(program);
        command.args(args).env_clear().envs(&options.env).current_dir(&options.cwd);
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        let mut child = match heed_signals(&mut command).spawn() {
            Ok(child) => child,
            Err(error) => {
                let process = Rc::new(Self::default());
                let failed = process.clone();
                let missing = !program.contains('/') && resolve_executable(program, options.env.get("PATH").map(String::as_str)).is_none();
                let reason = match missing {
                    true => format!("Executable not found in $PATH: \"{program}\"\n"),
                    false => format!("{}\n", system_error(&error, "posix_spawn", &format!("'{program}'")).message),
                };
                rt::spawn(async move { failed.output(&reason) });
                return process;
            }
        };
        let process = Rc::new(Self { pid: child.id(), ..Self::default() });
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let read = rt::start({
            let process = process.clone();
            async move { _ = futures::join!(process.read(stdout), process.read(stderr)) }
        });
        let ended = process.clone();
        rt::spawn(async move {
            let status = child.wait().await;
            rt::within(LAST_OUTPUT_MS, read.ended()).await;
            let code = status.ok().and_then(|status| status.code()).map(i64::from);
            let listeners = ended.exits.borrow().clone();
            listeners.iter().for_each(|listener| listener(code));
        });
        process
    }

    fn output(&self, text: &str) {
        let listeners = self.outputs.borrow().clone();
        listeners.iter().for_each(|listener| listener(text));
    }

    async fn read(&self, stream: Option<impl AsyncRead + Unpin>) {
        let Some(mut stream) = stream else { return };
        let mut chunk = vec![0; 16 * 1024];
        while let Ok(count @ 1..) = stream.read(&mut chunk).await {
            self.output(&String::from_utf8_lossy(&chunk[..count]));
        }
    }
}

impl SpawnedServer for ServerProcess {
    fn pid(&self) -> Option<i64> {
        self.pid.map(i64::from)
    }

    fn on_output(&self, listener: Box<dyn Fn(&str)>) {
        self.outputs.borrow_mut().push(listener.into());
    }

    fn on_exit(&self, listener: Box<dyn Fn(Option<i64>)>) {
        self.exits.borrow_mut().push(listener.into());
    }

    fn kill(&self, signal: StopSignal) {
        let Some(pid) = self.pid else { return };
        let signal = match signal {
            StopSignal::Terminate => libc::SIGTERM,
            StopSignal::Kill => libc::SIGKILL,
        };
        unsafe { libc::kill(-(pid as libc::pid_t), signal) };
    }
}

struct Server {
    config: LaunchConfiguration,
    state: RefCell<PreviewServerState>,
    process: RefCell<Option<Rc<dyn SpawnedServer>>>,
    logs: RefCell<Vec<String>>,
}

impl Server {
    fn new(config: LaunchConfiguration) -> Rc<Self> {
        let state = server_state(&config.name, PreviewServerStatus::Starting);
        Rc::new(Self { config, state: RefCell::new(state), process: RefCell::new(None), logs: RefCell::default() })
    }

    fn state(&self) -> PreviewServerState {
        self.state.borrow().clone()
    }

    fn status(&self) -> PreviewServerStatus {
        self.state.borrow().status
    }

    fn is_live(&self) -> bool {
        matches!(self.status(), PreviewServerStatus::Running | PreviewServerStatus::Starting)
    }

    fn fail(&self, port: Option<i64>, error: String) {
        let failed = server_state(&self.config.name, PreviewServerStatus::Failed);
        self.state.replace(PreviewServerState { port, error: Some(error), ..failed });
    }

    fn log(&self, text: &str) {
        let mut logs = self.logs.borrow_mut();
        logs.extend(text.split('\n').filter(|line| !line.is_empty()).map(str::to_owned));
        let extra = logs.len().saturating_sub(LOG_LINES);
        logs.drain(..extra);
    }

    fn last_lines(&self, count: usize, between: &str) -> String {
        let logs = self.logs.borrow();
        logs[logs.len().saturating_sub(count)..].join(between)
    }

    fn kill(&self) {
        let process = self.process.take();
        let name = self.state.borrow().name.clone();
        self.state.replace(server_state(&name, PreviewServerStatus::Stopped));
        if let Some(process) = process {
            process.kill(StopSignal::Terminate);
            rt::set_timeout(KILL_AFTER_MS, move || process.kill(StopSignal::Kill));
        }
    }
}

fn server_state(name: &str, status: PreviewServerStatus) -> PreviewServerState {
    PreviewServerState { name: name.to_owned(), status, url: None, port: None, error: None }
}

struct Place {
    root: String,
    servers: RefCell<IndexMap<String, Rc<Server>>>,
}

impl Place {
    fn servers(&self) -> Vec<Rc<Server>> {
        self.servers.borrow().values().cloned().collect()
    }

    fn server(&self, name: &str) -> Option<Rc<Server>> {
        self.servers.borrow().get(name).cloned()
    }
}

struct Loaded {
    file: LaunchFile,
    detected: bool,
}

pub type PreviewOpener = Rc<dyn Fn(&str, &str) -> bool>;

pub struct PreviewServiceInit {
    pub publish: Rc<dyn Fn(&str, PreviewState)>,
    pub environment: SessionEnvironment,
    pub seams: Option<Rc<dyn PreviewSeams>>,
    pub ready_timeout_ms: Option<i64>,
}

pub struct PreviewService {
    publish: Rc<dyn Fn(&str, PreviewState)>,
    environment: SessionEnvironment,
    seams: Rc<dyn PreviewSeams>,
    ready_timeout_ms: i64,
    places: RefCell<IndexMap<String, Rc<Place>>>,
    sessions: RefCell<IndexMap<String, String>>,
    opener: RefCell<Option<PreviewOpener>>,
}

impl PreviewService {
    pub fn new(init: PreviewServiceInit) -> Rc<Self> {
        Rc::new(Self {
            publish: init.publish,
            environment: init.environment,
            seams: init.seams.unwrap_or_else(|| Rc::new(SystemSeams)),
            ready_timeout_ms: init.ready_timeout_ms.unwrap_or(READY_TIMEOUT_MS),
            places: RefCell::default(),
            sessions: RefCell::default(),
            opener: RefCell::default(),
        })
    }

    pub fn track(&self, session_id: &str, cwd: &str) {
        if self.sessions.borrow().contains_key(session_id) {
            return;
        }
        let root = git_top_level(cwd).unwrap_or_else(|| cwd.to_owned());
        self.sessions.borrow_mut().insert(session_id.to_owned(), root.clone());
        self.places.borrow_mut().entry(root.clone()).or_insert_with(|| Rc::new(Place { root, servers: RefCell::default() }));
        self.publish(session_id);
    }

    pub fn retain(&self, session_ids: &IndexSet<String>) {
        self.sessions.borrow_mut().retain(|session_id, _| session_ids.contains(session_id));
        let used: IndexSet<String> = self.sessions.borrow().values().cloned().collect();
        let mut left = Vec::new();
        self.places.borrow_mut().retain(|root, place| {
            let keep = used.contains(root);
            if !keep {
                left.push(place.clone());
            }
            keep
        });
        left.iter().flat_map(|place| place.servers()).for_each(|server| server.kill());
    }

    pub fn shutdown(&self) {
        let places = self.places.take();
        places.values().flat_map(|place| place.servers()).for_each(|server| server.kill());
    }

    pub fn state(&self, session_id: &str) -> PreviewState {
        let Some(place) = self.place(session_id) else { return PreviewState::default() };
        let servers = place.servers().iter().map(|server| server.state()).collect();
        match configurations(&place.root) {
            Ok(loaded) => PreviewState {
                configurations: loaded.file.configurations.into_iter().map(|config| config.name).collect(),
                detected: loaded.detected,
                servers,
                problem: None,
            },
            Err(problem) => PreviewState { servers, problem: Some(problem), ..Default::default() },
        }
    }

    pub fn auto_verify(&self, session_id: &str) -> bool {
        self.place(session_id).is_none_or(|place| self.auto_verify_at(&place.root))
    }

    pub fn auto_verify_at(&self, cwd: &str) -> bool {
        let root = git_top_level(cwd).unwrap_or_else(|| cwd.to_owned());
        configurations(&root).map_or(true, |loaded| loaded.file.auto_verify != Some(false))
    }

    pub fn start(self: &Rc<Self>, session_id: &str, name: Option<&str>) -> LocalFuture<Result<PreviewServerState>> {
        let (place, server) = match self.prepare(session_id, name) {
            Ok(Prepared::Launch(place, server)) => (place, server),
            Ok(Prepared::Done(state)) => return rt::ready(Ok(state)),
            Err(error) => return rt::ready(Err(error)),
        };
        let own = self.clone();
        let launched = rt::start(async move {
            own.launch(&place, &server).await;
            server.state()
        });
        rt::boxed(async move { Ok(launched.wait().await) })
    }

    fn prepare(&self, session_id: &str, name: Option<&str>) -> Result<Prepared> {
        let place = self.need_place(session_id)?;
        let loaded = configurations(&place.root).map_err(|problem| err!("{problem}"))?;
        let configs = &loaded.file.configurations;
        let config = match name {
            None => {
                configs.first().ok_or_else(|| err!("{}", t!("No configuration to start. Add configurations to {LAUNCH_FILE}.", LAUNCH_FILE = LAUNCH_FILE)))?
            }
            Some(name) => configs.iter().find(|config| config.name == name).ok_or_else(|| {
                let names = configs.iter().map(|config| config.name.as_str()).collect::<Vec<_>>().join(", ");
                err!("{}", t!("No configuration named \"{name}\". Available: {names}", name = name, names = names))
            })?,
        };
        if let Some(existing) = place.server(&config.name).filter(|server| server.is_live()) {
            return Ok(Prepared::Done(existing.state()));
        }
        if place.servers().iter().filter(|server| server.is_live()).count() >= PREVIEW_SERVER_LIMIT {
            bail!("{}", t!("Up to {PREVIEW_SERVER_LIMIT} servers can run in one place. Stop one first.", PREVIEW_SERVER_LIMIT = PREVIEW_SERVER_LIMIT));
        }
        if loaded.detected {
            write_launch_file(&place.root, &loaded.file);
        }
        let server = Server::new(config.clone());
        place.servers.borrow_mut().insert(config.name.clone(), server.clone());
        self.publish_place(&place);
        if config.runtime_executable.is_none() && config.program.is_none() {
            let running = server_state(&config.name, PreviewServerStatus::Running);
            server.state.replace(PreviewServerState { url: config.url.clone(), ..running });
            self.publish_place(&place);
            return Ok(Prepared::Done(server.state()));
        }
        Ok(Prepared::Launch(place, server))
    }

    async fn launch(self: &Rc<Self>, place: &Rc<Place>, server: &Rc<Server>) {
        let config = &server.config;
        let Some(port) = self.pick_port(config).await else {
            server.fail(None, t!("Port {port} is already in use (autoPort: false).", port = config.port.unwrap_or(DEFAULT_PORT)));
            return self.publish_place(place);
        };
        let cwd = config.cwd.as_ref().map_or_else(|| place.root.clone(), |cwd| resolve(&[&place.root, &cwd.replace("${workspaceFolder}", &place.root)]));
        let mut env = (self.environment)().await;
        env.extend(config.env.clone().unwrap_or_default());
        env.insert("PORT".to_owned(), port.to_string());
        let (command, args) = match (&config.runtime_executable, &config.program) {
            (Some(executable), _) => (executable.as_str(), with_port(config.runtime_args.as_deref().unwrap_or_default(), port)),
            (None, program) => ("node", program.iter().chain(config.args.iter().flatten()).cloned().collect()),
        };
        let process = match self.seams.spawn(command, &args, SpawnOptions { cwd, env }) {
            Ok(process) => process,
            Err(error) => {
                server.fail(None, error_message(error));
                return self.publish_place(place);
            }
        };
        server.process.replace(Some(process.clone()));
        let logging = server.clone();
        process.on_output(Box::new(move |text| logging.log(text)));
        let (own, at, exited) = (Rc::downgrade(self), place.clone(), server.clone());
        process.on_exit(Box::new(move |code| {
            if exited.status() == PreviewServerStatus::Stopped {
                return;
            }
            let code = code.map_or_else(|| "?".to_owned(), |code| code.to_string());
            exited.fail(None, t!("The server exited (exit code {code}). {tail}", code = code, tail = exited.last_lines(FAILURE_LINES, " / ")));
            exited.process.take();
            if let Some(own) = own.upgrade() {
                own.publish_place(&at);
            }
        }));
        let ready = self.wait_for_port(port, server).await;
        if server.status() != PreviewServerStatus::Starting {
            return;
        }
        if ready {
            let url = config.url.clone().unwrap_or_else(|| format!("http://localhost:{port}"));
            let running = server_state(&config.name, PreviewServerStatus::Running);
            server.state.replace(PreviewServerState { url: Some(url), port: Some(port), ..running });
        } else {
            server.kill();
        }
        self.publish_place(place);
    }

    pub fn stop(&self, session_id: &str, name: Option<&str>) -> Result<Vec<PreviewServerState>> {
        let place = self.need_place(session_id)?;
        let targets = name.map_or_else(|| place.servers(), |name| place.server(name).into_iter().collect());
        targets.iter().for_each(|server| server.kill());
        self.publish_place(&place);
        Ok(targets.iter().map(|server| server.state()).collect())
    }

    pub fn logs(&self, session_id: &str, name: Option<&str>, lines: usize) -> Result<String> {
        let place = self.need_place(session_id)?;
        let server = name.map_or_else(|| place.servers().pop(), |name| place.server(name));
        let Some(server) = server else { return Ok("No server has been started here.".to_owned()) };
        let logs = server.last_lines(lines, "\n");
        Ok(if logs.is_empty() { "(no output yet)".to_owned() } else { logs })
    }

    pub fn url(&self, session_id: &str, name: Option<&str>) -> Option<String> {
        let servers = self.place(session_id)?.servers();
        let mut running = servers.iter().filter(|server| server.status() == PreviewServerStatus::Running);
        running.find(|server| name.is_none_or(|name| server.config.name == name))?.state().url
    }

    pub fn set_opener(&self, opener: Option<PreviewOpener>) {
        self.opener.replace(opener);
    }

    pub fn can_open(&self) -> bool {
        self.opener.borrow().is_some()
    }

    pub fn open(&self, session_id: &str, url: &str) -> bool {
        let opener = self.opener.borrow().clone();
        opener.is_some_and(|opener| opener(session_id, url))
    }

    fn place(&self, session_id: &str) -> Option<Rc<Place>> {
        let sessions = self.sessions.borrow();
        self.places.borrow().get(sessions.get(session_id)?).cloned()
    }

    fn need_place(&self, session_id: &str) -> Result<Rc<Place>> {
        self.place(session_id).ok_or_else(|| err!("{}", t!("Couldn't find the session.")))
    }

    fn publish(&self, session_id: &str) {
        (self.publish)(session_id, self.state(session_id));
    }

    fn publish_place(&self, place: &Place) {
        let at: Vec<String> = self.sessions.borrow().iter().filter(|(_, root)| **root == place.root).map(|(session_id, _)| session_id.clone()).collect();
        at.iter().for_each(|session_id| self.publish(session_id));
    }

    async fn pick_port(&self, config: &LaunchConfiguration) -> Option<i64> {
        let wanted = config.port.unwrap_or(DEFAULT_PORT);
        let tries = if config.auto_port == Some(false) { 1 } else { PORT_TRIES };
        for port in wanted..wanted + tries {
            if self.seams.free(port).await {
                return Some(port);
            }
        }
        None
    }

    async fn wait_for_port(&self, port: i64, server: &Server) -> bool {
        let deadline = now_ms() + self.ready_timeout_ms;
        while now_ms() < deadline {
            if server.status() != PreviewServerStatus::Starting {
                return false;
            }
            if self.seams.listening(port).await {
                return true;
            }
            rt::sleep(POLL_MS).await;
        }
        false
    }
}

enum Prepared {
    Done(PreviewServerState),
    Launch(Rc<Place>, Rc<Server>),
}

fn configurations(root: &str) -> Result<Loaded, String> {
    let path = join(&[root, LAUNCH_FILE]);
    if exists(&path) {
        let text = read_text(&path).map_err(|error| t!("Couldn't read {LAUNCH_FILE}: {error}", LAUNCH_FILE = LAUNCH_FILE, error = error_message(error)))?;
        return Ok(Loaded { file: parse_launch_file(&text)?, detected: false });
    }
    let configurations = Vec::from_iter(detect_configuration(root));
    let detected = !configurations.is_empty();
    Ok(Loaded { file: LaunchFile { version: Some("0.0.1".to_owned()), auto_verify: None, configurations }, detected })
}

fn git_top_level(cwd: &str) -> Option<String> {
    let mut current = resolve(&[cwd]);
    loop {
        if exists(&join(&[&current, ".git"])) {
            return Some(current);
        }
        let parent = dirname(&current);
        if parent == current {
            return None;
        }
        current = parent;
    }
}

pub fn with_port(args: &[String], port: i64) -> Vec<String> {
    let mut out = args.to_vec();
    for index in 0..out.len() {
        if matches!(out[index].as_str(), "--port" | "-p") && index + 1 < out.len() {
            out[index + 1] = port.to_string();
        } else if out[index].starts_with("--port=") {
            out[index] = format!("--port={port}");
        }
    }
    out
}

const FRAMEWORK_PORTS: &[(&str, i64)] = &[
    (r"\bvite\b|svelte-kit|@sveltejs\/kit", 5173),
    (r"\bastro\b", 4321),
    (r"\bng serve\b|@angular\/cli", 4200),
    (r"\bgatsby\b", 8000),
    (r"webpack-dev-server|webpack serve|\beleventy\b|@11ty", 8080),
    (r"\bnext\b|\bnuxt\b|react-scripts|\bremix\b", 3000),
];

pub fn detect_configuration(root: &str) -> Option<LaunchConfiguration> {
    let manifest = json::parse(&read_text(&join(&[root, "package.json"])).ok()?)?;
    let scripts = manifest.get("scripts")?;
    let (script, body) = ["dev", "start", "serve"].iter().find_map(|name| Some((*name, scripts.get(name)?.as_str()?)))?;
    let has = |file: &str| exists(&join(&[root, file]));
    let manager = if has("bun.lock") || has("bun.lockb") {
        "bun"
    } else if has("pnpm-lock.yaml") {
        "pnpm"
    } else if has("yarn.lock") {
        "yarn"
    } else {
        "npm"
    };
    let packages = ["dependencies", "devDependencies"].iter().filter_map(|key| manifest.get(key)?.as_object());
    let names: IndexSet<&str> = packages.flat_map(|packages| packages.keys().map(String::as_str)).collect();
    let haystack = std::iter::once(body).chain(names).collect::<Vec<_>>().join(" ");
    let port = FRAMEWORK_PORTS.iter().find(|(pattern, _)| js(pattern, "").test(&haystack)).map_or(DEFAULT_PORT, |(_, port)| *port);
    Some(LaunchConfiguration {
        name: script.to_owned(),
        runtime_executable: Some(manager.to_owned()),
        runtime_args: Some(vec!["run".to_owned(), script.to_owned()]),
        port: Some(port),
        auto_port: Some(true),
        ..Default::default()
    })
}

fn write_launch_file(root: &str, file: &LaunchFile) {
    let path = join(&[root, LAUNCH_FILE]);
    if exists(&path) {
        return;
    }
    let launch: Value = json!({ "version": file.version.as_deref().unwrap_or("0.0.1"), "configurations": file.configurations });
    let _ = mkdir_all(&dirname(&path)).and_then(|()| write_file(&path, format!("{}\n", json::pretty(&launch))));
}
