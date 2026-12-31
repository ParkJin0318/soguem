use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::AsFd;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::process::ExitStatusExt;
use std::process::Stdio;
use std::rc::Rc;
use std::time::Duration;

use futures::StreamExt;
use futures::stream::LocalBoxStream;
use httpkit::Bytes;
use indexmap::IndexMap;
use jskit::child::heed_signals;
use jskit::rt::{self, Deferred, LocalFuture, Unsubscribe};
use jskit::{LineBuffer, Result, bail, text};
use server_data::sys;
use server_engine::which_executable;
use shared_protocol::devices::screen::{ScreenInput, ScreenNotice};
use shared_protocol::protocol::devices::{DeviceButton, DevicePlatform, DeviceView};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

const TOOL_IMAGE_EDGE: i64 = 1568;
const READ_SIZE: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Size {
    pub width: f64,
    pub height: f64,
}

pub trait ScreenSink {
    fn frame(&self, bytes: Bytes, droppable: bool);
    fn notice(&self, notice: ScreenNotice);
    fn end(&self, error: Option<&str>);
}

pub trait ScreenStream {
    fn close(&self);
    fn keyframe(&self) {}
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolScreenshot {
    pub png: Vec<u8>,
    pub width: i64,
    pub height: i64,
}

pub trait DeviceBackend {
    fn platform(&self) -> DevicePlatform;
    fn scheme(&self) -> &str;
    fn unavailable(self: Rc<Self>) -> LocalFuture<Result<Option<String>>>;
    fn environment(&self) -> IndexMap<String, String> {
        IndexMap::new()
    }
    fn list(self: Rc<Self>) -> LocalFuture<Result<Vec<DeviceView>>>;
    fn watch(self: Rc<Self>, _changed: Rc<dyn Fn()>) -> Option<Unsubscribe> {
        None
    }
    fn boot(self: Rc<Self>, id: &str) -> LocalFuture<Result<()>>;
    fn shutdown(self: Rc<Self>, id: &str) -> LocalFuture<Result<()>>;
    fn buttons(&self) -> Vec<DeviceButton>;
    fn screen(self: Rc<Self>, id: &str, size: Size, sink: Rc<dyn ScreenSink>) -> LocalFuture<Result<Rc<dyn ScreenStream>>>;
    fn input(self: Rc<Self>, id: &str, input: ScreenInput) -> LocalFuture<Result<()>>;

    fn screenshot(self: Rc<Self>, id: &str) -> LocalFuture<Result<ToolScreenshot>>;
    fn tap(self: Rc<Self>, id: &str, x: f64, y: f64) -> LocalFuture<Result<()>>;
    fn swipe(self: Rc<Self>, id: &str, from: Point, to: Point, duration_ms: f64) -> LocalFuture<Result<()>>;
    fn type_text(self: Rc<Self>, id: &str, text: &str) -> LocalFuture<Result<()>>;
    fn press(self: Rc<Self>, id: &str, button: DeviceButton) -> LocalFuture<Result<()>>;
    fn inspect(self: Rc<Self>, id: &str) -> LocalFuture<Result<String>>;
    fn open_url(self: Rc<Self>, id: &str, url: &str) -> LocalFuture<Result<()>>;
    fn launch(self: Rc<Self>, id: &str, app: &str) -> LocalFuture<Result<()>>;

    fn capture(self: Rc<Self>, id: &str) -> LocalFuture<Result<Vec<u8>>>;
    fn record(self: Rc<Self>, id: &str) -> LocalFuture<Result<Rc<dyn DeviceRecording>>>;

    fn close(&self);
}

pub trait DeviceRecording {
    fn stop(self: Rc<Self>, output: &str) -> LocalFuture<Result<RecordingResult>>;
    fn ended(&self) -> Deferred<String>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordingResult {
    pub files: Vec<String>,
    pub note: Option<String>,
}

pub fn move_file(from: &str, to: &str) -> Result<()> {
    if sys::rename(from, to).is_ok() {
        return Ok(());
    }
    sys::copy_file(from, to)?;
    sys::remove_file(from)
}

pub fn part_path(output: &str, index: usize) -> String {
    if index == 1 {
        return output.to_owned();
    }
    match output.rfind('.') {
        None => format!("{output}-{index}"),
        Some(dot) => format!("{}-{index}{}", &output[..dot], &output[dot..]),
    }
}

pub fn tool_divisor(width: f64, height: f64, edge: Option<i64>) -> f64 {
    (width.max(height) / edge.unwrap_or(TOOL_IMAGE_EDGE) as f64).ceil().max(1.0)
}

pub type ByteStream = LocalBoxStream<'static, Bytes>;

pub trait SpawnedHelper {
    fn stdout(&self) -> ByteStream;
    fn stderr(&self) -> ByteStream;
    fn write(&self, text: &str);
    fn kill(&self, signal: Option<&str>);
    fn exited(&self) -> Deferred<i64>;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SpawnOptions {
    pub detached: Option<bool>,
    pub env: Option<IndexMap<String, String>>,
}

pub type SpawnHelper = Rc<dyn Fn(&[String], SpawnOptions) -> Result<Rc<dyn SpawnedHelper>>>;

struct ChildHelper {
    pid: i32,
    stdout: RefCell<Option<ByteStream>>,
    stderr: RefCell<Option<ByteStream>>,
    stdin: mpsc::UnboundedSender<Vec<u8>>,
    gone: Deferred<()>,
    exited: Deferred<i64>,
}

impl SpawnedHelper for ChildHelper {
    fn stdout(&self) -> ByteStream {
        self.stdout.take().expect("stdout is read once")
    }

