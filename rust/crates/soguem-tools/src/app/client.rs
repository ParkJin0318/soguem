use std::cell::{Cell, RefCell};
use std::fmt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;

use futures::StreamExt;
use httpkit::{FetchRequest, FetchResponse, fetch};
use indexmap::IndexMap;
use jskit::rt::{AbortController, AbortSignal, LocalFuture, Timer, boxed, set_timeout, sleep};
use jskit::{Error, LineBuffer, Result, Value, json, num, text, time};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};
use serde::Serialize;
use serde::de::DeserializeOwned;
use shared_base::error_message;
use shared_protocol::{CLI_CALL_HEADERS, CLI_PROTOCOL, CLI_PROTOCOL_HEADER, CLI_STREAM_TYPE, CliCall, CliFailure, cli_error, cli_failure, service_label};

use super::call_scope::call_scope;
use super::protocol::{APP_ENDPOINT_FILE, AppEndpoint};
use crate::core::errors::{NamedError, WtError, app_unavailable_error, is_app_unavailable, is_wt_error, wt_error};
use crate::core::paths::{current_dir, env_filled, home_dir, join_path};

const TIMEOUT_MS: u64 = 30_000;
const WAKE_TIMEOUT_MS: i64 = 20_000;

pub fn live_home() -> String {
    join_path(&[&home_dir(), "Library", "Application Support", "soguem"])
}

pub fn app_home() -> String {
    env_filled("SOGUEM_CLI_APP_HOME").unwrap_or_else(live_home)
}

const START_HINT: &str = "soguem 앱을 한 번 열거나 `soguem server start` 를 실행하세요. 앱이 없는 맥은 soguem 레포의 scripts/install-server.sh 로 서버를 설치합니다. 개발 실행에 붙으려면 SOGUEM_CLI_APP_HOME 을 그 데이터 폴더로 주세요.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerAgent {
    pub label: String,
    pub plist: String,
    pub domain: String,
}

pub fn server_agent(home: &str) -> ServerAgent {
    let label = service_label(home, &live_home());
    let uid = unsafe { libc::getuid() };
    ServerAgent { plist: join_path(&[&home_dir(), "Library", "LaunchAgents", &format!("{label}.plist")]), domain: format!("gui/{uid}/{label}"), label }
}

fn launchctl(args: &[&str]) -> bool {
    Command::new("/bin/launchctl").args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}

pub async fn wake_server(home: &str) -> bool {
    let agent = server_agent(home);
    if !Path::new(&agent.plist).exists() {
        return false;
    }
    if !agent_loaded(&agent.domain) {
        let target = agent.domain.rsplit_once('/').map_or(agent.domain.as_str(), |(target, _)| target);
        launchctl(&["bootstrap", target, &agent.plist]);
    }
    launchctl(&["kickstart", &agent.domain]);
    let deadline = time::now_ms() + WAKE_TIMEOUT_MS;
    while time::now_ms() < deadline {
        if read_endpoint(home).is_ok() {
            return true;
        }
        sleep(200).await;
    }
    false
}

pub fn relaunch_server(home: &str) -> bool {
    let agent = server_agent(home);
    Path::new(&agent.plist).exists() && launchctl(&["kickstart", "-k", &agent.domain])
}

