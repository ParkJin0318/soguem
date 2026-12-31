use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::StreamExt;
use futures::future::join_all;
use indexmap::IndexMap;
use jskit::regex::{RegexExt, js};
use jskit::rt::{self, Deferred, LocalFuture, Timer, Unsubscribe};
use jskit::{Error, Result, bail, num, text, time};
use server_data::{ProcessRunOptions, ProcessRunning, failure_reason, sys};
use shared_base::{shell_quote, t};
use shared_protocol::devices::screen::{ScreenInput, ScreenModifier, ScreenTouchPhase};
use shared_protocol::protocol::devices::{DeviceButton, DevicePlatform, DevicePower, DeviceView};

use crate::adb::{
    AdbDeviceLine, AdbShell, DISPLAY_COMMAND, DisplayGeometry, adb_hierarchy, adb_screencap, launch_command, open_url_command, parse_adb_devices,
    parse_display_info, parse_getprop, png_size, unlimited_screenrecord,
};
use crate::adb_record::{AdbRecordSeams, find_ffmpeg, start_adb_recording};
use crate::adb_screen::{AdbScreenOptions, AdbScreenTiming, open_adb_screen};
use crate::android::describe_hierarchy;
use crate::backend::{
    DeviceBackend, DeviceRecording, Point, ScreenSink, ScreenStream, Size, SpawnHelper, SpawnOptions, SpawnedHelper, ToolScreenshot, make_temp_folder,
    spawn_helper, tool_divisor,
};

const GEOMETRY_MS: i64 = 2_000;
const WHEEL_RELEASE_MS: u64 = 150;
const TAP_SLOP: f64 = 16.0;
const LONG_PRESS_MS: i64 = 450;
const TRACK_DEBOUNCE_MS: u64 = 300;
const TRACK_RETRY_MS: u64 = 5_000;

fn keycode(button: DeviceButton) -> i64 {
    match button {
        DeviceButton::Home => 3,
        DeviceButton::Back => 4,
        DeviceButton::AppSwitcher => 187,
        DeviceButton::Lock => 26,
        DeviceButton::VolumeUp => 24,
        DeviceButton::VolumeDown => 25,
    }
}

fn special_keycode(key: &str) -> Option<i64> {
    Some(match key {
        "Enter" => 66,
        "Backspace" => 67,
        "Tab" => 61,
        "Escape" => 111,
        "ArrowUp" => 19,
        "ArrowDown" => 20,
        "ArrowLeft" => 21,
        "ArrowRight" => 22,
        "Delete" => 112,
        "Home" => 122,
        "End" => 123,
        "PageUp" => 92,
        "PageDown" => 93,
        _ => return None,
    })
}

pub fn blocked_reason(state: &str) -> Option<String> {
    Some(match state {
        "device" => return None,
        "unauthorized" => t!("USB debugging isn't allowed. Allow this Mac in the prompt on the device."),
        "offline" => t!("Disconnected. Plug the cable back in or turn wireless debugging on again."),
        "authorizing" | "connecting" => t!("Checking the connection. Choose it again in a moment."),
        "no permissions" => t!("adb doesn't have permission to access this device."),
        "recovery" | "rescue" | "sideload" | "bootloader" => {
            t!("The device is in {state} mode. Restart it normally.", state = state)
        }
        _ => t!("adb sees this device as \"{state}\".", state = state),
    })
}

fn wireless(serial: &str) -> bool {
    js(r":\d+$", "").test(serial) || serial.contains("._adb-tls-connect.")
}

pub fn physical_view(line: &AdbDeviceLine, props: Option<&IndexMap<String, String>>) -> DeviceView {
    let reason = blocked_reason(&line.state);
    let prop = |name: &str| props?.get(name).map(|value| text::trim(value).to_owned()).filter(|value| !value.is_empty());
    let name = prop("ro.product.marketname")
        .or_else(|| prop("ro.product.vendor.marketname"))
        .or_else(|| prop("ro.product.model"))
        .or_else(|| line.props.get("model").map(|model| model.replace('_', " ")))
        .unwrap_or_else(|| line.serial.clone());
    let mut detail = if wireless(&line.serial) { t!("Wireless device") } else { t!("Physical device") };
    if let Some(release) = prop("ro.build.version.release") {
        detail.push_str(&format!(" · Android {release}"));
    }
    DeviceView {
        id: line.serial.clone(),
        platform: DevicePlatform::Android,
        name,
        detail: Some(detail),
        power: if reason.is_none() { DevicePower::Booted } else { DevicePower::Blocked },
        reason,
        physical: Some(true),
    }
}

