use std::cell::{Cell, RefCell};
use std::process::Stdio;
use std::rc::Rc;
use std::sync::LazyLock;

use futures::future::{Either, select};
use jskit::lines::Utf8Stream;
use jskit::rt::{self, AbortSignal, LocalFuture};
use jskit::{Error, Result, err, re, text};
use shared_protocol::WtError;
use soguem_tools::core::errors::wt_error;
use soguem_tools::core::paths::cache_dir;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};

use crate::file_hash::sha256_hex;
use crate::integrations::core::call::progress;
use crate::integrations::core::doctor::which;
use crate::integrations::core::lane::Lane;
use crate::native_helper::native_helper_path;
use crate::paths::meeting_support_directory;
use crate::process_runner::{terminate, user_tool_path};
use crate::sys::{self, env, join, system_error};
use crate::transcription::{transcription_models, transcription_setup_script};

jskit::string_enum! {
    pub enum PythonTool {
        DocExtract = "doc_extract",
        MlxVlmServer = "mlx_vlm_server",
        Transcribe = "transcribe",
        IngestHelper = "ingest_helper",
    }
}

macro_rules! resource {
    ($name:literal) => {
        include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/resources/wiki/", $name))
    };
}

const SCRIPTS: [(PythonTool, &str, &str); 4] = [
    (PythonTool::DocExtract, resource!("doc_extract.py"), resource!("doc_extract.py.lock")),
    (PythonTool::MlxVlmServer, resource!("mlx_vlm_server.py"), resource!("mlx_vlm_server.py.lock")),
    (PythonTool::Transcribe, resource!("transcribe.py"), resource!("transcribe.py.lock")),
    (PythonTool::IngestHelper, resource!("ingest_helper.py"), resource!("ingest_helper.py.lock")),
];

static SCRIPTS_DIGEST: LazyLock<String> = LazyLock::new(|| {
    let all: String = SCRIPTS.iter().flat_map(|(_, text, lock)| [text, "\0", lock, "\0"]).collect();
    sha256_hex(all)[..12].to_owned()
});

pub fn tools_folder_path() -> Result<String> {
    Ok(join(&[&cache_dir()?, "wiki-tools", &SCRIPTS_DIGEST]))
}

pub fn tools_folder() -> Result<String> {
    let folder = tools_folder_path()?;
    let ready = join(&[&folder, ".ready"]);
    if !sys::exists(&ready) {
        sys::mkdir_all(&folder)?;
        for (tool, text, lock) in SCRIPTS {
            sys::write_file_with_mode(&join(&[&folder, &format!("{tool}.py")]), text, 0o755)?;
            sys::write_file(&join(&[&folder, &format!("{tool}.py.lock")]), lock)?;
        }
        sys::write_file(&ready, "")?;
    }
    Ok(folder)
}

pub fn logs_folder() -> Result<String> {
    let folder = join(&[&cache_dir()?, "wiki-tools", "logs"]);
    sys::mkdir_all(&folder)?;
    Ok(folder)
}

pub fn uv_path() -> Result<String> {
    if let Some(given) = env("UV").filter(|given| !given.is_empty()) {
        return Ok(given);
    }
    which("uv", &user_tool_path(None)).ok_or_else(|| wt_error("uv 가 없습니다 — 파이썬 도구의 환경을 만들 수 없습니다.", Some("brew install uv")))
}

pub fn tool_command(tool: PythonTool, args: &[String]) -> Result<Vec<String>> {
    let mut command = vec![uv_path()?];
    command.extend(["run", "--quiet", "--system-certs", "--script", "--locked"].map(str::to_owned));
    command.push(join(&[&tools_folder()?, &format!("{tool}.py")]));
    command.extend_from_slice(args);
    Ok(command)
}

pub(crate) fn thrown_text(error: &Error) -> String {
    let name = if error.is::<WtError>() { "WtError" } else { "Error" };
    format!("{name}: {}", error.message())
}

pub(crate) struct Running(Cell<Option<u32>>);

impl Running {
    pub(crate) fn stop(&self) {
        terminate(&self.0);
    }
}

