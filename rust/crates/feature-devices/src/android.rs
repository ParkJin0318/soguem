use std::cell::{Cell, RefCell};
use std::fs::OpenOptions;
use std::process::Stdio;
use std::rc::Rc;

use httpkit::Bytes;
use indexmap::{IndexMap, IndexSet};
use jskit::child::heed_signals;
use jskit::regex::{RegexExt, js};
use jskit::rt::{self, LocalFuture, Timer};
use jskit::{Result, bail, intl, json, num, text, time};
use server_data::{ProcessRunOptions, ProcessRunning, sys, user_tool_path};
use shared_base::t;
use shared_protocol::devices::screen::{ScreenInput, ScreenModifier, ScreenNotice, ScreenTouchPhase, rgb_frame};
use shared_protocol::protocol::devices::{DeviceButton, DevicePlatform, DevicePower, DeviceView};

use crate::adb::{adb_hierarchy, adb_shell_once, find_adb, launch_command, open_url_command, screenrecord_unlimited};
use crate::adb_record::{AdbRecordSeams, find_ffmpeg, start_adb_recording};
use crate::backend::{
    DeviceBackend, DeviceRecording, Point, ScreenSink, ScreenStream, Size, SpawnHelper, ToolScreenshot, make_temp_folder, sleep_ms, spawn_helper, tool_divisor,
};
use crate::emulator_grpc::{EmulatorAuth, EmulatorChannel, EmulatorMethod, ServerStream};
use crate::protobuf::{ProtoMessage, ProtoWriter};

const DISCOVERY_TIMEOUT_MS: i64 = 120_000;
const BOOT_TIMEOUT_MS: i64 = 300_000;
const SHUTDOWN_TIMEOUT_MS: i64 = 30_000;
const PNG: i64 = 0;
const RGB888: i64 = 2;
const KEY_DOWN: i64 = 0;
const KEY_UP: i64 = 1;
const KEY_PRESS: i64 = 2;
const TOUCH_FINGER: i64 = 0;
const WHEEL_FINGER: i64 = 1;
const WHEEL_RELEASE_MS: u64 = 150;
const INSPECT_LINES: usize = 300;
const FILE_CACHE_MS: i64 = 1_000;
const PROBE_EDGE: i64 = 16;

fn button_key(button: DeviceButton) -> &'static str {
    match button {
        DeviceButton::Home => "GoHome",
        DeviceButton::Back => "GoBack",
        DeviceButton::AppSwitcher => "AppSwitch",
        DeviceButton::Lock => "Power",
        DeviceButton::VolumeUp => "AudioVolumeUp",
        DeviceButton::VolumeDown => "AudioVolumeDown",
    }
}

pub type LaunchEmulator = Rc<dyn Fn(&str, &[&str], &str) -> Result<()>>;

#[derive(Clone)]
pub struct AndroidSeams {
    pub runner: Rc<dyn ProcessRunning>,
    pub spawn: SpawnHelper,
    pub sdk: Rc<dyn Fn() -> Option<String>>,
    pub avd_home: String,
    pub discovery: String,
    pub launch: LaunchEmulator,
    pub alive: Rc<dyn Fn(i64) -> bool>,
}

impl AndroidSeams {
    pub fn new(runner: Rc<dyn ProcessRunning>) -> Self {
        let home = sys::homedir();
        AndroidSeams {
            runner,
            spawn: spawn_helper(),
            sdk: Rc::new(android_sdk),
            avd_home: sys::env("ANDROID_AVD_HOME").unwrap_or_else(|| sys::join(&[&home, ".android", "avd"])),
            discovery: sys::join(&[&home, "Library", "Caches", "TemporaryItems", "avd", "running"]),
            launch: Rc::new(launch_detached),
            alive: Rc::new(|pid| signal(pid, 0)),
        }
    }
}

fn signal(pid: i64, number: i32) -> bool {
    i32::try_from(pid).is_ok_and(|pid| unsafe { libc::kill(pid, number) } == 0)
}