    fn stderr(&self) -> ByteStream {
        self.stderr.take().expect("stderr is read once")
    }

    fn write(&self, text: &str) {
        let _ = self.stdin.send(text.as_bytes().to_vec());
    }

    fn kill(&self, signal: Option<&str>) {
        if self.gone.settled() {
            return;
        }
        let number = match signal {
            Some("SIGINT") => libc::SIGINT,
            Some("SIGKILL") => libc::SIGKILL,
            _ => libc::SIGTERM,
        };
        unsafe { libc::kill(self.pid, number) };
    }

    fn exited(&self) -> Deferred<i64> {
        self.exited.clone()
    }
}

fn pump(mut from: impl AsyncRead + AsFd + Unpin + 'static, gone: Deferred<()>) -> (ByteStream, Deferred<()>) {
    let (sender, receiver) = mpsc::unbounded_channel();
    let emptied = Deferred::new();
    let told = emptied.clone();
    rt::spawn(async move {
        let mut buffer = vec![0; READ_SIZE];
        loop {
            let read = tokio::select! {
                biased;
                () = gone.wait(), if !told.settled() => {
                    if let Ok(size @ 1..) = read_at_once(&from, &mut buffer) {
                        let _ = sender.send(Bytes::copy_from_slice(&buffer[..size]));
                    }
                    told.resolve(());
                    continue;
                }
                read = from.read(&mut buffer) => read,
            };
            let Ok(size @ 1..) = read else {
                break;
            };
            let _ = sender.send(Bytes::copy_from_slice(&buffer[..size]));
        }
        told.resolve(());
    });
    let chunks = futures::stream::unfold(receiver, |mut receiver| async move { receiver.recv().await.map(|chunk| (chunk, receiver)) });
    (chunks.boxed_local(), emptied)
}

fn read_at_once(from: &impl AsFd, buffer: &mut [u8]) -> io::Result<usize> {
    File::from(from.as_fd().try_clone_to_owned()?).read(buffer)
}

fn resolve_executable(name: &str, env: Option<&IndexMap<String, String>>) -> Result<String> {
    if name.contains('/') {
        return Ok(name.to_owned());
    }
    let path = env.and_then(|env| env.get("PATH").cloned()).or_else(|| sys::env("PATH")).unwrap_or_default();
    match which_executable(name, &path) {
        Some(file) => Ok(file),
        None => bail!("Executable not found in $PATH: \"{name}\""),
    }
}

pub fn spawn_helper() -> SpawnHelper {
    Rc::new(|command, options| {
        let executable = resolve_executable(&command[0], options.env.as_ref())?;
        let mut process = tokio::process::Command::new(&executable);
        process.arg0(&command[0]).args(&command[1..]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
        if let Some(env) = &options.env {
            process.env_clear().envs(env);
        }
        heed_signals(&mut process);
        let mut child = process.spawn().map_err(|error| sys::system_error(&error, "posix_spawn", &format!("'{executable}'")))?;
        let (Some(pid), Some(mut stdin), Some(stdout), Some(stderr)) = (child.id(), child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
            bail!("The helper has no pipes");
        };
        let (sender, mut lines) = mpsc::unbounded_channel::<Vec<u8>>();
        rt::spawn(async move {
            while let Some(bytes) = lines.recv().await {
                if stdin.write_all(&bytes).await.is_err() || stdin.flush().await.is_err() {
                    return;
                }
            }
        });
        let gone = Deferred::new();
        let ((stdout, told), (stderr, warned)) = (pump(stdout, gone.clone()), pump(stderr, gone.clone()));
        let exited = Deferred::new();
        let (left, done, open) = (gone.clone(), exited.clone(), sender.clone());
        rt::spawn(async move {
            let status = child.wait().await;
            left.resolve(());
            drop(open);
            told.wait().await;
            warned.wait().await;
            rt::tick().await;
            let code = status.map_or(1, |status| status.code().or_else(|| status.signal().map(|signal| 128 + signal)).unwrap_or(1));
            done.resolve(i64::from(code));
        });
        Ok(Rc::new(ChildHelper { pid: pid as i32, stdout: RefCell::new(Some(stdout)), stderr: RefCell::new(Some(stderr)), stdin: sender, gone, exited })
            as Rc<dyn SpawnedHelper>)
    })
}

pub fn read_lines(mut stream: ByteStream, on_line: impl FnMut(&str) + 'static) -> LocalFuture<()> {
    let mut on_line = on_line;
    rt::boxed(async move {
        let mut lines = LineBuffer::new();
        while let Some(chunk) = stream.next().await {
            for line in lines.push(&chunk) {
                on_line(&line);
            }
        }
        let rest = lines.rest();
        if !rest.is_empty() {
            on_line(&rest);
        }
    })
}

pub(crate) fn held<T: Clone + 'static>(work: impl Future<Output = T> + 'static) -> LocalFuture<T> {
    let started = rt::start(work);
    rt::boxed(async move { started.wait().await })
}

pub(crate) async fn sleep_ms(ms: f64) {
    tokio::time::sleep(Duration::try_from_secs_f64(ms / 1000.0).unwrap_or_default()).await;
}

pub(crate) fn make_temp_folder(prefix: &str) -> Result<String> {
    let path = sys::join(&[&sys::tmpdir(), &format!("{prefix}{}", random_tag())]);
    std::fs::DirBuilder::new().mode(0o700).create(&path).map_err(|error| sys::system_error(&error, "mkdtemp", &format!("'{path}'")))?;
    Ok(path)
}

pub(crate) fn random_tag() -> String {
    text::slice(&shared_base::new_id().replace('-', "").to_lowercase(), 0, 8).to_owned()
}