fn agent_loaded(domain: &str) -> bool {
    launchctl(&["print", domain])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServerAgentState {
    pub installed: bool,
    pub loaded: bool,
}

pub fn server_agent_state(home: &str) -> ServerAgentState {
    let agent = server_agent(home);
    ServerAgentState { installed: Path::new(&agent.plist).exists(), loaded: agent_loaded(&agent.domain) }
}

fn alive(pid: i64) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    let sent = unsafe { libc::kill(pid, 0) };
    sent == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

pub fn read_endpoint(home: &str) -> Result<AppEndpoint> {
    let absent = || app_unavailable_error(&format!("soguem 서버가 떠 있지 않습니다 ({home})"), Some(START_HINT));
    let bytes = std::fs::read(join_path(&[home, APP_ENDPOINT_FILE])).map_err(|_| absent())?;
    let endpoint =
        json::parse(&String::from_utf8_lossy(&bytes)).ok_or_else(|| app_unavailable_error("soguem 앱의 접속 정보를 읽을 수 없습니다", Some(START_HINT)))?;
    let number = |key: &str| endpoint.get(key).and_then(Value::as_f64).map(|value| value as i64);
    let token = endpoint.get("token").and_then(Value::as_str);
    let (Some(port), Some(token), Some(pid)) = (number("port"), token, number("pid")) else {
        return Err(app_unavailable_error("soguem 앱의 접속 정보가 깨졌습니다", Some(START_HINT)));
    };
    if !alive(pid) {
        return Err(absent());
    }
    Ok(AppEndpoint { port, token: token.to_owned(), pid })
}

const PROXY_FIXED_ENV: &str = "SOGUEM_CLI_PROXY_FIXED";
const LOOPBACK: &str = "127.0.0.1";

pub fn relaunch_without_loopback_proxy(env: &IndexMap<String, String>, argv: &[String]) -> Option<i32> {
    let proxied = ["HTTP_PROXY", "http_proxy"].iter().any(|name| env.get(*name).is_some_and(|value| !value.is_empty()));
    if !proxied || env.get(PROXY_FIXED_ENV).is_some_and(|value| value == "1") {
        return None;
    }
    let current = env.get("NO_PROXY").or_else(|| env.get("no_proxy")).map(String::as_str).unwrap_or_default();
    if current.split(',').any(|entry| text::trim(entry) == LOOPBACK) {
        return None;
    }
    let no_proxy = if current.is_empty() { LOOPBACK.to_owned() } else { format!("{current},{LOOPBACK}") };
    let status = std::env::current_exe().and_then(|program| {
        Command::new(program)
            .args(argv.iter().skip(1))
            .env_clear()
            .envs(env)
            .env("NO_PROXY", &no_proxy)
            .env("no_proxy", &no_proxy)
            .env(PROXY_FIXED_ENV, "1")
            .status()
    });
    Some(status.ok().and_then(|status| status.code()).unwrap_or(1))
}

async fn live_endpoint() -> Result<AppEndpoint> {
    let home = app_home();
    match read_endpoint(&home) {
        Err(error) if is_app_unavailable(&error) && wake_server(&home).await => read_endpoint(&home),
        found => found,
    }
}

thread_local! {
    static ANNOUNCED: Cell<Option<Option<i64>>> = const { Cell::new(None) };
    static TRANSPORT: RefCell<Option<AppTransport>> = const { RefCell::new(None) };
}

pub fn server_protocol() -> Option<Option<i64>> {
    ANNOUNCED.get()
}

pub fn protocol_mismatch(server: Option<i64>) -> Option<String> {
    if server == Some(CLI_PROTOCOL) {
        return None;
    }
    let shown = server.map_or_else(|| "표시 없음".to_owned(), |server| server.to_string());
    let versions = format!("계약 판 서버 {shown} · CLI {CLI_PROTOCOL}");
    Some(if server.is_some_and(|server| server > CLI_PROTOCOL) {
        format!(
            "이 CLI 가 soguem 서버보다 옛것입니다({versions}). 오래 떠 있던 프로세스(터미널 MCP 등)면 다시 띄우고, 아니면 `ls -l ~/.local/bin/soguem` 가 서버가 깐 CLI(<데이터 폴더>/server/bin/soguem)를 가리키는지 보세요."
        )
    } else {
        format!(
            "soguem 서버가 이 CLI 보다 옛것입니다({versions}). 서버가 새 실행본으로 갈아타기 전이면 `soguem server restart --confirm` 으로 지금 갈아탑니다. 그래도 같으면 앱을 다시 설치하세요."
        )
    })
}

fn read_protocol(response: &FetchResponse) -> Option<i64> {
    let value = num::parse(response.header(CLI_PROTOCOL_HEADER)?);
    (value.is_finite() && value.fract() == 0.0).then_some(value as i64)
}

fn note_protocol(server: Option<i64>) {
    let Some(mismatch) = server.and_then(|server| protocol_mismatch(Some(server))) else { return };
    let Some(scope) = call_scope() else { return };
    if scope.quiet || scope.noted.replace(true) {
        return;
    }
    scope.io.stderr(&format!("참고: {mismatch}\n"));
}

#[derive(Clone, Debug)]
pub struct UnknownOperationError {
    pub operation: String,
    base: WtError,
}

impl UnknownOperationError {
    pub fn new(operation: &str, server: Option<i64>) -> Self {
        const MODULE_HINT: &str = "앱 설정에서 그 모듈을 켰는지 보세요.";
        let hint = protocol_mismatch(server).map_or_else(|| MODULE_HINT.to_owned(), |mismatch| format!("{MODULE_HINT} 켰다면 {mismatch}"));
        UnknownOperationError {
            operation: operation.to_owned(), base: WtError::new(format!("이 서버에서 쓸 수 없는 명령입니다 ({operation})"), Some(&hint))
        }
    }

    pub fn base(&self) -> &WtError {
        &self.base
    }
}

impl fmt::Display for UnknownOperationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.base.fmt(f)
    }
}