fn launch_detached(command: &str, args: &[&str], log: &str) -> Result<()> {
    let out = OpenOptions::new().append(true).create(true).open(log).map_err(|error| sys::system_error(&error, "open", &format!("'{log}'")))?;
    let mut process = tokio::process::Command::new(command);
    process.args(args).stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out).env("PATH", user_tool_path(None));
    unsafe {
        process.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    heed_signals(&mut process);
    let mut child = process.spawn().map_err(|error| sys::system_error(&error, "spawn", command))?;
    rt::spawn(async move {
        let _ = child.wait().await;
    });
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunningEmulator {
    pub pid: i64,
    pub avd: String,
    pub serial: String,
    pub auth: EmulatorAuth,
}

#[derive(Clone)]
struct Avd {
    name: String,
    display: String,
    api: Option<String>,
    size: Size,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ToolSpace {
    pub area: Size,
    pub divisor: f64,
}

pub fn visible_area(format: &ProtoMessage<'_>, configured: Size) -> Result<Size> {
    let folded = format.message(7)?;
    let (width, height) = (folded.int(1), folded.int(2));
    Ok(if width > 0 && height > 0 { Size { width: width as f64, height: height as f64 } } else { configured })
}

pub fn tool_to_touch(point: Point, space: ToolSpace, configured: Size) -> Point {
    Point { x: ((point.x * space.divisor) / space.area.width) * configured.width, y: ((point.y * space.divisor) / space.area.height) * configured.height }
}

pub fn android_sdk() -> Option<String> {
    let candidates = [sys::env("ANDROID_HOME"), sys::env("ANDROID_SDK_ROOT"), Some(sys::join(&[&sys::homedir(), "Library", "Android", "sdk"]))];
    candidates.into_iter().flatten().find(|path| !path.is_empty() && sys::exists(&sys::join(&[path, "emulator", "emulator"])))
}

fn ini_values(text: &str) -> IndexMap<String, String> {
    let pairs = text.split('\n').filter_map(|line| line.split_once('=').filter(|(name, _)| !name.is_empty()));
    pairs.map(|(name, value)| (text::trim(name).to_owned(), text::trim(value).to_owned())).collect()
}

fn read_ini(path: &str) -> IndexMap<String, String> {
    sys::read_text(path).map(|text| ini_values(&text)).unwrap_or_default()
}

pub fn parse_discovery(text: &str, pid: i64) -> Option<RunningEmulator> {
    let values = ini_values(text);
    let port = num::parse(values.get("grpc.port")?);
    if port.fract() != 0.0 || port <= 0.0 || port > f64::from(u16::MAX) || port.is_nan() {
        return None;
    }
    Some(RunningEmulator {
        pid,
        avd: values.get("avd.id")?.clone(),
        serial: format!("emulator-{}", values.get("port.serial")?),
        auth: EmulatorAuth {
            port: port as u16,
            token: values.get("grpc.token").filter(|token| !token.is_empty()).cloned(),
            jwks: values.get("grpc.jwks").cloned(),
            jwk_active: values.get("grpc.jwk_active").cloned(),
        },
    })
}

fn whole(value: f64) -> String {
    num::to_string(num::round(value))
}

pub fn describe_hierarchy(xml: &str, divisor: f64) -> String {
    let (attribute, corners) = (js(r#"([\w-]+)="([^"]*)""#, "g"), js(r"\[(\d+),(\d+)\]\[(\d+),(\d+)\]", ""));
    let mut lines: Vec<String> = Vec::new();
    for found in js(r"<node\b([^>]*?)\/?>", "g").captures_iter(xml).map_while(std::result::Result::ok) {
        if lines.len() >= INSPECT_LINES {
            break;
        }
        let pairs = attribute.captures_iter(&found[1]).map_while(std::result::Result::ok);
        let attributes: IndexMap<String, String> = pairs.map(|pair| (pair[1].to_owned(), decode_xml(&pair[2]))).collect();
        let value = |name: &str| attributes.get(name).map_or("", String::as_str);
        let (text, description, id) = (value("text"), value("content-desc"), value("resource-id"));
        let clickable = value("clickable") == "true";
        if text.is_empty() && description.is_empty() && !(clickable && !id.is_empty()) {
            continue;
        }
        let Some(bounds) = corners.captures(value("bounds")).ok().flatten() else { continue };
        let [x1, y1, x2, y2] = [1, 2, 3, 4].map(|index| num::parse(&bounds[index]) / divisor);
        let kind = attributes.get("class").map_or("View", |class| class.rsplit('.').next().unwrap_or(class));
        let mut line = format!("- {kind}");
        for label in [text, description].into_iter().filter(|part| !part.is_empty()) {
            line.push_str(&format!(" {}", json::stringify(label)));
        }
        if !id.is_empty() {
            line.push_str(&format!(" id={id}"));
        }
        if clickable {
            line.push_str(" (clickable)");
        }
        line.push_str(&format!(" center=({}, {})", whole((x1 + x2) / 2.0), whole((y1 + y2) / 2.0)));
        line.push_str(&format!(" frame={},{} {}×{}", whole(x1), whole(y1), whole(x2 - x1), whole(y2 - y1)));
        lines.push(line);
    }
    if lines.is_empty() {
        return "No labelled elements are on screen.".to_owned();
    }
    if lines.len() >= INSPECT_LINES {
        lines.push(format!("…(first {INSPECT_LINES} elements)"));
    }
    lines.join("\n")
}

fn decode_xml(text: &str) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(text.len());
    let mut at = 0;
    for entity in js(r"&(lt|gt|quot|apos|amp|#\d+);", "g").captures_iter(text).map_while(std::result::Result::ok) {
        let Some(whole) = entity.get(0) else { continue };
        units.extend(text[at..whole.start()].encode_utf16());
        at = whole.end();
        let code = match &entity[1] {
            "lt" => u32::from('<'),
            "gt" => u32::from('>'),
            "quot" => u32::from('"'),
            "apos" => u32::from('\''),
            "amp" => u32::from('&'),
            number => number[1..].parse().unwrap_or(u32::MAX),
        };
        match (u16::try_from(code), char::from_u32(code)) {
            (Ok(unit), _) => units.push(unit),
            (_, Some(char)) => units.extend(char.encode_utf16(&mut [0; 2]).iter()),
            _ => units.push(0xfffd),
        }
    }
    units.extend(text[at..].encode_utf16());
    String::from_utf16_lossy(&units)
}

fn emulator_screenshot(format: i64, size: Option<(i64, i64)>) -> Vec<u8> {
    let request = ProtoWriter::new().varint(1, format);
    match size {
        Some((width, height)) => request.varint(3, width).varint(4, height).finish(),
        None => request.finish(),
    }
}

struct EmulatorScreen {
    closed: Rc<Cell<bool>>,
    stream: ServerStream,
}

impl ScreenStream for EmulatorScreen {
    fn close(&self) {
        self.closed.set(true);
        self.stream.cancel();
    }
}

struct Cached<T> {
    at: i64,
    value: Vec<T>,
}

fn cached<T: Clone>(cache: &RefCell<Option<Cached<T>>>, read: impl FnOnce() -> Vec<T>) -> Vec<T> {
    if let Some(known) = cache.borrow().as_ref()
        && time::now_ms() - known.at < FILE_CACHE_MS
    {
        return known.value.clone();
    }
    let value = read();
    cache.replace(Some(Cached { at: time::now_ms(), value: value.clone() }));
    value
}

struct Wheel {
    at: Point,
    timer: Timer,
}

struct Channel {
    pid: i64,
    channel: Rc<EmulatorChannel>,
}

pub struct AndroidDevices {
    seams: AndroidSeams,
    channels: RefCell<IndexMap<String, Channel>>,
    booting: RefCell<IndexSet<String>>,
    wheels: RefCell<IndexMap<String, Wheel>>,
    avd_cache: RefCell<Option<Cached<Avd>>>,
    running_cache: RefCell<Option<Cached<RunningEmulator>>>,
}

impl AndroidDevices {
    pub fn new(seams: AndroidSeams) -> Rc<Self> {
        Rc::new(AndroidDevices {
            seams,
            channels: RefCell::default(),
            booting: RefCell::default(),
            wheels: RefCell::default(),
            avd_cache: RefCell::default(),
            running_cache: RefCell::default(),
        })
    }

    fn adb(&self) -> Option<String> {
        find_adb((self.seams.sdk)().as_deref())
    }

    fn need_adb(&self) -> Result<String> {
        match self.adb() {
            Some(adb) => Ok(adb),
            None => bail!("{}", t!("Couldn't find adb.")),
        }
    }

    fn avds(&self) -> Vec<Avd> {
        cached(&self.avd_cache, || self.read_avds())
    }

    fn read_avds(&self) -> Vec<Avd> {
        let home = &self.seams.avd_home;
        let Ok(names) = sys::read_dir(home) else { return Vec::new() };
        let mut avds: Vec<Avd> = names
            .iter()
            .filter_map(|name| {
                let name = name.strip_suffix(".ini")?;
                let pointer = read_ini(&sys::join(&[home, &format!("{name}.ini")]));
                let folder = pointer.get("path").cloned().unwrap_or_else(|| sys::join(&[home, &format!("{name}.avd")]));
                let config = read_ini(&sys::join(&[&folder, "config.ini"]));
                if config.is_empty() {
                    return None;
                }
                let image = config.get("image.sysdir.1").or_else(|| config.get("target")).or_else(|| pointer.get("target"));
                let side = |name: &str, usual: f64| config.get(name).map_or(usual, |value| num::parse(value));
                Some(Avd {
                    name: name.to_owned(),
                    display: config.get("avd.ini.displayname").cloned().unwrap_or_else(|| name.replace('_', " ")),
                    api: image.and_then(|image| js(r"android-([\d.]+)", "").group(image, 1)),
                    size: Size { width: side("hw.lcd.width", 1080.0), height: side("hw.lcd.height", 1920.0) },
                })
            })
            .collect();
        avds.sort_by(|left, right| intl::compare(&left.display, &right.display));
        avds
    }

    fn running(&self) -> Vec<RunningEmulator> {
        cached(&self.running_cache, || self.read_running())
    }

    fn read_running(&self) -> Vec<RunningEmulator> {
        let folder = &self.seams.discovery;
        let Ok(names) = sys::read_dir(folder) else { return Vec::new() };
        let file = js(r"^pid_(\d+)(_info)?\.ini$", "");
        let running = names.iter().filter_map(|name| {
            let pid = num::parse(&file.group(name, 1)?) as i64;
            if !(self.seams.alive)(pid) {
                return None;
            }
            parse_discovery(&sys::read_text(&sys::join(&[folder, name])).ok()?, pid)
        });
        running.collect()
    }

    fn find(&self, avd: &str) -> Option<RunningEmulator> {
        self.running().into_iter().find(|emulator| emulator.avd == avd)
    }

    fn need(&self, avd: &str) -> Result<RunningEmulator> {
        match self.find(avd) {
            Some(emulator) => Ok(emulator),
            None => bail!("{}", t!("The emulator \"{avd}\" is off.", avd = avd)),
        }
    }

    fn channel(&self, avd: &str) -> Result<Rc<EmulatorChannel>> {
        let emulator = self.need(avd)?;
        if let Some(known) = self.channels.borrow().get(avd).filter(|known| known.pid == emulator.pid) {
            return Ok(known.channel.clone());
        }
        let channel = EmulatorChannel::new(emulator.auth);
        let known = self.channels.borrow_mut().insert(avd.to_owned(), Channel { pid: emulator.pid, channel: channel.clone() });
        if let Some(known) = known {
            known.channel.close();
        }
        Ok(channel)
    }

    fn drop_channel(&self, avd: &str) {
        let known = self.channels.borrow_mut().shift_remove(avd);
        if let Some(known) = known {
            known.channel.close();
        }
    }

    async fn call(&self, avd: &str, method: EmulatorMethod, request: ProtoWriter) -> Result<Vec<u8>> {
        self.channel(avd)?.unary(method, request.finish()).await
    }

    async fn booted(&self, avd: &str) -> Result<bool> {
        let status = self.call(avd, EmulatorMethod::GetStatus, ProtoWriter::new()).await?;
        Ok(ProtoMessage::decode(&status)?.bool(3))
    }

    fn display(&self, avd: &str) -> Size {
        let known = self.avds().into_iter().find(|candidate| candidate.name == avd);
        known.map_or(Size { width: 1080.0, height: 1920.0 }, |known| known.size)
    }

    async fn tool_space(&self, avd: &str) -> Result<ToolSpace> {
        let request = emulator_screenshot(RGB888, Some((PROBE_EDGE, PROBE_EDGE)));
        let reply = self.channel(avd)?.unary(EmulatorMethod::GetScreenshot, request).await?;
        let area = visible_area(&ProtoMessage::decode(&reply)?.message(1)?, self.display(avd))?;
        Ok(ToolSpace { area, divisor: tool_divisor(area.width, area.height, None) })
    }

    async fn touch(&self, avd: &str, finger: i64, at: Point, pressed: bool) -> Result<()> {
        let display = self.display(avd);
        let within = |value: f64, limit: f64| num::round(value.max(0.0).min(limit - 1.0)) as i64;
        let touch =
            ProtoWriter::new().varint(1, within(at.x, display.width)).varint(2, within(at.y, display.height)).varint(3, finger).varint(4, i64::from(pressed));
        self.call(avd, EmulatorMethod::SendTouch, ProtoWriter::new().message(1, touch)).await.map(drop)
    }

    async fn wheel(self: &Rc<Self>, avd: &str, at: Point, by: Point) -> Result<()> {
        let current = self.wheels.borrow().get(avd).map(|wheel| {
            wheel.timer.clear();
            wheel.at
        });
        let start = current.unwrap_or(at);
        if current.is_none() {
            self.touch(avd, WHEEL_FINGER, start, true).await?;
        }
        let next = Point { x: start.x - by.x, y: start.y - by.y };
        self.touch(avd, WHEEL_FINGER, next, true).await?;
        let (devices, name) = (self.clone(), avd.to_owned());
        let timer = rt::set_timeout(WHEEL_RELEASE_MS, move || {
            devices.wheels.borrow_mut().shift_remove(&name);
            rt::spawn(async move {
                let _ = devices.touch(&name, WHEEL_FINGER, next, false).await;
            });
        });
        self.wheels.borrow_mut().insert(avd.to_owned(), Wheel { at: next, timer });
        Ok(())
    }

    async fn key(&self, avd: &str, event: i64, key: &str) -> Result<()> {
        self.call(avd, EmulatorMethod::SendKey, ProtoWriter::new().varint(2, event).string(4, key)).await.map(drop)
    }

    async fn text(&self, avd: &str, text: &str) -> Result<()> {
        if text.chars().all(|char| (' '..='~').contains(&char)) {
            return self.call(avd, EmulatorMethod::SendKey, ProtoWriter::new().string(5, text)).await.map(drop);
        }
        self.call(avd, EmulatorMethod::SetClipboard, ProtoWriter::new().string(1, text)).await?;
        self.key(avd, KEY_DOWN, "Control").await?;
        self.key(avd, KEY_PRESS, "v").await?;
        self.key(avd, KEY_UP, "Control").await
    }

    async fn shell(&self, avd: &str, command: &str) -> Result<()> {
        let adb = self.need_adb()?;
        let serial = self.need(avd)?.serial;
        adb_shell_once(&self.seams.runner, &adb, &serial, command, None).await.map(drop)
    }

    async fn start_up(&self, avd: &str) -> Result<()> {
        if self.find(avd).is_none() {
            let Some(sdk) = (self.seams.sdk)() else { bail!("{}", t!("Couldn't find the Android SDK emulator.")) };
            let log = sys::join(&[&make_temp_folder("soguem-emulator-")?, &format!("{avd}.log")]);
            let args = ["-avd", avd, "-grpc-use-token", "-no-window", "-no-boot-anim"];
            (self.seams.launch)(&sys::join(&[&sdk, "emulator", "emulator"]), &args, &log)?;
            let deadline = time::now_ms() + DISCOVERY_TIMEOUT_MS;
            while self.find(avd).is_none() {
                if time::now_ms() > deadline {
                    bail!("{}", t!("The emulator didn't come up. Log: {log}", log = log));
                }
                rt::sleep(500).await;
                self.running_cache.take();
            }
        }
        let deadline = time::now_ms() + BOOT_TIMEOUT_MS;
        loop {
            if self.booted(avd).await.unwrap_or(false) {
                return Ok(());
            }
            if self.find(avd).is_none() {
                bail!("{}", t!("The emulator quit while starting."));
            }
            if time::now_ms() > deadline {
                bail!("{}", t!("The emulator didn't finish starting."));
            }
            rt::sleep(1_000).await;
        }
    }

    async fn shut_down(&self, avd: &str) {
        self.running_cache.take();
        let Some(emulator) = self.find(avd) else { return };
        self.drop_channel(avd);
        let killed = match self.adb() {
            Some(adb) => {
                let options = ProcessRunOptions { timeout: Some(30.0), ..Default::default() };
                let result = self.seams.runner.run(&adb, &["-s", &emulator.serial, "emu", "kill"], options).await;
                result.is_ok_and(|result| result.exit_code == 0)
            }
            None => false,
        };
        if !killed {
            signal(emulator.pid, libc::SIGTERM);
        }
        let deadline = time::now_ms() + SHUTDOWN_TIMEOUT_MS;
        while time::now_ms() < deadline {
            self.running_cache.take();
            if self.find(avd).is_none() {
                return;
            }
            rt::sleep(300).await;
        }
    }

    async fn show(&self, avd: &str, size: Size, sink: Rc<dyn ScreenSink>) -> Result<Rc<dyn ScreenStream>> {
        let channel = self.channel(avd)?;
        let display = self.display(avd);
        let side = |value: f64| num::round(value).max(1.0) as i64;
        let request = emulator_screenshot(RGB888, Some((side(size.width), side(size.height))));
        let closed = Rc::new(Cell::new(false));
        let (frames, quiet, mut shown) = (sink.clone(), closed.clone(), None);
        let stream = channel.server_stream(
            EmulatorMethod::StreamScreenshot,
            request,
            move |message| {
                let image = ProtoMessage::decode(message)?;
                let format = image.message(1)?;
                let (width, height, pixels) = (format.int(3), format.int(4), image.bytes(4));
                if width == 0 || height == 0 || pixels.len() as f64 != width as f64 * height as f64 * 3.0 {
                    return Ok(());
                }
                let area = visible_area(&format, display)?;
                if shown != Some(area) {
                    shown = Some(area);
                    frames.notice(ScreenNotice::Screen { width: area.width as i64, height: area.height as i64 });
                }
                frames.frame(Bytes::from(rgb_frame(width, height, pixels)), true);
                Ok(())
            },
            move |error| {
                if !quiet.get() {
                    sink.end(error.map(|error| error.message()).as_deref());
                }
            },
        );
        Ok(Rc::new(EmulatorScreen { closed, stream: stream.await? }))
    }

    async fn receive(self: &Rc<Self>, avd: &str, input: ScreenInput) -> Result<()> {
        let display = self.display(avd);
        match input {
            ScreenInput::Touch { phase, x, y } => {
                let at = Point { x: x.0 * display.width, y: y.0 * display.height };
                self.touch(avd, TOUCH_FINGER, at, phase != ScreenTouchPhase::Up).await
            }
            ScreenInput::Scroll { x, y, dx, dy } => {
                let at = Point { x: x.0 * display.width, y: y.0 * display.height };
                self.wheel(avd, at, Point { x: dx.0 * display.width, y: dy.0 * display.height }).await
            }
            ScreenInput::Key { modifiers, .. } if modifiers.contains(&ScreenModifier::Command) => Ok(()),
            ScreenInput::Key { key, .. } => self.key(avd, KEY_PRESS, &key).await,
            ScreenInput::Text { text } => self.text(avd, &text).await,
            ScreenInput::Button { button } => self.key(avd, KEY_PRESS, button_key(button)).await,
        }
    }

    async fn shoot(&self, avd: &str) -> Result<ToolScreenshot> {
        let ToolSpace { area, divisor } = self.tool_space(avd).await?;
        let (width, height) = ((area.width / divisor).floor() as i64, (area.height / divisor).floor() as i64);
        let request = emulator_screenshot(PNG, Some((width, height)));
        let reply = self.channel(avd)?.unary(EmulatorMethod::GetScreenshot, request).await?;
        let image = ProtoMessage::decode(&reply)?;
        let png = image.bytes(4);
        if png.is_empty() {
            bail!("{}", t!("The screen is off, so the screenshot is empty."));
        }
        let format = image.message(1)?;
        let or = |value: i64, other: i64| if value == 0 { other } else { value };
        Ok(ToolScreenshot { png: png.to_vec(), width: or(format.int(3), width), height: or(format.int(4), height) })
    }

    async fn drag(&self, avd: &str, from: Point, to: Point, duration_ms: f64) -> Result<()> {
        let space = self.tool_space(avd).await?;
        let display = self.display(avd);
        let steps = num::round(duration_ms / 16.0).max(2.0);
        for step in 0..=steps as u32 {
            let part = f64::from(step) / steps;
            let at = Point { x: from.x + (to.x - from.x) * part, y: from.y + (to.y - from.y) * part };
            self.touch(avd, TOUCH_FINGER, tool_to_touch(at, space, display), true).await?;
            sleep_ms(duration_ms / steps).await;
        }
        self.touch(avd, TOUCH_FINGER, tool_to_touch(to, space, display), false).await
    }
}

impl DeviceBackend for AndroidDevices {
    fn platform(&self) -> DevicePlatform {
        DevicePlatform::Android
    }

    fn scheme(&self) -> &str {
        "android"
    }

    fn unavailable(self: Rc<Self>) -> LocalFuture<Result<Option<String>>> {
        rt::ready(Ok(if (self.seams.sdk)().is_none() {
            Some(t!("Couldn't find the Android SDK emulator. Install Android Emulator with the SDK Manager in Android Studio."))
        } else if self.adb().is_none() {
            Some(t!("Couldn't find adb. Install Android SDK Platform-Tools with the SDK Manager."))
        } else {
            None
        }))
    }

    fn list(self: Rc<Self>) -> LocalFuture<Result<Vec<DeviceView>>> {
        self.avd_cache.take();
        self.running_cache.take();
        let running: IndexSet<String> = self.running().into_iter().map(|emulator| emulator.avd).collect();
        let booting = self.booting.borrow();
        let views = self.avds().into_iter().map(|avd| DeviceView {
            power: if booting.contains(&avd.name) {
                DevicePower::Booting
            } else if running.contains(&avd.name) {
                DevicePower::Booted
            } else {
                DevicePower::Shutdown
            },
            id: avd.name,
            platform: DevicePlatform::Android,
            name: avd.display,
            detail: avd.api.map(|api| format!("API {api}")),
            reason: None,
            physical: None,
        });
        rt::ready(Ok(views.collect()))
    }

    fn boot(self: Rc<Self>, avd: &str) -> LocalFuture<Result<()>> {
        if !self.avds().iter().any(|candidate| candidate.name == avd) {
            return rt::ready(Err(jskit::Error::msg(t!("There's no AVD named \"{avd}\".", avd = avd))));
        }
        self.booting.borrow_mut().insert(avd.to_owned());
        let avd = avd.to_owned();
        rt::boxed(async move {
            let booted = self.start_up(&avd).await;
            self.booting.borrow_mut().shift_remove(&avd);
            booted
        })
    }

    fn shutdown(self: Rc<Self>, avd: &str) -> LocalFuture<Result<()>> {
        let avd = avd.to_owned();
        rt::boxed(async move {
            self.shut_down(&avd).await;
            Ok(())
        })
    }

    fn buttons(&self) -> Vec<DeviceButton> {
        use DeviceButton::{AppSwitcher, Back, Home, Lock, VolumeDown, VolumeUp};
        vec![Back, Home, AppSwitcher, Lock, VolumeUp, VolumeDown]
    }

    fn screen(self: Rc<Self>, avd: &str, size: Size, sink: Rc<dyn ScreenSink>) -> LocalFuture<Result<Rc<dyn ScreenStream>>> {
        let avd = avd.to_owned();
        rt::boxed(async move { self.show(&avd, size, sink).await })
    }

    fn input(self: Rc<Self>, avd: &str, input: ScreenInput) -> LocalFuture<Result<()>> {
        let avd = avd.to_owned();
        rt::boxed(async move { self.receive(&avd, input).await })
    }

    fn screenshot(self: Rc<Self>, avd: &str) -> LocalFuture<Result<ToolScreenshot>> {
        let avd = avd.to_owned();
        rt::boxed(async move { self.shoot(&avd).await })
    }

    fn tap(self: Rc<Self>, avd: &str, x: f64, y: f64) -> LocalFuture<Result<()>> {
        let avd = avd.to_owned();
        rt::boxed(async move {
            let at = tool_to_touch(Point { x, y }, self.tool_space(&avd).await?, self.display(&avd));
            self.touch(&avd, TOUCH_FINGER, at, true).await?;
            rt::sleep(50).await;
            self.touch(&avd, TOUCH_FINGER, at, false).await
        })
    }

    fn swipe(self: Rc<Self>, avd: &str, from: Point, to: Point, duration_ms: f64) -> LocalFuture<Result<()>> {
        let avd = avd.to_owned();
        rt::boxed(async move { self.drag(&avd, from, to, duration_ms).await })
    }

    fn type_text(self: Rc<Self>, avd: &str, text: &str) -> LocalFuture<Result<()>> {
        let (avd, text) = (avd.to_owned(), text.to_owned());
        rt::boxed(async move { self.text(&avd, &text).await })
    }

    fn press(self: Rc<Self>, avd: &str, button: DeviceButton) -> LocalFuture<Result<()>> {
        let avd = avd.to_owned();
        rt::boxed(async move { self.key(&avd, KEY_PRESS, button_key(button)).await })
    }

    fn inspect(self: Rc<Self>, avd: &str) -> LocalFuture<Result<String>> {
        let avd = avd.to_owned();
        rt::boxed(async move {
            let serial = self.need(&avd)?.serial;
            let divisor = self.tool_space(&avd).await?.divisor;
            let adb = self.need_adb()?;
            Ok(describe_hierarchy(&adb_hierarchy(&self.seams.runner, &adb, &serial).await?, divisor))
        })
    }

    fn open_url(self: Rc<Self>, avd: &str, url: &str) -> LocalFuture<Result<()>> {
        let (avd, command) = (avd.to_owned(), open_url_command(url));
        rt::boxed(async move { self.shell(&avd, &command).await })
    }

    fn launch(self: Rc<Self>, avd: &str, app: &str) -> LocalFuture<Result<()>> {
        let (avd, command) = (avd.to_owned(), launch_command(app));
        rt::boxed(async move { self.shell(&avd, &command?).await })
    }

    fn capture(self: Rc<Self>, avd: &str) -> LocalFuture<Result<Vec<u8>>> {
        let avd = avd.to_owned();
        rt::boxed(async move {
            let reply = self.channel(&avd)?.unary(EmulatorMethod::GetScreenshot, emulator_screenshot(PNG, None)).await?;
            let image = ProtoMessage::decode(&reply)?;
            let png = image.bytes(4);
            if png.is_empty() {
                bail!("{}", t!("The screen is off, so the screenshot is empty."));
            }
            Ok(png.to_vec())
        })
    }

    fn record(self: Rc<Self>, avd: &str) -> LocalFuture<Result<Rc<dyn DeviceRecording>>> {
        let avd = avd.to_owned();
        rt::boxed(async move {
            let serial = self.need(&avd)?.serial;
            let adb = self.need_adb()?;
            let unlimited = screenrecord_unlimited(&self.seams.runner, &adb, &serial).await;
            start_adb_recording(AdbRecordSeams {
                runner: self.seams.runner.clone(),
                spawn: self.seams.spawn.clone(),
                adb,
                serial,
                unlimited,
                ffmpeg: Rc::new(find_ffmpeg),
            })
            .await
        })
    }

    fn close(&self) {
        for channel in self.channels.take().into_values() {
            channel.channel.close();
        }
        for wheel in self.wheels.take().into_values() {
            wheel.timer.clear();
        }
    }
}
