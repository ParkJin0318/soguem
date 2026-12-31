use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use bytes::{Buf, BytesMut};
use futures::StreamExt;
use futures::future::{Either, select};
use indexmap::IndexMap;
use jskit::regex::{RegexExt, js};
use jskit::rt::{self, Deferred, LocalFuture, Timer};
use jskit::{Error, Result, bail, json, num, re, text, value};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning, failure_reason, sys, user_tool_path};
use server_engine::which_executable;
use shared_base::t;
use shared_protocol::devices::screen::{SCREEN_TAG, ScreenInput, ScreenModifier, ScreenNotice, ScreenTouchPhase};
use shared_protocol::protocol::devices::{DeviceButton, DevicePlatform, DevicePower, DeviceView};
use soguem_tools::parse_json;

use crate::backend::{
    DeviceBackend, DeviceRecording, Point, RecordingResult, ScreenSink, ScreenStream, Size, SpawnHelper, SpawnOptions, SpawnedHelper, ToolScreenshot, held,
    make_temp_folder, move_file, read_lines, spawn_helper,
};
use crate::xcode::{XcodeEnvironment, find_xcode, xcode_developer_dirs};

const BOOT_TIMEOUT_SECONDS: f64 = 240.0;
const STREAM_FPS: i64 = 60;
const EDGE_BAND: f64 = 20.0;
const INSPECT_LINES: usize = 300;
const ACK_TIMEOUT_MS: u64 = 10_000;
const INPUT_WARMUP_MS: u64 = 1_000;
const RECORD_START_MS: u64 = 10_000;
const RECORD_FINISH_MS: u64 = 20_000;
const USUAL_SCALE: f64 = 3.0;