pub fn input_text_argument(text: &str) -> String {
    shell_quote(&text.replace(' ', "%s"))
}

fn typeable(text: &str) -> bool {
    text.chars().all(|char| char == '\n' || (' '..='~').contains(&char))
}

pub type ResizePng = Rc<dyn Fn(Vec<u8>, i64, i64) -> LocalFuture<Result<Vec<u8>>>>;

#[derive(Clone)]
pub struct AndroidPhysicalSeams {
    pub runner: Rc<dyn ProcessRunning>,
    pub spawn: SpawnHelper,
    pub adb: Rc<dyn Fn() -> Option<String>>,
    pub resize: ResizePng,
    pub ffmpeg: Rc<dyn Fn() -> Option<String>>,
}

impl AndroidPhysicalSeams {
    pub fn new(runner: Rc<dyn ProcessRunning>, adb: Rc<dyn Fn() -> Option<String>>) -> Self {
        let sips = runner.clone();
        AndroidPhysicalSeams {
            runner,
            spawn: spawn_helper(),
            adb,
            resize: Rc::new(move |png, width, height| rt::boxed(sips_resize(sips.clone(), png, width, height))),
            ffmpeg: Rc::new(find_ffmpeg),
        }
    }
}

#[derive(Clone, Copy)]
struct Geometry {
    at: i64,
    value: DisplayGeometry,
}

#[derive(Clone, Copy)]
struct Gesture {
    x: f64,
    y: f64,
    at: i64,
}

#[derive(Clone)]
struct Wheel {
    x: f64,
    y: f64,
    dx: f64,
    dy: f64,
    at: i64,
    timer: Timer,
}

struct Phone {
    shell: Rc<AdbShell>,
    props: RefCell<Option<IndexMap<String, String>>>,
    motion: RefCell<Option<Deferred<bool>>>,
    unlimited: RefCell<Option<Deferred<bool>>>,
    geometry: Cell<Option<Geometry>>,
    gesture: Cell<Option<Gesture>>,
    wheel: RefCell<Option<Wheel>>,
}

impl Phone {
    fn asks(&self, slot: &RefCell<Option<Deferred<bool>>>, command: &str, reads: fn(&str) -> bool) -> Deferred<bool> {
        if let Some(known) = slot.borrow().as_ref() {
            return known.clone();
        }
        let answer = self.shell.run(command, None);
        let asked = rt::start(async move { answer.await.is_ok_and(|answer| reads(&answer.output)) });
        slot.replace(Some(asked.clone()));
        asked
    }

    fn motion(&self) -> Deferred<bool> {
        self.asks(&self.motion, "input", |output| output.contains("motionevent"))
    }

    fn unlimited(&self) -> Deferred<bool> {
        self.asks(&self.unlimited, "screenrecord --help", unlimited_screenrecord)
    }
}

struct Tracking {
    adb: Rc<dyn Fn() -> Option<String>>,
    spawn: SpawnHelper,
    changed: Rc<dyn Fn()>,
    stopped: Cell<bool>,
    helper: RefCell<Option<Rc<dyn SpawnedHelper>>>,
    debounce: RefCell<Option<Timer>>,
    retry: RefCell<Option<Timer>>,
}