impl Drop for ToolChild {
    fn drop(&mut self) {
        self.running.stop();
        self.running.0.set(None);
    }
}

pub(crate) struct ToolChild {
    child: Child,
    pub(crate) running: Rc<Running>,
}

impl ToolChild {
    pub(crate) fn launch(command: &[String], environment: &[(&str, String)], cwd: Option<&str>) -> Result<Self> {
        let mut launched = Command::new(&command[0]);
        launched.args(&command[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        launched.envs(environment.iter().map(|(name, value)| (name, value)));
        if let Some(cwd) = cwd {
            launched.current_dir(cwd);
        }
        let child = launched.spawn().map_err(|error| {
            let path = environment.iter().find(|(name, _)| *name == "PATH").map(|(_, path)| path.clone()).or_else(|| env("PATH"));
            launch_error(&error, &command[0], &path.unwrap_or_default())
        })?;
        let running = Rc::new(Running(Cell::new(child.id())));
        Ok(ToolChild { child, running })
    }

    pub(crate) async fn finish(mut self, stdout: Rc<dyn Fn(&str)>, stderr: Rc<dyn Fn(&str)>) -> Option<i64> {
        let (out, err) = (self.child.stdout.take(), self.child.stderr.take());
        let exited = async {
            let status = self.child.wait().await;
            self.running.0.set(None);
            status.ok().and_then(|status| status.code()).map(i64::from)
        };
        let ((), (), code) = futures::join!(pump(out, stdout), pump(err, stderr), exited);
        code
    }
}

fn launch_error(error: &std::io::Error, name: &str, path: &str) -> Error {
    if error.kind() == std::io::ErrorKind::NotFound && !name.contains('/') && which(name, path).is_none() {
        return err!("Executable not found in $PATH: \"{name}\"");
    }
    system_error(error, "posix_spawn", &format!("'{name}'")).into()
}

async fn pump(stream: Option<impl AsyncRead + Unpin>, write: Rc<dyn Fn(&str)>) {
    let Some(mut stream) = stream else { return };
    let mut decoder = Utf8Stream::default();
    let mut chunk = vec![0; 64 * 1024];
    while let Ok(read @ 1..) = stream.read(&mut chunk).await {
        let text = decoder.push(&chunk[..read]);
        if !text.is_empty() {
            write(&text);
        }
    }
    let rest = decoder.finish();
    if !rest.is_empty() {
        write(&rest);
    }
}

pub(crate) fn tool_path() -> String {
    user_tool_path(env("PATH").as_deref())
}

pub(crate) fn last_lines(stderr: &str, stdout: &str, failure: &str) -> String {
    let told = [stderr, stdout, failure].into_iter().find(|text| !text.is_empty()).unwrap_or_default();
    let lines: Vec<&str> = text::trim(told).split('\n').collect();
    lines[lines.len().saturating_sub(5)..].join("\n  ")
}

pub(crate) fn exit_text(code: Option<i64>) -> String {
    code.map_or_else(|| "?".to_owned(), |code| code.to_string())
}

#[derive(Clone, Default)]
pub struct ToolRunOptions {
    pub cwd: Option<String>,
    pub signal: Option<AbortSignal>,
}

#[derive(Clone)]
pub struct ToolWrite {
    pub stdout: Rc<dyn Fn(&str)>,
    pub stderr: Rc<dyn Fn(&str)>,
}

pub(crate) fn collector() -> (Rc<RefCell<String>>, Rc<dyn Fn(&str)>) {
    let all = Rc::new(RefCell::new(String::new()));
    let target = all.clone();
    (all, Rc::new(move |text| target.borrow_mut().push_str(text)))
}

pub fn run_tool(tool: PythonTool, args: &[String], options: ToolRunOptions) -> LocalFuture<Result<String>> {
    let (stdout, write_out) = collector();
    let (stderr, write_err) = collector();
    let lines = Rc::new(line_splitter(Rc::new(progress)));
    let told = lines.clone();
    let write = ToolWrite {
        stdout: write_out,
        stderr: Rc::new(move |text| {
            write_err(text);
            told.write(text);
        }),
    };
    let running = stream_tool(tool, args, write, options);
    rt::boxed(async move {
        let (code, failure) = match running.await {
            Ok(code) => (Some(code), String::new()),
            Err(error) => (None, thrown_text(&error)),
        };
        lines.flush();
        if code != Some(0) {
            let tail = last_lines(&stderr.borrow(), &stdout.borrow(), &failure);
            return Err(wt_error(&format!("{tool} 실패 (exit {}):\n  {tail}", exit_text(code)), None));
        }
        Ok(stdout.take())
    })
}

thread_local! {
    static MODEL_LANE: Lane = Lane::new("추출·전사(모델을 띄우는 도구)", None);
}

pub fn stream_tool(tool: PythonTool, args: &[String], write: ToolWrite, options: ToolRunOptions) -> LocalFuture<Result<i64>> {
    if matches!(tool, PythonTool::DocExtract | PythonTool::Transcribe) {
        let args = args.to_vec();
        let signal = options.signal.clone();
        return MODEL_LANE.with(|lane| lane.run(move || spawn_tool(tool, &args, write, options), signal));
    }
    spawn_tool(tool, args, write, options)
}

fn spawn_tool(tool: PythonTool, args: &[String], write: ToolWrite, options: ToolRunOptions) -> LocalFuture<Result<i64>> {
    let launched = (|| {
        let command = tool_command(tool, args)?;
        if options.signal.as_ref().is_some_and(AbortSignal::aborted) {
            return Err(wt_error(&format!("{tool} 를 띄우기 전에 끊겼습니다."), None));
        }
        let support = meeting_support_directory();
        let environment = [
            ("PATH", tool_path()),
            ("SOGUEM_WIKI_LOGS", logs_folder()?),
            ("SOGUEM_TRANSCRIBER", native_helper_path().unwrap_or_default()),
            ("SOGUEM_TRANSCRIPTION_SETUP", transcription_setup_script()?),
            ("SOGUEM_TRANSCRIPTION_MODELS", transcription_models(&support)),
            ("SOGUEM_TRANSCRIPTION_SUPPORT", support),
        ];
        ToolChild::launch(&command, &environment, options.cwd.as_deref())
    })();
    let child = match launched {
        Ok(child) => child,
        Err(error) => return rt::ready(Err(error)),
    };
    let running = child.running.clone();
    let quit = options.signal.map(|signal| signal.on_abort(move || running.stop()));
    rt::boxed(async move {
        let code = child.finish(write.stdout, write.stderr).await;
        if let Some(quit) = quit {
            quit();
        }
        Ok(code.unwrap_or(1))
    })
}

pub(crate) async fn until_aborted<T>(work: impl Future<Output = T>, signal: Option<&AbortSignal>) -> Option<T> {
    let Some(signal) = signal else { return Some(work.await) };
    let (work, aborted) = (std::pin::pin!(work), std::pin::pin!(signal.cancelled()));
    match select(work, aborted).await {
        Either::Left((done, _)) => Some(done),
        Either::Right(_) => None,
    }
}

pub struct LineSplitter {
    emit: Rc<dyn Fn(&str)>,
    pending: RefCell<String>,
}

pub fn line_splitter(emit: Rc<dyn Fn(&str)>) -> LineSplitter {
    LineSplitter { emit, pending: RefCell::default() }
}

impl LineSplitter {
    pub fn write(&self, text: &str) {
        let mut whole = self.pending.take();
        whole.push_str(text);
        let mut at = 0;
        let mut parts = Vec::new();
        for end in re!(r"\r\n|\r|\n").find_iter(&whole).map_while(|found| found.ok()) {
            parts.push(&whole[at..end.start()]);
            at = end.end();
        }
        *self.pending.borrow_mut() = whole[at..].to_owned();
        for part in parts {
            if !text::trim(part).is_empty() {
                (self.emit)(part);
            }
        }
    }

    pub fn flush(&self) {
        let rest = self.pending.take();
        if !text::trim(&rest).is_empty() {
            (self.emit)(&rest);
        }
    }
}