impl std::error::Error for UnknownOperationError {}

pub fn is_unknown_operation(error: &Error) -> bool {
    error.is::<UnknownOperationError>()
}

fn failure_of(error: &Error) -> CliFailure {
    match error.downcast_ref::<UnknownOperationError>() {
        Some(unknown) => cli_failure(&unknown.base.clone().into()),
        None => cli_failure(error),
    }
}

pub type AppTransport = Rc<dyn Fn(&str, Value, CliCall) -> LocalFuture<Result<Value>>>;

pub fn set_app_transport(next: Option<AppTransport>) {
    TRANSPORT.set(next);
}

pub fn in_process_transport<F: Future<Output = Result<Value>> + 'static>(invoke: impl Fn(String, Value, CliCall) -> F + 'static) -> AppTransport {
    Rc::new(move |operation, args, call| {
        let work = invoke(operation.to_owned(), args, call);
        boxed(async move { work.await.map_err(|error| cli_error(&failure_of(&error))) })
    })
}

fn call_of(signal: AbortSignal) -> Result<CliCall> {
    let scope = call_scope();
    let cwd = match &scope {
        Some(scope) => scope.cwd.clone(),
        None => current_dir()?,
    };
    Ok(CliCall {
        log: Rc::new(move |text: &str| {
            if let Some(scope) = scope.as_ref().filter(|scope| !scope.quiet) {
                scope.io.stderr(&format!("{text}\n"));
            }
        }),
        signal,
        cwd: Some(cwd),
    })
}

const COMPONENT: &AsciiSet =
    &NON_ALPHANUMERIC.remove(b'-').remove(b'_').remove(b'.').remove(b'!').remove(b'~').remove(b'*').remove(b'\'').remove(b'(').remove(b')');

pub fn encode_uri_component(text: &str) -> String {
    utf8_percent_encode(text, COMPONENT).to_string()
}

struct IdleTimer {
    idle: AbortController,
    timeout_ms: u64,
    timer: RefCell<Timer>,
}

impl IdleTimer {
    fn new(timeout_ms: u64) -> Self {
        let idle = AbortController::new();
        let timer = RefCell::new(Self::arm(&idle, timeout_ms));
        IdleTimer { idle, timeout_ms, timer }
    }

    fn arm(idle: &AbortController, timeout_ms: u64) -> Timer {
        let idle = idle.clone();
        set_timeout(timeout_ms, move || idle.abort_with(NamedError::new("TimeoutError", "timeout").into()))
    }

    fn rearm(&self) {
        let next = Self::arm(&self.idle, self.timeout_ms);
        self.timer.replace(next).clear();
    }
}

impl Drop for IdleTimer {
    fn drop(&mut self) {
        self.timer.borrow().clear();
    }
}

pub fn reply_of<T: DeserializeOwned>(value: &Value) -> Result<T> {
    Ok(T::deserialize(value)?)
}

pub async fn call_app(operation: &str, args: &(impl Serialize + ?Sized)) -> Result<Value> {
    call_app_with(operation, args, None, None).await
}