impl Tracking {
    fn start(self: &Rc<Self>) {
        let Some(adb) = (self.adb)().filter(|_| !self.stopped.get()) else { return };
        let Ok(current) = (self.spawn)(&[adb, "track-devices".to_owned()], SpawnOptions::default()) else {
            self.start_later();
            return;
        };
        self.helper.replace(Some(current.clone()));
        let (tracking, mut output) = (self.clone(), current.stdout());
        rt::spawn(async move {
            while output.next().await.is_some() {
                let changed = tracking.changed.clone();
                let next = rt::set_timeout(TRACK_DEBOUNCE_MS, move || changed());
                if let Some(earlier) = tracking.debounce.replace(Some(next)) {
                    earlier.clear();
                }
            }
        });
        let tracking = self.clone();
        rt::spawn(async move {
            current.exited().wait().await;
            let latest = tracking.helper.borrow().as_ref().is_some_and(|helper| Rc::ptr_eq(helper, &current));
            if !tracking.stopped.get() && latest {
                tracking.start_later();
            }
        });
    }

    fn start_later(self: &Rc<Self>) {
        let tracking = self.clone();
        self.retry.replace(Some(rt::set_timeout(TRACK_RETRY_MS, move || tracking.start())));
    }

    fn stop(&self) {
        self.stopped.set(true);
        for timer in [self.debounce.take(), self.retry.take()].into_iter().flatten() {
            timer.clear();
        }
        if let Some(helper) = self.helper.borrow().as_ref() {
            helper.kill(None);
        }
    }
}

fn whole(value: f64) -> String {
    num::to_string(num::round(value))
}

fn seconds(timeout: f64) -> ProcessRunOptions {
    ProcessRunOptions { timeout: Some(timeout), ..Default::default() }
}

fn patience(ms: f64) -> Option<u64> {
    Some((ms + 15_000.0) as u64)
}

pub struct AndroidPhysical {
    seams: AndroidPhysicalSeams,
    phones: RefCell<IndexMap<String, Rc<Phone>>>,
}

impl AndroidPhysical {
    pub fn new(seams: AndroidPhysicalSeams) -> Rc<Self> {
        Rc::new(AndroidPhysical { seams, phones: RefCell::default() })
    }

    pub fn unlimited(&self, serial: &str) -> LocalFuture<bool> {
        let asked = self.phone(serial).unlimited();
        rt::boxed(async move { asked.wait().await })
    }

    fn need(&self) -> Result<String> {
        match (self.seams.adb)() {
            Some(adb) => Ok(adb),
            None => bail!("{}", t!("Couldn't find adb.")),
        }
    }

    fn phone(&self, serial: &str) -> Rc<Phone> {
        if let Some(phone) = self.phones.borrow().get(serial) {
            return phone.clone();
        }
        let (adb, name) = (self.seams.adb.clone(), serial.to_owned());
        let command = move || match adb() {
            Some(adb) => Ok(vec![adb, "-s".to_owned(), name.clone(), "shell".to_owned()]),
            None => bail!("{}", t!("Couldn't find adb.")),
        };
        let phone = Rc::new(Phone {
            shell: AdbShell::new(self.seams.spawn.clone(), Rc::new(command)),
            props: RefCell::default(),
            motion: RefCell::default(),
            unlimited: RefCell::default(),
            geometry: Cell::default(),
            gesture: Cell::default(),
            wheel: RefCell::default(),
        });
        self.phones.borrow_mut().insert(serial.to_owned(), phone.clone());
        phone
    }

    fn forget(&self, serial: &str) {
        let Some(phone) = self.phones.borrow().get(serial).cloned() else { return };
        phone.shell.close();
        if let Some(wheel) = phone.wheel.borrow().as_ref() {
            wheel.timer.clear();
        }
        self.phones.borrow_mut().shift_remove(serial);
    }

    fn known(&self) -> Vec<String> {
        self.phones.borrow().keys().cloned().collect()
    }

    async fn props(&self, serial: &str) -> Result<IndexMap<String, String>> {
        let phone = self.phone(serial);
        if let Some(props) = phone.props.borrow().as_ref() {
            return Ok(props.clone());
        }
        let result = self.seams.runner.run(&self.need()?, &["-s", serial, "shell", "getprop"], seconds(15.0)).await?;
        if result.exit_code != 0 {
            bail!("getprop: {}", failure_reason(&result));
        }
        let props = parse_getprop(&result.stdout);
        phone.props.replace(Some(props.clone()));
        Ok(props)
    }

