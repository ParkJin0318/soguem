use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::regex::{RegexExt, js};
use jskit::rt::{self, Deferred, LocalFuture, Timer};
use jskit::{Error, Result, bail, num, re, text};
use server_data::{ProcessRunOptions, ProcessRunning, failure_reason, sys, user_tool_path};
use server_engine::which_executable;
use shared_base::{shell_quote, t};

use crate::backend::{Size, SpawnHelper, SpawnOptions, SpawnedHelper, random_tag, read_lines};

const SHELL_TIMEOUT_MS: u64 = 15_000;
const INSPECT_PATH: &str = "/data/local/tmp/soguem-ui.xml";

pub fn find_adb(sdk: Option<&str>) -> Option<String> {
    let bundled = sdk.map(|sdk| sys::join(&[sdk, "platform-tools", "adb"]));
    bundled.filter(|path| sys::exists(path)).or_else(|| which_executable("adb", &user_tool_path(None)))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct AdbDeviceLine {
    pub serial: String,
    pub state: String,
    pub props: IndexMap<String, String>,
}

pub fn parse_adb_devices(output: &str) -> Vec<AdbDeviceLine> {
    let pair = js(r"^([a-z_]+):(.+)$", "");
    let mut lines = Vec::new();
    for line in output.split('\n') {
        let trimmed = text::trim(line);
        if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with("List of devices") {
            continue;
        }
        let tokens: Vec<&str> = trimmed.split(text::is_space).filter(|token| !token.is_empty()).collect();
        let [serial, state, rest @ ..] = tokens.as_slice() else { continue };
        let props = rest.iter().filter_map(|token| {
            let groups = pair.groups(token)?;
            Some((groups[1].clone()?, groups[2].clone()?))
        });
        lines.push(AdbDeviceLine {
            serial: (*serial).to_owned(),
            state: if *state == "no" { "no permissions".to_owned() } else { (*state).to_owned() },
            props: props.collect(),
        });
    }
    lines
}

pub fn parse_getprop(output: &str) -> IndexMap<String, String> {
    let line = re!(r"(?:^|(?<=[\n\r\x{2028}\x{2029}]))\[([^\]]+)\]: \[([^\]]*)\]");
    line.captures_iter(output).map_while(Result::ok).map(|found| (found[1].to_owned(), found[2].to_owned())).collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
pub struct DisplayGeometry {
    pub width: f64,
    pub height: f64,
    pub rotation: f64,
}

impl DisplayGeometry {
    pub fn size(self) -> Size {
        Size { width: self.width, height: self.height }
    }
}

pub fn parse_display_info(output: &str) -> Option<DisplayGeometry> {
    let numbers = |source: &str| {
        let groups = js(source, "").groups(output)?;
        Some((num::parse(groups[1].as_deref()?), num::parse(groups[2].as_deref()?)))
    };
    if let Some((width, height)) = numbers(r"real (\d+) x (\d+)") {
        let rotation = js(r"\brotation (\d)", "").group(output, 1).map_or(0.0, |rotation| num::parse(&rotation));
        return Some(DisplayGeometry { width, height, rotation });
    }
    let (width, height) = numbers(r"Override size: (\d+)x(\d+)").or_else(|| numbers(r"Physical size: (\d+)x(\d+)"))?;
    Some(DisplayGeometry { width, height, rotation: 0.0 })
}

pub fn unlimited_screenrecord(output: &str) -> bool {
    js(r"Set to 0\s+to remove the time limit", "i").test(output)
}

fn within_seconds(timeout: f64) -> ProcessRunOptions {
    ProcessRunOptions { timeout: Some(timeout), ..Default::default() }
}

pub async fn screenrecord_unlimited(runner: &dyn ProcessRunning, adb: &str, serial: &str) -> bool {
    let help = runner.run(adb, &["-s", serial, "shell", "screenrecord --help 2>&1"], within_seconds(15.0)).await;
    help.is_ok_and(|help| unlimited_screenrecord(&format!("{}\n{}", help.stdout, help.stderr)))
}

pub const DISPLAY_COMMAND: &str = "dumpsys display 2>/dev/null | grep -m1 mOverrideDisplayInfo || wm size";

pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || !bytes.starts_with(&[0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]) {
        return None;
    }
    let at = |from: usize| u32::from_be_bytes([bytes[from], bytes[from + 1], bytes[from + 2], bytes[from + 3]]);
    Some((at(16), at(20)))
}

pub async fn adb_shell_once(runner: &dyn ProcessRunning, adb: &str, serial: &str, command: &str, timeout: Option<f64>) -> Result<String> {
    let result = runner.run(adb, &["-s", serial, "shell", command], within_seconds(timeout.unwrap_or(60.0))).await?;
    if result.exit_code != 0 || js("Error:|Exception", "").test(&result.stdout) {
        bail!("adb shell: {}", failure_reason(&result));
    }
    Ok(result.stdout)
}

pub async fn adb_hierarchy(runner: &dyn ProcessRunning, adb: &str, serial: &str) -> Result<String> {
    let dumped = runner.run(adb, &["-s", serial, "shell", "uiautomator", "dump", INSPECT_PATH], within_seconds(60.0)).await?;
    if dumped.exit_code != 0 {
        bail!("{}", t!("Couldn't read the screen's elements: {dumped}", dumped = failure_reason(&dumped)));
    }
    let read = runner.run(adb, &["-s", serial, "exec-out", "cat", INSPECT_PATH], within_seconds(30.0)).await?;
    if read.exit_code != 0 {
        bail!("{}", t!("Couldn't read the screen's elements: {read}", read = failure_reason(&read)));
    }
    Ok(read.stdout)
}

pub async fn adb_screencap(runner: &dyn ProcessRunning, adb: &str, serial: &str) -> Result<Vec<u8>> {
    let options = ProcessRunOptions { timeout: Some(30.0), binary: Some(true), ..Default::default() };
    let mut result = runner.run(adb, &["-s", serial, "exec-out", "screencap", "-p"], options).await?;
    match result.stdout_bytes.take() {
        Some(png) if result.exit_code == 0 && png_size(&png).is_some() => Ok(png),
        _ => bail!("{}", t!("Couldn't take a screenshot: {result}", result = failure_reason(&result))),
    }
}

pub fn open_url_command(url: &str) -> String {
    format!("am start -a android.intent.action.VIEW -d {}", shell_quote(url))
}

pub fn launch_command(app: &str) -> Result<String> {
    if !js(r"^[\w.]+(\/[\w.$]+)?$", "").test(app) {
        bail!("{}", t!("Not a package name: {app}", app = app));
    }
    Ok(if app.contains('/') { format!("am start -n {app}") } else { format!("monkey -p {app} -c android.intent.category.LAUNCHER 1") })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShellOutput {
    pub code: i64,
    pub output: String,
}

struct Waiter {
    id: i64,
    lines: Vec<String>,
    settle: Deferred<Result<ShellOutput>>,
    timer: Timer,
}

pub struct AdbShell {
    spawn: SpawnHelper,
    command: Rc<dyn Fn() -> Result<Vec<String>>>,
    helper: RefCell<Option<Rc<dyn SpawnedHelper>>>,
    waiters: RefCell<VecDeque<Waiter>>,
    counter: Cell<i64>,
    mark: String,
    last_error: RefCell<String>,
}

impl AdbShell {
    pub fn new(spawn: SpawnHelper, command: Rc<dyn Fn() -> Result<Vec<String>>>) -> Rc<Self> {
        Rc::new(AdbShell {
            spawn,
            command,
            helper: RefCell::default(),
            waiters: RefCell::default(),
            counter: Cell::new(0),
            mark: format!("__soguem_{}", random_tag()),
            last_error: RefCell::default(),
        })
    }

    pub fn run(self: &Rc<Self>, command: &str, timeout_ms: Option<u64>) -> LocalFuture<Result<ShellOutput>> {
        let helper = match self.ensure() {
            Ok(helper) => helper,
            Err(error) => return rt::ready(Err(error)),
        };
        let id = self.counter.get() + 1;
        self.counter.set(id);
        let (shell, late) = (self.clone(), text::slice(command, 0, 80).to_owned());
        let timer = rt::set_timeout(timeout_ms.unwrap_or(SHELL_TIMEOUT_MS), move || {
            shell.reset(Error::msg(t!("adb shell didn't respond: {command}", command = late)));
        });
        let settle = Deferred::new();
        self.waiters.borrow_mut().push_back(Waiter { id, lines: Vec::new(), settle: settle.clone(), timer });
        helper.write(&format!("{command} 2>&1; echo \"{} {id} $?\"\n", self.mark));
        rt::boxed(async move { settle.wait().await })
    }

    pub fn check(self: &Rc<Self>, command: &str, timeout_ms: Option<u64>) -> LocalFuture<Result<String>> {
        let ran = self.run(command, timeout_ms);
        rt::boxed(async move {
            let ShellOutput { code, output } = ran.await?;
            if code != 0 || re!(r"(?:^|(?<=[\n\r\x{2028}\x{2029}]))Error:|Exception").test(&output) {
                let last = text::trim(&output).split('\n').next_back().map(str::to_owned);
                bail!("adb shell: {}", last.unwrap_or_else(|| t!("exit code {code}", code = code)));
            }
            Ok(output)
        })
    }

    pub fn close(&self) {
        self.reset(Error::msg(t!("Closed the adb shell")));
    }

    fn uses(&self, helper: &Rc<dyn SpawnedHelper>) -> bool {
        self.helper.borrow().as_ref().is_some_and(|known| Rc::ptr_eq(known, helper))
    }

    fn ensure(self: &Rc<Self>) -> Result<Rc<dyn SpawnedHelper>> {
        if let Some(helper) = self.helper.borrow().as_ref() {
            return Ok(helper.clone());
        }
        let helper = (self.spawn)(&(self.command)()?, SpawnOptions::default())?;
        self.helper.replace(Some(helper.clone()));
        let pattern = js(&format!(r"{} (\d+) (\d+)$", self.mark), "");
        let (shell, reader) = (self.clone(), helper.clone());
        rt::spawn(read_lines(helper.stdout(), move |line| {
            if shell.uses(&reader) {
                shell.line(&pattern, line);
            }
        }));
        let shell = self.clone();
        rt::spawn(read_lines(helper.stderr(), move |line| {
            let line = text::trim(line);
            if !line.is_empty() {
                shell.last_error.replace(line.to_owned());
            }
        }));
        let (shell, gone) = (self.clone(), helper.clone());
        rt::spawn(async move {
            gone.exited().wait().await;
            if shell.uses(&gone) {
                shell.helper.take();
                let last_error = shell.last_error.borrow().clone();
                let reason = if last_error.is_empty() { t!("The adb shell ended") } else { t!("The adb shell ended: {lastError}", lastError = last_error) };
                shell.fail(&Error::msg(reason));
            }
        });
        Ok(helper)
    }

    fn line(&self, pattern: &jskit::regex::Regex, line: &str) {
        let mut waiters = self.waiters.borrow_mut();
        let Some(captures) = pattern.captures(line).ok().flatten() else {
            if let Some(head) = waiters.front_mut() {
                head.lines.push(line.to_owned());
            }
            return;
        };
        let Some(head) = waiters.front_mut() else { return };
        let before = &line[..captures.get(0).map_or(0, |found| found.start())];
        if !before.is_empty() {
            head.lines.push(before.to_owned());
        }
        if head.id as f64 != num::parse(&captures[1]) {
            return;
        }
        let code = num::parse(&captures[2]) as i64;
        let Some(head) = waiters.pop_front() else { return };
        drop(waiters);
        head.timer.clear();
        head.settle.resolve(Ok(ShellOutput { code, output: head.lines.join("\n") }));
    }

    fn fail(&self, error: &Error) {
        for waiter in self.waiters.take() {
            waiter.timer.clear();
            waiter.settle.resolve(Err(error.clone()));
        }
    }

    fn reset(&self, error: Error) {
        let helper = self.helper.take();
        self.fail(&error);
        if let Some(helper) = helper {
            helper.kill(None);
        }
    }
}