pub async fn call_app_with(operation: &str, args: &(impl Serialize + ?Sized), given: Option<AppEndpoint>, timeout_ms: Option<u64>) -> Result<Value> {
    let args = json::to_value(args);
    let chosen = call_scope().and_then(|scope| scope.transport.clone()).or_else(|| TRANSPORT.with_borrow(Clone::clone));
    if let (Some(chosen), None) = (&chosen, &given) {
        ANNOUNCED.set(Some(Some(CLI_PROTOCOL)));
        return chosen(operation, args, call_of(AbortSignal::never())?).await;
    }
    let endpoint = match given {
        Some(endpoint) => endpoint,
        None => live_endpoint().await?,
    };
    let timer = IdleTimer::new(timeout_ms.unwrap_or(TIMEOUT_MS));
    let call = call_of(timer.idle.signal.clone())?;
    let mut request = FetchRequest::post(format!("http://{LOOPBACK}:{}/cli/{}", endpoint.port, encode_uri_component(operation)))
        .header("authorization", &format!("Bearer {}", endpoint.token))
        .header("content-type", "application/json")
        .header("accept", &format!("{CLI_STREAM_TYPE}, application/json"));
    if let Some(cwd) = &call.cwd {
        request = request.header(CLI_CALL_HEADERS.cwd, &encode_uri_component(cwd));
    }
    let request = request.body(json::stringify(&args)).signal(timer.idle.signal.clone());
    let response =
        fetch(request).await.map_err(|error| app_unavailable_error(&format!("soguem 서버에 닿지 않습니다: {}", error_message(&error)), Some(START_HINT)))?;
    if response.status == 401 {
        return Err(app_unavailable_error("soguem 서버가 이 접속 정보를 받지 않습니다", Some("서버가 다시 뜨는 중일 수 있습니다. 잠시 뒤 다시 실행하세요.")));
    }
    let announced = read_protocol(&response);
    ANNOUNCED.set(Some(announced));
    if response.status == 404 {
        return Err(UnknownOperationError::new(operation, announced).into());
    }
    note_protocol(announced);
    let streamed = response.header("content-type").is_some_and(|kind| kind.contains(CLI_STREAM_TYPE));
    let reply = if streamed { read_stream(&response, &call, &timer, operation).await? } else { read_whole(&response).await? };
    if reply.get("ok").and_then(Value::as_bool) != Some(true) {
        let failure: CliFailure = serde_json::from_value(reply).map_err(|_| unreadable_reply(&response))?;
        return Err(cli_error(&failure));
    }
    Ok(reply.get("value").cloned().unwrap_or(Value::Null))
}

fn unreadable_reply(response: &FetchResponse) -> Error {
    wt_error(&format!("soguem 서버의 답을 읽을 수 없습니다 (HTTP {})", response.status), None)
}

async fn read_whole(response: &FetchResponse) -> Result<Value> {
    response.json().await.map_err(|_| unreadable_reply(response))
}

async fn read_stream(response: &FetchResponse, call: &CliCall, timer: &IdleTimer, operation: &str) -> Result<Value> {
    let cut = |error: Error| {
        if is_wt_error(&error) {
            return error;
        }
        app_unavailable_error(&format!("soguem 서버의 답이 끊겼습니다 ({operation}): {}", error_message(&error)), Some(START_HINT))
    };
    let mut body = response.stream()?;
    let mut lines = LineBuffer::new();
    while let Some(chunk) = timer.idle.signal.race(body.next()).await.map_err(cut)? {
        let chunk = chunk.map_err(cut)?;
        timer.rearm();
        for line in lines.push(&chunk) {
            if let Some(last) = take_line(&line, call).map_err(cut)? {
                return Ok(last);
            }
        }
    }
    match take_line(&lines.rest(), call)? {
        Some(last) => Ok(last),
        None => Err(app_unavailable_error(&format!("soguem 서버가 답을 마치지 않고 끊었습니다 ({operation})"), Some(START_HINT))),
    }
}

fn take_line(raw: &str, call: &CliCall) -> Result<Option<Value>> {
    if text::trim(raw).is_empty() {
        return Ok(None);
    }
    let line = json::parse(raw).ok_or_else(|| wt_error(&format!("soguem 서버의 답을 읽을 수 없습니다: {}", text::slice(raw, 0, 200)), None))?;
    if !line.is_object() && !line.is_array() {
        return Err(NamedError::new("TypeError", &format!("{} is not an Object. (evaluating '\"log\" in line')", json::display(&line))).into());
    }
    if let Some(log) = line.get("log") {
        (call.log)(&json::display(log));
        return Ok(None);
    }
    Ok(line.get("ok").is_some().then_some(line))
}