    async fn geometry(&self, serial: &str, fresh: bool) -> Result<DisplayGeometry> {
        let phone = self.phone(serial);
        if let Some(known) = phone.geometry.get().filter(|known| !fresh && time::now_ms() - known.at < GEOMETRY_MS) {
            return Ok(known.value);
        }
        let output = phone.shell.run(DISPLAY_COMMAND, None).await?.output;
        let Some(value) = parse_display_info(&output) else {
            let output = text::slice(text::trim(&output), 0, 200);
            bail!("{}", t!("Couldn't read the device's screen size: {output}", output = output));
        };
        phone.geometry.set(Some(Geometry { at: time::now_ms(), value }));
        Ok(value)
    }

    async fn divisor(&self, serial: &str) -> Result<f64> {
        let geometry = self.geometry(serial, false).await?;
        Ok(tool_divisor(geometry.width, geometry.height, None))
    }

    async fn check(&self, serial: &str, command: &str, timeout_ms: Option<u64>) -> Result<()> {
        self.phone(serial).shell.check(command, timeout_ms).await.map(drop)
    }

    async fn touch(&self, serial: &str, phase: ScreenTouchPhase, x: f64, y: f64) -> Result<()> {
        let geometry = self.geometry(serial, false).await?;
        let px = num::round((x * geometry.width).min(geometry.width - 1.0));
        let py = num::round((y * geometry.height).min(geometry.height - 1.0));
        let phone = self.phone(serial);
        if phone.motion().wait().await {
            let phase = phase.as_str().to_uppercase();
            let command = format!("input motionevent {phase} {} {}", num::to_string(px), num::to_string(py));
            return phone.shell.check(&command, None).await.map(drop);
        }
        match phase {
            ScreenTouchPhase::Down => phone.gesture.set(Some(Gesture { x: px, y: py, at: time::now_ms() })),
            ScreenTouchPhase::Move => {}
            ScreenTouchPhase::Up => {
                let Some(gesture) = phone.gesture.take() else { return Ok(()) };
                let held = time::now_ms() - gesture.at;
                let still = (px - gesture.x).abs() <= TAP_SLOP && (py - gesture.y).abs() <= TAP_SLOP;
                let from = format!("{} {}", num::to_string(gesture.x), num::to_string(gesture.y));
                if still && held < LONG_PRESS_MS {
                    return phone.shell.check(&format!("input tap {from}"), None).await.map(drop);
                }
                let to = if still { from.clone() } else { format!("{} {}", num::to_string(px), num::to_string(py)) };
                let command = format!("input swipe {from} {to} {}", held.max(100));
                phone.shell.check(&command, patience(held as f64)).await?;
            }
        }
        Ok(())
    }

    async fn wheel(&self, serial: &str, at: Point, by: Point) -> Result<()> {
        let geometry = self.geometry(serial, false).await?;
        let phone = self.phone(serial);
        let current = phone.wheel.take();
        if let Some(current) = &current {
            current.timer.clear();
        }
        let turned = phone.clone();
        let timer = rt::set_timeout(WHEEL_RELEASE_MS, move || {
            let Some(wheel) = turned.wheel.take() else { return };
            let clamp = |value: f64, limit: f64| whole(value.max(0.0).min(limit - 1.0));
            let duration = (time::now_ms() - wheel.at).clamp(100, 600);
            let command = format!(
                "input swipe {} {} {} {} {duration}",
                clamp(wheel.x, geometry.width),
                clamp(wheel.y, geometry.height),
                clamp(wheel.x - wheel.dx, geometry.width),
                clamp(wheel.y - wheel.dy, geometry.height),
            );
            let ran = turned.shell.run(&command, patience(duration as f64));
            rt::spawn(async move {
                let _ = ran.await;
            });
        });
        let (dx, dy) = (by.x * geometry.width, by.y * geometry.height);
        phone.wheel.replace(Some(match current {
            Some(wheel) => Wheel { dx: wheel.dx + dx, dy: wheel.dy + dy, timer, ..wheel },
            None => Wheel { x: at.x * geometry.width, y: at.y * geometry.height, dx, dy, at: time::now_ms(), timer },
        }));
        Ok(())
    }