const SPECIAL_CODES: [&str; 14] =
    ["Enter", "Escape", "Backspace", "Tab", "Space", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Delete", "Home", "End", "PageUp", "PageDown"];

#[derive(Clone)]
pub struct IosSeams {
    pub runner: Rc<dyn ProcessRunning>,
    pub spawn: SpawnHelper,
    pub input_warmup: u64,
    pub baguette: Rc<dyn Fn() -> Option<String>>,
    pub xcode_dirs: Rc<dyn Fn() -> Vec<String>>,
}

impl IosSeams {
    pub fn new(runner: Rc<dyn ProcessRunning>) -> Self {
        IosSeams {
            runner,
            spawn: spawn_helper(),
            input_warmup: INPUT_WARMUP_MS,
            baguette: Rc::new(|| which_executable("baguette", &user_tool_path(None))),
            xcode_dirs: Rc::new(|| xcode_developer_dirs(None)),
        }
    }
}

#[derive(Clone, Copy)]
struct Geometry {
    width: f64,
    height: f64,
    scale: f64,
    pixel_width: f64,
}

struct InputWaiter {
    kind: String,
    timer: Timer,
    settle: Deferred<Result<()>>,
}

impl InputWaiter {
    fn answer(self, ok: bool, error: Option<&str>) {
        self.timer.clear();
        self.settle.resolve(if ok {
            Ok(())
        } else {
            Err(Error::msg(format!("baguette {}: {}", self.kind, error.map_or_else(|| t!("failed"), str::to_owned))))
        });
    }
}

struct InputSession {
    helper: Rc<dyn SpawnedHelper>,
    waiters: RefCell<VecDeque<InputWaiter>>,
    ready: Deferred<()>,
}

impl InputSession {
    fn new(helper: Rc<dyn SpawnedHelper>, warmup: u64) -> Rc<Self> {
        let session = Rc::new(InputSession { helper: helper.clone(), waiters: RefCell::default(), ready: rt::start(rt::sleep(warmup)) });
        let reader = session.clone();
        rt::spawn(read_lines(helper.stdout(), move |line| {
            let Some(ack) = json::parse(line) else { return };
            let waiter = reader.waiters.borrow_mut().pop_front();
            if let Some(waiter) = waiter {
                waiter.answer(ack["ok"] == true, ack["error"].as_str());
            }
        }));
        rt::spawn(read_lines(helper.stderr(), |_| {}));
        let left = session.clone();
        rt::spawn(async move {
            helper.exited().wait().await;
            for waiter in left.waiters.take() {
                waiter.answer(false, Some(&t!("baguette input ended")));
            }
        });
        session
    }

    async fn send(&self, envelope: Value) -> Result<()> {
        self.ready.wait().await;
        let kind = envelope["type"].as_str().unwrap_or_default().to_owned();
        let settle = Deferred::new();
        let (late, name) = (settle.clone(), kind.clone());
        let timer = rt::set_timeout(ACK_TIMEOUT_MS, move || {
            late.resolve(Err(Error::msg(t!("baguette didn't respond to {type}", r#type = name))));
        });
        self.waiters.borrow_mut().push_back(InputWaiter { kind, timer, settle: settle.clone() });
        self.helper.write(&format!("{}\n", json::stringify(&envelope)));
        settle.wait().await
    }

    fn close(&self) {
        self.helper.kill(None);
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SimulatorEntry {
    udid: String,
    name: String,
    state: String,
    is_available: Option<bool>,
    device_type_identifier: Option<String>,
}

#[derive(Deserialize)]
struct SimulatorList {
    devices: Option<IndexMap<String, Vec<SimulatorEntry>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceType {
    identifier: String,
    bundle_path: String,
}

#[derive(Deserialize)]
struct DeviceTypeList {
    devicetypes: Option<Vec<DeviceType>>,
}

fn read_json<T: DeserializeOwned>(text: &str) -> Result<T> {
    Ok(serde_json::from_value(parse_json(text)?)?)
}

fn seconds(timeout: f64) -> ProcessRunOptions {
    ProcessRunOptions { timeout: Some(timeout), ..Default::default() }
}

struct SimulatorScreen {
    closed: Rc<Cell<bool>>,
    helper: Rc<dyn SpawnedHelper>,
}

impl ScreenStream for SimulatorScreen {
    fn close(&self) {
        self.closed.set(true);
        self.helper.kill(Some("SIGINT"));
    }

    fn keyframe(&self) {
        self.helper.write(&format!("{}\n", json::stringify(&value!({ "cmd": "force_idr" }))));
    }
}

struct SimulatorRecording {
    helper: Rc<dyn SpawnedHelper>,
    directory: String,
    file: String,
    lines: Rc<RefCell<Vec<String>>>,
    stopping: Rc<Cell<bool>>,
    ended: Deferred<String>,
}

impl SimulatorRecording {
    async fn save(&self, output: &str) -> Result<RecordingResult> {
        self.helper.kill(Some("SIGINT"));
        if rt::within(RECORD_FINISH_MS, self.helper.exited().wait()).await.is_none() {
            self.helper.kill(None);
        }
        if !sys::stat(&self.file).is_ok_and(|stat| stat.len() > 0) {
            bail!("{}", text::trim(&t!("The recording file is empty. {lines}", lines = last_lines(&self.lines, 1))));
        }
        move_file(&self.file, output)?;
        Ok(RecordingResult { files: vec![output.to_owned()], note: None })
    }
}

impl DeviceRecording for SimulatorRecording {
    fn stop(self: Rc<Self>, output: &str) -> LocalFuture<Result<RecordingResult>> {
        self.stopping.set(true);
        let output = output.to_owned();
        held(async move {
            let saved = self.save(&output).await;
            sys::remove(&self.directory)?;
            saved
        })
    }

    fn ended(&self) -> Deferred<String> {
        self.ended.clone()
    }
}

fn last_lines(lines: &RefCell<Vec<String>>, count: usize) -> String {
    let lines = lines.borrow();
    lines[lines.len().saturating_sub(count)..].join(" / ")
}

type DeviceTypes = Deferred<Result<IndexMap<String, String>>>;

pub struct IosDevices {
    seams: IosSeams,
    geometries: RefCell<IndexMap<String, Geometry>>,
    inputs: RefCell<IndexMap<String, Rc<InputSession>>>,
    device_types: RefCell<Option<DeviceTypes>>,
    xcode: RefCell<Option<Deferred<Option<XcodeEnvironment>>>>,
    xcode_turn: Cell<u64>,
    xcode_found: RefCell<XcodeEnvironment>,
}

impl IosDevices {
    pub fn new(seams: IosSeams) -> Rc<Self> {
        Rc::new(IosDevices {
            seams,
            geometries: RefCell::default(),
            inputs: RefCell::default(),
            device_types: RefCell::default(),
            xcode: RefCell::default(),
            xcode_turn: Cell::default(),
            xcode_found: RefCell::default(),
        })
    }

    fn need_baguette(&self) -> Result<String> {
        match (self.seams.baguette)() {
            Some(path) => Ok(path),
            None => bail!("{}", t!("baguette is missing. Install it with brew install baguette.")),
        }
    }

    async fn send(self: &Rc<Self>, udid: &str, envelope: Value) -> Result<()> {
        self.input_session(udid)?.send(envelope).await
    }

    fn input_session(self: &Rc<Self>, udid: &str) -> Result<Rc<InputSession>> {
        if let Some(known) = self.inputs.borrow().get(udid) {
            return Ok(known.clone());
        }
        let command = [self.need_baguette()?, "input".to_owned(), "--udid".to_owned(), udid.to_owned()];
        let helper = (self.seams.spawn)(&command, SpawnOptions::default())?;
        let session = InputSession::new(helper.clone(), self.seams.input_warmup);
        self.inputs.borrow_mut().insert(udid.to_owned(), session.clone());
        let (devices, gone, udid) = (self.clone(), session.clone(), udid.to_owned());
        rt::spawn(async move {
            helper.exited().wait().await;
            let latest = devices.inputs.borrow().get(&udid).is_some_and(|known| Rc::ptr_eq(known, &gone));
            if latest {
                devices.inputs.borrow_mut().shift_remove(&udid);
            }
        });
        Ok(session)
    }

    fn find_xcode(self: &Rc<Self>) -> Deferred<Option<XcodeEnvironment>> {
        let turn = self.xcode_turn.get() + 1;
        self.xcode_turn.set(turn);
        let devices = self.clone();
        let found = rt::start(async move {
            let environment = find_xcode(&devices.seams.runner, Some(&*devices.seams.xcode_dirs)).await;
            if devices.xcode_turn.get() == turn {
                devices.xcode_found.replace(environment.clone().unwrap_or_default());
            }
            environment
        });
        self.xcode.replace(Some(found.clone()));
        found
    }

    async fn xcode_environment(self: &Rc<Self>) -> XcodeEnvironment {
        let known = self.xcode.borrow().clone();
        known.unwrap_or_else(|| self.find_xcode()).wait().await.unwrap_or_default()
    }

    async fn xcrun(self: &Rc<Self>, args: &[&str], timeout: f64) -> Result<ProcessResult> {
        let options = ProcessRunOptions { environment: Some(self.xcode_environment().await), ..seconds(timeout) };
        self.seams.runner.run("xcrun", args, options).await
    }

    async fn simctl(self: &Rc<Self>, args: &[&str]) -> Result<String> {
        let result = self.xcrun(&[&["simctl"], args].concat(), 60.0).await?;
        if result.exit_code != 0 {
            bail!("simctl {}: {}", args[0], failure_reason(&result));
        }
        Ok(result.stdout)
    }

    async fn geometry(self: &Rc<Self>, udid: &str) -> Result<Geometry> {
        if let Some(known) = self.geometries.borrow().get(udid) {
            return Ok(*known);
        }
        let Some(display) = parse_main_display(&self.simctl(&["io", udid, "enumerate"]).await?) else {
            bail!("{}", t!("Couldn't find the simulator's screen. Check that it's running."));
        };
        let scale = self.screen_scale(udid).await?;
        let geometry = Geometry { width: display.width / scale, height: display.height / scale, scale, pixel_width: display.width };
        self.geometries.borrow_mut().insert(udid.to_owned(), geometry);
        Ok(geometry)
    }

    fn device_types(self: &Rc<Self>) -> DeviceTypes {
        if let Some(known) = self.device_types.borrow().as_ref() {
            return known.clone();
        }
        let devices = self.clone();
        let types = rt::start(async move {
            let listed: DeviceTypeList = read_json(&devices.simctl(&["list", "devicetypes", "-j"]).await?)?;
            Ok(listed.devicetypes.unwrap_or_default().into_iter().map(|entry| (entry.identifier, entry.bundle_path)).collect())
        });
        self.device_types.replace(Some(types.clone()));
        types
    }

    async fn screen_scale(self: &Rc<Self>, udid: &str) -> Result<f64> {
        let listed: SimulatorList = read_json(&self.simctl(&["list", "devices", "-j"]).await?)?;
        let entry = listed.devices.unwrap_or_default().into_values().flatten().find(|entry| entry.udid == udid);
        let types = self.device_types();
        let Some(kind) = entry.and_then(|entry| entry.device_type_identifier) else { return Ok(USUAL_SCALE) };
        let Some(bundle) = types.wait().await?.get(&kind).cloned() else { return Ok(USUAL_SCALE) };
        let plist = sys::join(&[&bundle, "Contents", "Resources", "profile.plist"]);
        let result = self.seams.runner.run("plutil", &["-extract", "mainScreenScale", "raw", "-o", "-", &plist], seconds(15.0)).await?;
        let scale = num::parse(text::trim(&result.stdout));
        Ok(if result.exit_code == 0 && scale.is_finite() && scale > 0.0 { scale } else { USUAL_SCALE })
    }

    async fn show(self: &Rc<Self>, udid: &str, size: Size, sink: Rc<dyn ScreenSink>) -> Result<Rc<dyn ScreenStream>> {
        let baguette = self.need_baguette()?;
        let geometry = self.geometry(udid).await?;
        let divisor = num::round(geometry.pixel_width / size.width.max(1.0)).max(1.0);
        let (fps, divisor) = (STREAM_FPS.to_string(), num::to_string(divisor));
        let command = [&baguette, "stream", "--udid", udid, "--format", "avcc", "--fps", &fps, "--scale", &divisor].map(str::to_owned);
        let helper = (self.seams.spawn)(&command, SpawnOptions::default())?;
        self.input_session(udid)?;
        sink.notice(ScreenNotice::Screen { width: num::round(geometry.width) as i64, height: num::round(geometry.height) as i64 });
        let errors = Rc::new(RefCell::new(Vec::new()));
        let told = errors.clone();
        rt::spawn(read_lines(helper.stderr(), move |line| {
            let (line, mut errors) = (text::trim(line), told.borrow_mut());
            if !line.is_empty() {
                errors.push(line.to_owned());
            }
            if errors.len() > 20 {
                errors.remove(0);
            }
        }));
        let closed = Rc::new(Cell::new(false));
        let (quiet, mut output, exited) = (closed.clone(), helper.stdout(), helper.exited());
        rt::spawn(async move {
            let mut pending = BytesMut::new();
            while let Some(chunk) = output.next().await {
                pending.extend_from_slice(&chunk);
                while let Some(head) = pending.first_chunk::<4>() {
                    let length = u32::from_be_bytes(*head) as usize;
                    if pending.len() - 4 < length {
                        break;
                    }
                    pending.advance(4);
                    let frame = pending.split_to(length).freeze();
                    if let Some(tag) = frame.first() {
                        let droppable = *tag == SCREEN_TAG.jpeg;
                        sink.frame(frame, droppable);
                    }
                }
            }
            let code = exited.wait().await;
            if quiet.get() {
                return;
            }
            let ended = (code != 0).then(|| t!("baguette stream ended ({code}). {errors}", code = code, errors = last_lines(&errors, 3)));
            sink.end(ended.as_deref());
        });
        Ok(Rc::new(SimulatorScreen { closed, helper }))
    }

    async fn receive(self: &Rc<Self>, udid: &str, input: ScreenInput) -> Result<()> {
        let Geometry { width, height, .. } = self.geometry(udid).await?;
        match input {
            ScreenInput::Touch { phase, x, y } => {
                let (x, y) = (x.0 * width, y.0 * height);
                let kind = format!("touch1-{}", phase.as_str());
                let mut envelope = value!({ "type": kind, "x": x, "y": y, "width": width, "height": height });
                if phase == ScreenTouchPhase::Down {
                    if y >= height - EDGE_BAND {
                        envelope["edge"] = value!("bottom");
                    } else if y <= EDGE_BAND {
                        envelope["edge"] = value!("top");
                    }
                }
                self.send(udid, envelope).await
            }
            ScreenInput::Scroll { dx, dy, .. } => self.send(udid, value!({ "type": "scroll", "deltaX": -dx.0 * width, "deltaY": -dy.0 * height })).await,
            ScreenInput::Key { key, code, modifiers } => {
                let command = modifiers.contains(&ScreenModifier::Command) || modifiers.contains(&ScreenModifier::Control);
                if !command && text::len(&key) == 1 && typeable(&key) {
                    return self.send(udid, value!({ "type": "type", "text": key })).await;
                }
                let code = if code.is_empty() { key } else { code };
                if !SPECIAL_CODES.contains(&code.as_str()) && !js(r"^(Key[A-Z]|Digit\d)$", "").test(&code) {
                    return Ok(());
                }
                self.send(udid, value!({ "type": "key", "code": code, "modifiers": modifiers })).await
            }
            ScreenInput::Text { text } => self.type_or_paste(udid, &text).await,
            ScreenInput::Button { button } => self.push(udid, button).await,
        }
    }

    async fn type_or_paste(self: &Rc<Self>, udid: &str, text: &str) -> Result<()> {
        let kind = if typeable(text) { "type" } else { "paste" };
        self.send(udid, value!({ "type": kind, "text": text })).await
    }

    async fn push(self: &Rc<Self>, udid: &str, button: DeviceButton) -> Result<()> {
        if button == DeviceButton::Back {
            bail!("{}", t!("The iOS simulator has no {button} button", button = button.as_str()));
        }
        self.send(udid, value!({ "type": "button", "button": button.as_str() })).await
    }

    async fn devices(self: &Rc<Self>) -> Result<Vec<DeviceView>> {
        let listed: SimulatorList = read_json(&self.simctl(&["list", "devices", "available", "-j"]).await?)?;
        let runtime = js(r"SimRuntime\.iOS-(\d+)-(\d+)", "");
        let mut devices = Vec::new();
        for (name, entries) in listed.devices.unwrap_or_default() {
            let Some(version) = runtime.captures(&name).ok().flatten() else { continue };
            devices.extend(entries.into_iter().filter(|entry| entry.is_available != Some(false)).map(|entry| DeviceView {
                id: entry.udid,
                platform: DevicePlatform::Ios,
                name: entry.name,
                detail: Some(format!("iOS {}.{}", &version[1], &version[2])),
                power: match entry.state.as_str() {
                    "Booted" => DevicePower::Booted,
                    "Booting" => DevicePower::Booting,
                    _ => DevicePower::Shutdown,
                },
                reason: None,
                physical: None,
            }));
        }
        Ok(devices)
    }

    async fn start_up(self: &Rc<Self>, udid: &str) -> Result<()> {
        let booted = self.xcrun(&["simctl", "boot", udid], 60.0).await?;
        if booted.exit_code != 0 && !js("current state: Booted", "i").test(&booted.stderr) {
            bail!("{}", t!("Couldn't boot the simulator: {booted}", booted = failure_reason(&booted)));
        }
        let status = self.xcrun(&["simctl", "bootstatus", udid, "-b"], BOOT_TIMEOUT_SECONDS).await?;
        if status.exit_code != 0 {
            bail!("{}", t!("The simulator didn't finish booting: {status}", status = failure_reason(&status)));
        }
        Ok(())
    }

    async fn shut_down(self: &Rc<Self>, udid: &str) -> Result<()> {
        let result = self.xcrun(&["simctl", "shutdown", udid], 60.0).await?;
        if result.exit_code != 0 && !js("current state: Shutdown", "i").test(&result.stderr) {
            bail!("{}", t!("Couldn't shut down the simulator: {result}", result = failure_reason(&result)));
        }
        Ok(())
    }

    async fn shoot(self: &Rc<Self>, udid: &str) -> Result<ToolScreenshot> {
        let baguette = self.need_baguette()?;
        let geometry = self.geometry(udid).await?;
        let scale = num::to_string(num::round(geometry.scale).max(1.0));
        let png = in_temp_folder("soguem-device-", async |directory| {
            let output = sys::join(&[directory, "screen.png"]);
            let args = ["screenshot", "--udid", udid, "--scale", &scale, "--format", "png", "--output", &output];
            taken(&self.seams.runner.run(&baguette, &args, seconds(30.0)).await?, &output)
        });
        Ok(ToolScreenshot { png: png.await?, width: num::round(geometry.width) as i64, height: num::round(geometry.height) as i64 })
    }

    async fn full_size(self: &Rc<Self>, udid: &str) -> Result<Vec<u8>> {
        let png = in_temp_folder("soguem-device-", async |directory| {
            let output = sys::join(&[directory, "screen.png"]);
            taken(&self.xcrun(&["simctl", "io", udid, "screenshot", "--type=png", &output], 30.0).await?, &output)
        });
        png.await
    }

    async fn start_recording(self: &Rc<Self>, udid: &str) -> Result<Rc<dyn DeviceRecording>> {
        let directory = make_temp_folder("soguem-record-")?;
        let file = sys::join(&[&directory, "recording.mp4"]);
        let xcode = self.xcode_environment().await;
        let command = ["xcrun", "simctl", "io", udid, "recordVideo", "--codec=h264", "--force", &file].map(str::to_owned);
        let env = (!xcode.is_empty()).then(|| process_environment().into_iter().chain(xcode).collect());
        let helper = (self.seams.spawn)(&command, SpawnOptions { env, ..Default::default() })?;
        let (lines, started) = (Rc::new(RefCell::new(Vec::new())), Deferred::new());
        for output in [helper.stdout(), helper.stderr()] {
            let (lines, started, told) = (lines.clone(), started.clone(), js("Recording started", "i"));
            rt::spawn(read_lines(output, move |line| {
                if !text::trim(line).is_empty() {
                    lines.borrow_mut().push(text::trim(line).to_owned());
                }
                if told.test(line) {
                    started.resolve(());
                }
            }));
        }
        let exited = helper.exited();
        let first = select(Box::pin(started.wait()), Box::pin(exited.wait()));
        if !matches!(rt::within(RECORD_START_MS, first).await, Some(Either::Left(_))) {
            helper.kill(None);
            sys::remove(&directory)?;
            let reason = Some(last_lines(&lines, 2)).filter(|reason| !reason.is_empty());
            let reason = reason.unwrap_or_else(|| t!("simctl didn't respond"));
            bail!("{}", t!("Couldn't start recording: {reason}", reason = reason));
        }
        let (stopping, ended) = (Rc::new(Cell::new(false)), Deferred::new());
        let (asked, over, told) = (stopping.clone(), ended.clone(), lines.clone());
        rt::spawn(async move {
            let code = exited.wait().await;
            if !asked.get() {
                let reason = t!("The simulator recording ended ({code}). {lines}", code = code, lines = last_lines(&told, 1));
                over.resolve(text::trim(&reason).to_owned());
            }
        });
        Ok(Rc::new(SimulatorRecording { helper, directory, file, lines, stopping, ended }))
    }
}

impl DeviceBackend for IosDevices {
    fn platform(&self) -> DevicePlatform {
        DevicePlatform::Ios
    }

    fn scheme(&self) -> &str {
        "ios"
    }

    fn unavailable(self: Rc<Self>) -> LocalFuture<Result<Option<String>>> {
        rt::boxed(async move {
            Ok(if self.find_xcode().wait().await.is_none() {
                Some(t!("Couldn't find Xcode's simctl. Install Xcode and select it with xcode-select."))
            } else if (self.seams.baguette)().is_none() {
                Some(t!("baguette is missing, so the iOS simulator screen can't be shown. Install it from the setup status in Settings."))
            } else {
                None
            })
        })
    }

    fn environment(&self) -> IndexMap<String, String> {
        self.xcode_found.borrow().clone()
    }

    fn list(self: Rc<Self>) -> LocalFuture<Result<Vec<DeviceView>>> {
        rt::boxed(async move { self.devices().await })
    }

    fn boot(self: Rc<Self>, udid: &str) -> LocalFuture<Result<()>> {
        let udid = udid.to_owned();
        rt::boxed(async move { self.start_up(&udid).await })
    }

    fn shutdown(self: Rc<Self>, udid: &str) -> LocalFuture<Result<()>> {
        let session = self.inputs.borrow_mut().shift_remove(udid);
        if let Some(session) = session {
            session.close();
        }
        self.geometries.borrow_mut().shift_remove(udid);
        let udid = udid.to_owned();
        rt::boxed(async move { self.shut_down(&udid).await })
    }

    fn buttons(&self) -> Vec<DeviceButton> {
        use DeviceButton::{AppSwitcher, Home, Lock, VolumeDown, VolumeUp};
        vec![Home, AppSwitcher, Lock, VolumeUp, VolumeDown]
    }

    fn screen(self: Rc<Self>, udid: &str, size: Size, sink: Rc<dyn ScreenSink>) -> LocalFuture<Result<Rc<dyn ScreenStream>>> {
        let udid = udid.to_owned();
        rt::boxed(async move { self.show(&udid, size, sink).await })
    }

    fn input(self: Rc<Self>, udid: &str, input: ScreenInput) -> LocalFuture<Result<()>> {
        let udid = udid.to_owned();
        rt::boxed(async move { self.receive(&udid, input).await })
    }

    fn screenshot(self: Rc<Self>, udid: &str) -> LocalFuture<Result<ToolScreenshot>> {
        let udid = udid.to_owned();
        rt::boxed(async move { self.shoot(&udid).await })
    }

    fn tap(self: Rc<Self>, udid: &str, x: f64, y: f64) -> LocalFuture<Result<()>> {
        let udid = udid.to_owned();
        rt::boxed(async move {
            let Geometry { width, height, .. } = self.geometry(&udid).await?;
            self.send(&udid, value!({ "type": "tap", "x": x, "y": y, "width": width, "height": height })).await
        })
    }

    fn swipe(self: Rc<Self>, udid: &str, from: Point, to: Point, duration_ms: f64) -> LocalFuture<Result<()>> {
        let udid = udid.to_owned();
        rt::boxed(async move {
            let Geometry { width, height, .. } = self.geometry(&udid).await?;
            let envelope = value!({
                "type": "swipe", "startX": from.x, "startY": from.y, "endX": to.x, "endY": to.y, "width": width, "height": height,
                "duration": duration_ms / 1000.0,
            });
            self.send(&udid, envelope).await
        })
    }

    fn type_text(self: Rc<Self>, udid: &str, text: &str) -> LocalFuture<Result<()>> {
        let (udid, text) = (udid.to_owned(), text.to_owned());
        rt::boxed(async move { self.type_or_paste(&udid, &text).await })
    }

    fn press(self: Rc<Self>, udid: &str, button: DeviceButton) -> LocalFuture<Result<()>> {
        let udid = udid.to_owned();
        rt::boxed(async move { self.push(&udid, button).await })
    }

    fn inspect(self: Rc<Self>, udid: &str) -> LocalFuture<Result<String>> {
        let udid = udid.to_owned();
        rt::boxed(async move {
            let result = self.seams.runner.run(&self.need_baguette()?, &["describe-ui", "--udid", &udid], seconds(60.0)).await?;
            if result.exit_code != 0 {
                bail!("{}", t!("Couldn't read the screen's elements: {result}", result = failure_reason(&result)));
            }
            Ok(describe_accessibility(&parse_json(&result.stdout)?))
        })
    }

    fn open_url(self: Rc<Self>, udid: &str, url: &str) -> LocalFuture<Result<()>> {
        let (udid, url) = (udid.to_owned(), url.to_owned());
        rt::boxed(async move { self.simctl(&["openurl", &udid, &url]).await.map(drop) })
    }

    fn launch(self: Rc<Self>, udid: &str, app: &str) -> LocalFuture<Result<()>> {
        let (udid, app) = (udid.to_owned(), app.to_owned());
        rt::boxed(async move { self.simctl(&["launch", &udid, &app]).await.map(drop) })
    }

    fn capture(self: Rc<Self>, udid: &str) -> LocalFuture<Result<Vec<u8>>> {
        let udid = udid.to_owned();
        rt::boxed(async move { self.full_size(&udid).await })
    }

    fn record(self: Rc<Self>, udid: &str) -> LocalFuture<Result<Rc<dyn DeviceRecording>>> {
        let udid = udid.to_owned();
        rt::boxed(async move { self.start_recording(&udid).await })
    }

    fn close(&self) {
        for session in self.inputs.take().into_values() {
            session.close();
        }
    }
}

async fn in_temp_folder<T>(prefix: &str, work: impl AsyncFnOnce(&str) -> Result<T>) -> Result<T> {
    let directory = make_temp_folder(prefix)?;
    let done = work(&directory).await;
    sys::remove(&directory)?;
    done
}

fn taken(result: &ProcessResult, output: &str) -> Result<Vec<u8>> {
    if result.exit_code != 0 || !sys::exists(output) {
        bail!("{}", t!("Couldn't take a screenshot: {result}", result = failure_reason(result)));
    }
    sys::read_bytes(output)
}

fn process_environment() -> IndexMap<String, String> {
    std::env::vars_os().filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?))).collect()
}

fn typeable(text: &str) -> bool {
    text.chars().all(|char| (' '..='~').contains(&char))
}

pub fn parse_main_display(text: &str) -> Option<Size> {
    let (main, width, height) = (js(r"Display class:\s*0\b", ""), js(r"Default width:\s*(\d+)", ""), js(r"Default height:\s*(\d+)", ""));
    let mut starts = vec![0];
    starts.extend(re!(r"\n(?=Port:)").find_iter(text).map_while(std::result::Result::ok).map(|found| found.end()));
    starts.iter().enumerate().find_map(|(index, start)| {
        let end = starts.get(index + 1).map_or(text.len(), |next| next - 1);
        let block = &text[*start..end];
        if !main.test(block) {
            return None;
        }
        Some(Size { width: num::parse(&width.group(block, 1)?), height: num::parse(&height.group(block, 1)?) })
    })
}

fn whole(value: f64) -> String {
    num::to_string(num::round(value))
}

fn describe_node(node: &Value) -> Option<String> {
    let frame = node["frame"].as_object()?;
    if node["hidden"] == true {
        return None;
    }
    let labels = ["label", "value", "title"].into_iter().filter_map(|name| node[name].as_str());
    let labels: Vec<String> = labels.filter(|label| !text::trim(label).is_empty()).map(json::stringify).collect();
    let id = node["identifier"].as_str().filter(|id| !id.is_empty());
    if labels.is_empty() && id.is_none() {
        return None;
    }
    let [x, y, width, height] = ["x", "y", "width", "height"].map(|side| frame.get(side).and_then(Value::as_f64).unwrap_or(f64::NAN));
    let role = node["role"].as_str().unwrap_or("element");
    let role = role.strip_prefix("AX").unwrap_or(role);
    let id = id.map(|id| format!(" id={id}")).unwrap_or_default();
    let disabled = if node["enabled"] == false { " (disabled)" } else { "" };
    let center = format!("({}, {})", whole(x + width / 2.0), whole(y + height / 2.0));
    let frame = format!("{},{} {}×{}", whole(x), whole(y), whole(width), whole(height));
    Some(format!("- {role} {}{id}{disabled} center={center} frame={frame}", labels.join(" ")))
}

fn describe_children(node: &Value, lines: &mut Vec<String>) {
    for child in node["children"].as_array().into_iter().flatten() {
        if lines.len() >= INSPECT_LINES {
            return;
        }
        lines.extend(describe_node(child));
        describe_children(child, lines);
    }
}

pub fn describe_accessibility(root: &Value) -> String {
    let mut lines = Vec::new();
    describe_children(root, &mut lines);
    if lines.is_empty() {
        return "No accessible elements are on screen.".to_owned();
    }
    if lines.len() >= INSPECT_LINES {
        lines.push(format!("…(first {INSPECT_LINES} elements)"));
    }
    lines.join("\n")
}