    async fn type_lines(&self, serial: &str, text: &str) -> Result<()> {
        if !typeable(text) {
            bail!(
                "{}",
                t!(
                    "On a physical Android device, adb input text can only type letters, digits and symbols (ASCII). Type characters like Korean on the device itself."
                )
            );
        }
        let shell = self.phone(serial).shell.clone();
        for (index, line) in text.split('\n').enumerate() {
            if index > 0 {
                shell.check("input keyevent 66", None).await?;
            }
            if !line.is_empty() {
                shell.check(&format!("input text {}", input_text_argument(line)), None).await?;
            }
        }
        Ok(())
    }

    async fn push(&self, serial: &str, button: DeviceButton) -> Result<()> {
        self.check(serial, &format!("input keyevent {}", keycode(button)), None).await
    }

    async fn receive(&self, serial: &str, input: ScreenInput) -> Result<()> {
        match input {
            ScreenInput::Touch { phase, x, y } => self.touch(serial, phase, x.0, y.0).await,
            ScreenInput::Scroll { x, y, dx, dy } => self.wheel(serial, Point { x: x.0, y: y.0 }, Point { x: dx.0, y: dy.0 }).await,
            ScreenInput::Key { modifiers, .. } if modifiers.iter().any(|modifier| *modifier != ScreenModifier::Shift) => Ok(()),
            ScreenInput::Key { key, code, .. } => match special_keycode(&code).or_else(|| special_keycode(&key)) {
                Some(code) => self.check(serial, &format!("input keyevent {code}"), None).await,
                None if text::len(&key) == 1 && typeable(&key) => self.type_lines(serial, &key).await,
                None => Ok(()),
            },
            ScreenInput::Text { text } => self.type_lines(serial, &text).await,
            ScreenInput::Button { button } => self.push(serial, button).await,
        }
    }

    async fn devices(&self) -> Result<Vec<DeviceView>> {
        let result = self.seams.runner.run(&self.need()?, &["devices", "-l"], seconds(30.0)).await?;
        if result.exit_code != 0 {
            bail!("adb devices: {}", failure_reason(&result));
        }
        let mut lines = parse_adb_devices(&result.stdout);
        lines.retain(|line| !line.serial.starts_with("emulator-"));
        for serial in self.known() {
            if !lines.iter().any(|line| line.serial == serial) {
                self.forget(&serial);
            }
        }
        let views = lines.iter().map(|line| async move {
            let props = if line.state == "device" { self.props(&line.serial).await.ok() } else { None };
            physical_view(line, props.as_ref())
        });
        Ok(join_all(views).await)
    }

    async fn show(self: Rc<Self>, serial: String, size: Size, sink: Rc<dyn ScreenSink>) -> Result<Rc<dyn ScreenStream>> {
        let adb = self.need()?;
        let phone = self.phone(&serial);
        let (display, name) = (self.clone(), serial.clone());
        let (camera, camera_adb, camera_name) = (self.seams.runner.clone(), adb.clone(), serial.clone());
        let (pulse, pulse_adb, pulse_name) = (self.seams.runner.clone(), adb.clone(), serial.clone());
        let options = AdbScreenOptions {
            spawn: self.seams.spawn.clone(),
            display: Rc::new(move || {
                let (devices, name) = (display.clone(), name.clone());
                rt::boxed(async move { devices.geometry(&name, true).await.map(DisplayGeometry::size) })
            }),
            shell: Rc::new(move |command| {
                let ran = phone.shell.run(command, None);
                rt::boxed(async move { ran.await.map(drop) })
            }),
            capture: Rc::new(move || {
                let (runner, adb, name) = (camera.clone(), camera_adb.clone(), camera_name.clone());
                rt::boxed(async move { adb_screencap(&runner, &adb, &name).await })
            }),
            alive: Rc::new(move || {
                let state = pulse.run(&pulse_adb, &["-s", &pulse_name, "get-state"], seconds(10.0));
                rt::boxed(async move { Ok(text::trim(&state.await?.stdout) == "device") })
            }),
            unlimited: self.unlimited(&serial).await,
            timing: AdbScreenTiming::default(),
            adb,
            serial,
        };
        open_adb_screen(options, size, sink).await
    }

    async fn shoot(&self, serial: &str) -> Result<ToolScreenshot> {
        let png = adb_screencap(&self.seams.runner, &self.need()?, serial).await?;
        let (width, height) = png_size(&png).expect("adb_screencap returns a PNG");
        let phone = self.phone(serial);
        let rotation = phone.geometry.get().map_or(0.0, |known| known.value.rotation);
        let size = DisplayGeometry { width: f64::from(width), height: f64::from(height), rotation };
        phone.geometry.set(Some(Geometry { at: time::now_ms(), value: size }));
        let divisor = tool_divisor(size.width, size.height, None);
        if divisor == 1.0 {
            return Ok(ToolScreenshot { png, width: i64::from(width), height: i64::from(height) });
        }
        let (width, height) = ((size.width / divisor).floor() as i64, (size.height / divisor).floor() as i64);
        Ok(ToolScreenshot { png: (self.seams.resize)(png, width, height).await?, width, height })
    }
}

impl DeviceBackend for AndroidPhysical {
    fn platform(&self) -> DevicePlatform {
        DevicePlatform::Android
    }

    fn scheme(&self) -> &str {
        "adb"
    }

    fn unavailable(self: Rc<Self>) -> LocalFuture<Result<Option<String>>> {
        rt::ready(Ok((self.seams.adb)().is_none().then(|| {
            t!(
                "Couldn't find adb, so Android devices connected over USB or Wi-Fi can't be read. Install Android SDK Platform-Tools with the SDK Manager, or run brew install android-platform-tools."
            )
        })))
    }

    fn list(self: Rc<Self>) -> LocalFuture<Result<Vec<DeviceView>>> {
        rt::boxed(async move { self.devices().await })
    }

    fn watch(self: Rc<Self>, changed: Rc<dyn Fn()>) -> Option<Unsubscribe> {
        let tracking = Rc::new(Tracking {
            adb: self.seams.adb.clone(),
            spawn: self.seams.spawn.clone(),
            changed,
            stopped: Cell::new(false),
            helper: RefCell::default(),
            debounce: RefCell::default(),
            retry: RefCell::default(),
        });
        tracking.start();
        Some(Rc::new(move || tracking.stop()))
    }

    fn boot(self: Rc<Self>, serial: &str) -> LocalFuture<Result<()>> {
        let serial = serial.to_owned();
        rt::boxed(async move {
            let Some(device) = self.devices().await?.into_iter().find(|candidate| candidate.id == serial) else {
                bail!("{}", t!("The device \"{serial}\" isn't connected.", serial = serial));
            };
            if device.power == DevicePower::Blocked {
                bail!("{}", device.reason.unwrap_or_else(|| t!("This device can't be attached right now.")));
            }
            Ok(())
        })
    }

    fn shutdown(self: Rc<Self>, _serial: &str) -> LocalFuture<Result<()>> {
        rt::ready(Err(Error::msg(t!("The app doesn't shut down physical devices. It only detaches them from the session."))))
    }

    fn buttons(&self) -> Vec<DeviceButton> {
        use DeviceButton::{AppSwitcher, Back, Home, Lock, VolumeDown, VolumeUp};
        vec![Back, Home, AppSwitcher, Lock, VolumeUp, VolumeDown]
    }

    fn screen(self: Rc<Self>, serial: &str, size: Size, sink: Rc<dyn ScreenSink>) -> LocalFuture<Result<Rc<dyn ScreenStream>>> {
        rt::boxed(self.show(serial.to_owned(), size, sink))
    }

    fn input(self: Rc<Self>, serial: &str, input: ScreenInput) -> LocalFuture<Result<()>> {
        let serial = serial.to_owned();
        rt::boxed(async move { self.receive(&serial, input).await })
    }

    fn screenshot(self: Rc<Self>, serial: &str) -> LocalFuture<Result<ToolScreenshot>> {
        let serial = serial.to_owned();
        rt::boxed(async move { self.shoot(&serial).await })
    }

    fn tap(self: Rc<Self>, serial: &str, x: f64, y: f64) -> LocalFuture<Result<()>> {
        let serial = serial.to_owned();
        rt::boxed(async move {
            let divisor = self.divisor(&serial).await?;
            self.check(&serial, &format!("input tap {} {}", whole(x * divisor), whole(y * divisor)), None).await
        })
    }

    fn swipe(self: Rc<Self>, serial: &str, from: Point, to: Point, duration_ms: f64) -> LocalFuture<Result<()>> {
        let serial = serial.to_owned();
        rt::boxed(async move {
            let divisor = self.divisor(&serial).await?;
            let path = [from.x, from.y, to.x, to.y].map(|value| whole(value * divisor)).join(" ");
            self.check(&serial, &format!("input swipe {path} {}", whole(duration_ms)), patience(duration_ms)).await
        })
    }

    fn type_text(self: Rc<Self>, serial: &str, text: &str) -> LocalFuture<Result<()>> {
        let (serial, text) = (serial.to_owned(), text.to_owned());
        rt::boxed(async move { self.type_lines(&serial, &text).await })
    }

    fn press(self: Rc<Self>, serial: &str, button: DeviceButton) -> LocalFuture<Result<()>> {
        let serial = serial.to_owned();
        rt::boxed(async move { self.push(&serial, button).await })
    }

    fn inspect(self: Rc<Self>, serial: &str) -> LocalFuture<Result<String>> {
        let serial = serial.to_owned();
        rt::boxed(async move {
            let xml = adb_hierarchy(&self.seams.runner, &self.need()?, &serial).await?;
            Ok(describe_hierarchy(&xml, self.divisor(&serial).await?))
        })
    }

    fn open_url(self: Rc<Self>, serial: &str, url: &str) -> LocalFuture<Result<()>> {
        let (serial, command) = (serial.to_owned(), open_url_command(url));
        rt::boxed(async move { self.check(&serial, &command, Some(30_000)).await })
    }

    fn launch(self: Rc<Self>, serial: &str, app: &str) -> LocalFuture<Result<()>> {
        let (serial, command) = (serial.to_owned(), launch_command(app));
        rt::boxed(async move { self.check(&serial, &command?, Some(30_000)).await })
    }

    fn capture(self: Rc<Self>, serial: &str) -> LocalFuture<Result<Vec<u8>>> {
        let serial = serial.to_owned();
        rt::boxed(async move { adb_screencap(&self.seams.runner, &self.need()?, &serial).await })
    }

    fn record(self: Rc<Self>, serial: &str) -> LocalFuture<Result<Rc<dyn DeviceRecording>>> {
        let serial = serial.to_owned();
        rt::boxed(async move {
            start_adb_recording(AdbRecordSeams {
                runner: self.seams.runner.clone(),
                spawn: self.seams.spawn.clone(),
                adb: self.need()?,
                unlimited: self.unlimited(&serial).await,
                ffmpeg: self.seams.ffmpeg.clone(),
                serial,
            })
            .await
        })
    }

    fn close(&self) {
        for serial in self.known() {
            self.forget(&serial);
        }
    }
}

async fn sips_resize(runner: Rc<dyn ProcessRunning>, png: Vec<u8>, width: i64, height: i64) -> Result<Vec<u8>> {
    let directory = make_temp_folder("soguem-device-")?;
    let resized = async {
        let (input, output) = (sys::join(&[&directory, "in.png"]), sys::join(&[&directory, "out.png"]));
        sys::write_file(&input, &png)?;
        let (height, width) = (height.to_string(), width.to_string());
        let result = runner.run("/usr/bin/sips", &["-z", &height, &width, &input, "--out", &output], seconds(30.0)).await?;
        if result.exit_code != 0 {
            bail!("{}", t!("Couldn't shrink the screenshot: {result}", result = failure_reason(&result)));
        }
        sys::read_bytes(&output)
    };
    let resized = resized.await;
    sys::remove(&directory)?;
    resized
}
