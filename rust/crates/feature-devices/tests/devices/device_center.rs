use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use feature_devices::{
    DeviceBackend, DeviceCenter, DeviceCenterInit, DeviceRecording, InputQueue, Point, RecordingResult, ScreenSink, ScreenStream, Size, ToolScreenshot,
    device_auto_allowed,
};
use httpkit::Bytes;
use indexmap::IndexMap;
use jskit::rt::{self, Deferred, LocalFuture, Unsubscribe};
use jskit::{Error, Result, num, time, value};
use serde_json::{Value, json};
use server_host::StreamPeer;
use shared_base::to_iso;
use shared_protocol::devices::screen::{SCREEN_TAG, ScreenInput, ScreenTouchPhase, screen_frame};
use shared_protocol::protocol::devices::{DeviceButton, DevicePlatform, DevicePower, DeviceSessionStatus, DeviceView};
use tempfile::TempDir;

use crate::support::{contains, failure, matches, path_of, run, temporary, until, wait};

struct FakeRecording {
    ended: Deferred<String>,
    stops: RefCell<Vec<String>>,
    fail: RefCell<Option<String>>,
}

impl DeviceRecording for FakeRecording {
    fn stop(self: Rc<Self>, output: &str) -> LocalFuture<Result<RecordingResult>> {
        self.stops.borrow_mut().push(output.to_owned());
        if let Some(reason) = self.fail.borrow().as_ref() {
            return rt::ready(Err(Error::msg(reason.clone())));
        }
        fs::write(output, "mp4").unwrap();
        rt::ready(Ok(RecordingResult { files: vec![output.to_owned()], note: None }))
    }

    fn ended(&self) -> Deferred<String> {
        self.ended.clone()
    }
}

#[derive(Default)]
struct StreamSeen {
    closed: Cell<usize>,
    keyframes: Cell<usize>,
}

struct FakeStream(Rc<StreamSeen>);

impl ScreenStream for FakeStream {
    fn close(&self) {
        self.0.closed.set(self.0.closed.get() + 1);
    }

    fn keyframe(&self) {
        self.0.keyframes.set(self.0.keyframes.get() + 1);
    }
}

#[derive(Clone, Default)]
pub struct Acts {
    pub calls: Rc<RefCell<Vec<String>>>,
    pub failing: Rc<RefCell<Option<String>>>,
}

impl Acts {
    fn act<T: 'static>(&self, line: String, done: T) -> LocalFuture<Result<T>> {
        self.calls.borrow_mut().push(line);
        rt::ready(self.failing.borrow().as_ref().map_or(Ok(done), |reason| Err(Error::msg(reason.clone()))))
    }
}

pub struct FakeBackend {
    platform: DevicePlatform,
    scheme: String,
    reason: Option<String>,
    devices: RefCell<Vec<DeviceView>>,
    boots: RefCell<Vec<String>>,
    boot_error: RefCell<Option<String>>,
    release: RefCell<Option<Deferred<()>>>,
    inputs: RefCell<Vec<ScreenInput>>,
    sink: RefCell<Option<Rc<dyn ScreenSink>>>,
    stream: Rc<StreamSeen>,
    changed: Rc<RefCell<Option<Rc<dyn Fn()>>>>,
    recordings: RefCell<Vec<Rc<FakeRecording>>>,
    acts: Acts,
}

impl FakeBackend {
    pub fn new(platform: DevicePlatform, devices: Vec<DeviceView>, reason: Option<&str>, scheme: Option<&str>, acts: Acts) -> Rc<Self> {
        Rc::new(FakeBackend {
            platform,
            scheme: scheme.unwrap_or(platform.as_str()).to_owned(),
            reason: reason.map(str::to_owned),
            devices: RefCell::new(devices),
            boots: RefCell::default(),
            boot_error: RefCell::default(),
            release: RefCell::default(),
            inputs: RefCell::default(),
            sink: RefCell::default(),
            stream: Rc::default(),
            changed: Rc::default(),
            recordings: RefCell::default(),
            acts,
        })
    }

    pub fn watched(&self) -> bool {
        self.changed.borrow().is_some()
    }

    fn release(&self) {
        self.release.borrow().as_ref().unwrap().resolve(());
    }

    fn change(&self) {
        let changed = self.changed.borrow().clone().unwrap();
        changed();
    }

    fn sink(&self) -> Rc<dyn ScreenSink> {
        self.sink.borrow().clone().unwrap()
    }

    fn recording(&self) -> Rc<FakeRecording> {
        self.recordings.borrow().last().unwrap().clone()
    }

    fn power(&self, id: &str, power: DevicePower) {
        for device in self.devices.borrow_mut().iter_mut().filter(|device| device.id == id) {
            device.power = power;
        }
    }
}

impl DeviceBackend for FakeBackend {
    fn platform(&self) -> DevicePlatform {
        self.platform
    }

    fn scheme(&self) -> &str {
        &self.scheme
    }

    fn unavailable(self: Rc<Self>) -> LocalFuture<Result<Option<String>>> {
        rt::ready(Ok(self.reason.clone()))
    }

    fn list(self: Rc<Self>) -> LocalFuture<Result<Vec<DeviceView>>> {
        rt::ready(Ok(self.devices.borrow().clone()))
    }

    fn watch(self: Rc<Self>, changed: Rc<dyn Fn()>) -> Option<Unsubscribe> {
        self.changed.replace(Some(changed));
        let slot = self.changed.clone();
        Some(Rc::new(move || drop(slot.take())))
    }

    fn boot(self: Rc<Self>, id: &str) -> LocalFuture<Result<()>> {
        if let Some(reason) = self.boot_error.borrow().as_ref() {
            return rt::ready(Err(Error::msg(reason.clone())));
        }
        self.boots.borrow_mut().push(id.to_owned());
        let (gate, id) = (Deferred::new(), id.to_owned());
        self.release.replace(Some(gate.clone()));
        rt::boxed(async move {
            gate.wait().await;
            self.power(&id, DevicePower::Booted);
            Ok(())
        })
    }

    fn shutdown(self: Rc<Self>, id: &str) -> LocalFuture<Result<()>> {
        self.power(id, DevicePower::Shutdown);
        rt::ready(Ok(()))
    }

    fn buttons(&self) -> Vec<DeviceButton> {
        vec![DeviceButton::Home]
    }

    fn screen(self: Rc<Self>, _: &str, _: Size, sink: Rc<dyn ScreenSink>) -> LocalFuture<Result<Rc<dyn ScreenStream>>> {
        self.sink.replace(Some(sink));
        rt::ready(Ok(Rc::new(FakeStream(self.stream.clone())) as Rc<dyn ScreenStream>))
    }

    fn input(self: Rc<Self>, _: &str, input: ScreenInput) -> LocalFuture<Result<()>> {
        self.inputs.borrow_mut().push(input);
        rt::ready(Ok(()))
    }

    fn screenshot(self: Rc<Self>, id: &str) -> LocalFuture<Result<ToolScreenshot>> {
        self.acts.act(format!("screenshot {id}"), ToolScreenshot { png: vec![], width: 1, height: 1 })
    }

    fn tap(self: Rc<Self>, id: &str, x: f64, y: f64) -> LocalFuture<Result<()>> {
        self.acts.act(format!("tap {id} {}", numbers(&[x, y])), ())
    }

    fn swipe(self: Rc<Self>, id: &str, from: Point, to: Point, duration_ms: f64) -> LocalFuture<Result<()>> {
        self.acts.act(format!("swipe {id} {}", numbers(&[from.x, from.y, to.x, to.y, duration_ms])), ())
    }

    fn type_text(self: Rc<Self>, id: &str, text: &str) -> LocalFuture<Result<()>> {
        self.acts.act(format!("type {id} {text}"), ())
    }

    fn press(self: Rc<Self>, id: &str, button: DeviceButton) -> LocalFuture<Result<()>> {
        self.acts.act(format!("press {id} {}", button.as_str()), ())
    }

    fn inspect(self: Rc<Self>, id: &str) -> LocalFuture<Result<String>> {
        self.acts.act(format!("inspect {id}"), String::new())
    }

    fn open_url(self: Rc<Self>, id: &str, url: &str) -> LocalFuture<Result<()>> {
        self.acts.act(format!("open {id} {url}"), ())
    }

    fn launch(self: Rc<Self>, id: &str, app: &str) -> LocalFuture<Result<()>> {
        self.acts.act(format!("launch {id} {app}"), ())
    }

    fn capture(self: Rc<Self>, _: &str) -> LocalFuture<Result<Vec<u8>>> {
        rt::ready(Ok(vec![0x89, 0x50, 0x4e, 0x47]))
    }

    fn record(self: Rc<Self>, _: &str) -> LocalFuture<Result<Rc<dyn DeviceRecording>>> {
        let recording = Rc::new(FakeRecording { ended: Deferred::new(), stops: RefCell::default(), fail: self.acts.failing.borrow().clone().into() });
        self.recordings.borrow_mut().push(recording.clone());
        rt::ready(Ok(recording as Rc<dyn DeviceRecording>))
    }

    fn close(&self) {}
}

fn numbers(values: &[f64]) -> String {
    values.iter().map(|value| num::to_string(*value)).collect::<Vec<_>>().join(" ")
}

fn device(id: &str, platform: DevicePlatform, name: &str, detail: &str, power: DevicePower) -> DeviceView {
    DeviceView { id: id.into(), platform, name: name.into(), detail: Some(detail.into()), power, reason: None, physical: None }
}

pub fn iphone() -> DeviceView {
    device("U1", DevicePlatform::Ios, "iPhone 17 Pro", "iOS 26.5", DevicePower::Shutdown)
}

pub fn old_phone() -> DeviceView {
    device("U0", DevicePlatform::Ios, "iPhone 16", "iOS 18.6", DevicePower::Booted)
}

fn pixel() -> DeviceView {
    device("Pixel_9a", DevicePlatform::Android, "Pixel 9a", "API 36", DevicePower::Shutdown)
}

pub fn galaxy() -> DeviceView {
    DeviceView { physical: Some(true), ..device("R5CT", DevicePlatform::Android, "SM-S908N", "실기기 · Android 15", DevicePower::Booted) }
}

pub fn locked() -> DeviceView {
    DeviceView {
        physical: Some(true),
        reason: Some("USB 디버깅을 허용하지 않았습니다.".into()),
        ..device("0123", DevicePlatform::Android, "Pixel 7", "실기기", DevicePower::Blocked)
    }
}

struct Made {
    center: Rc<DeviceCenter>,
    ios: Rc<FakeBackend>,
    android: Rc<FakeBackend>,
    phones: Rc<FakeBackend>,
    published: Rc<RefCell<HashMap<String, Value>>>,
    emitted: Rc<RefCell<Vec<String>>>,
    downloads: String,
    _folder: TempDir,
}

pub fn now() -> i64 {
    time::from_local(2026, 11, 23, 14, 39, 5).unwrap()
}

fn made(android_reason: Option<&str>, phones: Vec<DeviceView>) -> Made {
    let ios = FakeBackend::new(DevicePlatform::Ios, vec![iphone(), old_phone()], None, None, Acts::default());
    let android = FakeBackend::new(DevicePlatform::Android, vec![pixel()], android_reason, None, Acts::default());
    let phones = FakeBackend::new(DevicePlatform::Android, phones, None, Some("adb"), Acts::default());
    let (published, emitted) = (Rc::new(RefCell::new(HashMap::new())), Rc::new(RefCell::new(vec![])));
    let folder = temporary("soguem-downloads-");
    let downloads = path_of(&folder);
    let (topics, events, place) = (published.clone(), emitted.clone(), downloads.clone());
    let center = DeviceCenter::new(DeviceCenterInit {
        backends: vec![ios.clone(), android.clone(), phones.clone()],
        publish: Rc::new(move |topic, value| drop(topics.borrow_mut().insert(topic.to_owned(), value.clone()))),
        emit: Rc::new(move |topic, _| events.borrow_mut().push(topic.to_owned())),
        downloads: Some(Rc::new(move || place.clone())),
        now: Some(Rc::new(now)),
    });
    Made { center, ios, android, phones, published, emitted, downloads, _folder: folder }
}

fn make() -> Made {
    made(None, vec![])
}

impl Made {
    fn published(&self, topic: &str) -> Value {
        self.published.borrow().get(topic).cloned().unwrap()
    }

    fn session(&self, id: &str) -> Value {
        serde_json::to_value(self.center.session(id)).unwrap()
    }

    async fn attached(&self, session: &str, query: Option<&str>) -> Option<DeviceView> {
        self.center.attach(session, query).await.unwrap().device
    }

    async fn attach_id(&self, session: &str, query: Option<&str>) -> String {
        self.attached(session, query).await.unwrap().id
    }

    fn at(&self, name: &str) -> String {
        format!("{}/{name}", self.downloads)
    }
}

#[derive(Default)]
pub struct FakePeer {
    sent: RefCell<Vec<Bytes>>,
    texts: RefCell<Vec<String>>,
    backlog: Cell<usize>,
    closed: RefCell<Option<Option<String>>>,
}

impl StreamPeer for FakePeer {
    fn send(&self, data: Bytes) {
        self.sent.borrow_mut().push(data);
    }

    fn send_text(&self, text: &str) {
        self.texts.borrow_mut().push(text.to_owned());
    }

    fn buffered(&self) -> usize {
        self.backlog.get()
    }

    fn close(&self, reason: Option<&str>) {
        self.closed.replace(Some(reason.map(str::to_owned)));
    }
}

pub fn params(entries: &[(&str, &str)]) -> IndexMap<String, String> {
    entries.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())).collect()
}

#[test]
fn 켜진_것이_앞이고_id_에_플랫폼_접두가_붙는다_쓸_수_없는_플랫폼은_까닭만_남긴다() {
    run(async {
        let made = made(Some("SDK 가 없습니다."), vec![]);
        let value = made.center.refresh().await;
        let lines: Vec<String> = value.devices.iter().map(|device| format!("{}:{}", device.id, device.power.as_str())).collect();
        assert_eq!(lines, ["ios:U0:booted", "ios:U1:shutdown"]);
        assert_eq!(serde_json::to_value(&value.unavailable).unwrap(), json!([{ "platform": "android", "reason": "SDK 가 없습니다." }]));
        assert_eq!(made.published("devices.list"), serde_json::to_value(&value).unwrap());
    });
}

#[test]
fn 꺼진_기기를_붙이면_켜는_중을_알리고_다_켜지면_준비됨과_패널을_열라는_사건을_낸다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        let attaching = rt::start(made.center.attach("S1", Some("iPhone 17 Pro")));
        until(|| !made.ios.boots.borrow().is_empty()).await.unwrap();
        matches(&made.published("devices.session:S1"), json!({ "status": "booting", "device": { "id": "ios:U1" } }));
        assert_eq!(*made.ios.boots.borrow(), ["U1"]);
        assert!(made.emitted.borrow().is_empty());
        made.ios.release();
        matches(&attaching.wait().await.unwrap(), json!({ "status": "ready", "device": { "id": "ios:U1", "power": "booted" }, "buttons": ["home"] }));
        assert_eq!(*made.emitted.borrow(), ["devices.open:S1"]);
        assert_eq!(made.center.target("S1").unwrap().id, "U1");
    });
}

#[test]
fn 같은_기기를_두_세션이_붙여도_한_번만_켠다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        let first = rt::start(made.center.attach("S1", Some("ios:U1")));
        let second = rt::start(made.center.attach("S2", Some("U1")));
        until(|| ["S1", "S2"].iter().all(|id| made.center.session(id).status == DeviceSessionStatus::Booting)).await.unwrap();
        assert_eq!(*made.ios.boots.borrow(), ["U1"]);
        made.ios.release();
        first.wait().await.unwrap();
        second.wait().await.unwrap();
        assert_eq!(made.center.session("S2").status, DeviceSessionStatus::Ready);
    });
}

#[test]
fn 이름을_비우면_켜진_기기_하나를_고르고_플랫폼_이름은_그_플랫폼의_켜진_기기를_고른다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        assert_eq!(made.attach_id("S1", None).await, "ios:U0");
        assert_eq!(made.attach_id("S2", Some("ios")).await, "ios:U0");
        contains(&failure(made.center.attach("S3", Some("Galaxy")).await), "No device matches \"Galaxy\"");
    });
}

#[test]
fn 붙은_기기가_없으면_도구가_붙이라고_안내한다() {
    run(async { contains(&failure(make().center.target("S1")), "device_attach") });
}

#[test]
fn 켜기에_실패하면_그_까닭을_세션_상태에_남긴다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        made.ios.boot_error.replace(Some("부팅 시간 초과".into()));
        contains(&failure(made.center.attach("S1", Some("U1")).await), "부팅 시간 초과");
        matches(&made.session("S1"), json!({ "status": "failed", "error": "부팅 시간 초과" }));
    });
}

#[test]
fn id_의_접두가_백엔드를_고른다_에뮬레이터는_android_실기기는_adb_붙일_수_없는_것은_맨_뒤에_선다() {
    run(async {
        let made = made(None, vec![locked(), galaxy()]);
        let value = made.center.refresh().await;
        let lines: Vec<String> = value.devices.iter().map(|device| format!("{}:{}", device.id, device.power.as_str())).collect();
        assert_eq!(lines, ["ios:U0:booted", "adb:R5CT:booted", "ios:U1:shutdown", "android:Pixel_9a:shutdown", "adb:0123:blocked"]);
        let device = made.attached("S1", Some("adb:R5CT")).await;
        matches(&device, json!({ "id": "adb:R5CT", "physical": true }));
        let target = made.center.target("S1").unwrap();
        assert!(std::ptr::addr_eq(Rc::as_ptr(&target.backend), Rc::as_ptr(&made.phones)));
        assert_eq!(target.id, "R5CT");
    });
}

#[test]
fn 붙일_수_없는_기기는_그_까닭으로_거절하고_이름을_비우면_고르지_않는다() {
    run(async {
        let made = made(None, vec![locked()]);
        made.center.refresh().await;
        contains(&failure(made.center.attach("S1", Some("Pixel 7")).await), "Pixel 7: USB 디버깅을 허용하지 않았습니다.");
        assert_eq!(made.center.session("S1").status, DeviceSessionStatus::Idle);
        assert_eq!(made.attach_id("S1", None).await, "ios:U0");
    });
}

#[test]
fn 붙은_실기기가_사라지면_끊겼다고_세우고_다시_보이면_저절로_이어_붙는다_백엔드가_알리면_목록을_다시_읽는다() {
    run(async {
        let made = made(None, vec![galaxy()]);
        made.center.watch();
        made.center.refresh().await;
        made.attached("S1", Some("adb:R5CT")).await;
        made.phones.devices.replace(vec![]);
        made.phones.change();
        until(|| made.center.session("S1").status == DeviceSessionStatus::Failed).await.unwrap();
        matches(
            &made.published("devices.session:S1"),
            json!({ "status": "failed", "errorTitle": "기기와 연결이 끊겼습니다", "device": { "id": "adb:R5CT", "name": "SM-S908N" } }),
        );
        contains(&failure(made.center.target("S1")), "기기와 연결이 끊겼습니다");
        let blocked = DeviceView { power: DevicePower::Blocked, reason: Some("USB 디버깅을 허용하지 않았습니다.".into()), ..galaxy() };
        made.phones.devices.replace(vec![blocked]);
        made.center.refresh().await;
        assert_eq!(made.center.session("S1").status, DeviceSessionStatus::Failed);
        made.phones.devices.replace(vec![galaxy()]);
        made.center.refresh().await;
        matches(&made.session("S1"), json!({ "status": "ready", "device": { "id": "adb:R5CT" } }));
        made.center.close();
        assert!(made.phones.changed.borrow().is_none());
    });
}

#[test]
fn 스크린샷은_원래_크기_png_를_받는_폴더에_기기_이름과_시각으로_쓰고_같은_이름이_있으면_뒤에_숫자를_붙인다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        made.attached("S1", Some("iPhone 16")).await;
        let first = made.center.save_screenshot("S1").await.unwrap();
        let second = made.center.save_screenshot("S1").await.unwrap();
        assert_eq!([&first, &second], [&made.at("iPhone 16-20261123-143905.png"), &made.at("iPhone 16-20261123-143905 2.png")]);
        assert_eq!(fs::read(&first).unwrap(), [0x89, 0x50, 0x4e, 0x47]);
        matches(
            &made.published("devices.session:S1"),
            json!({ "saved": {
                "tone": "success", "title": "스크린샷을 저장했습니다",
                "detail": "다운로드 폴더 · iPhone 16-20261123-143905 2.png", "path": second,
            } }),
        );
        let notice = made.center.session("S1").saved.unwrap();
        made.center.dismiss_saved("S1", "다른 알림");
        assert!(made.center.session("S1").saved.is_some());
        made.center.dismiss_saved("S1", &notice.id);
        assert!(made.center.session("S1").saved.is_none());
    });
}

#[test]
fn 녹화는_기기_하나에_하나다_멈추면_mp4_를_쓰고_그_기기를_붙인_세션_모두_녹화가_끝난_것을_본다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        made.attached("S1", Some("iPhone 16")).await;
        made.attached("S2", Some("iPhone 16")).await;
        made.center.start_recording("S1").await.unwrap();
        assert_eq!(made.session("S2")["recording"], json!({ "startedAt": to_iso(now()), "saving": false }));
        contains(&failure(made.center.start_recording("S2").await), "이미 녹화 중");
        let outcome = made.center.stop_recording("S2", false).await.unwrap().unwrap();
        assert_eq!(outcome.files, [made.at("iPhone 16-20261123-143905.mp4")]);
        assert_eq!(outcome.note, None);
        assert!(Path::new(&outcome.files[0]).exists());
        assert_eq!(made.ios.recordings.borrow().len(), 1);
        assert_eq!(*made.ios.recording().stops.borrow(), outcome.files);
        assert!(made.center.session("S1").recording.is_none());
        matches(&made.session("S1"), json!({ "saved": { "tone": "success", "title": "녹화를 저장했습니다", "path": outcome.files[0] } }));
        matches(&made.session("S2"), json!({ "saved": { "title": "녹화를 저장했습니다" } }));
        assert!(made.center.stop_recording("S1", false).await.unwrap().is_none());
        matches(&made.center.last_recording("S1"), json!({ "title": "녹화를 저장했습니다" }));
    });
}

#[test]
fn 패널을_닫으면_그_세션이_시작한_녹화만_멈추고_까닭을_남긴다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        made.attached("S1", Some("iPhone 16")).await;
        made.attached("S2", Some("iPhone 16")).await;
        made.center.start_recording("S1").await.unwrap();
        assert!(made.center.stop_recording("S2", true).await.unwrap().is_none());
        assert!(made.center.session("S1").recording.is_some());
        let outcome = made.center.stop_recording("S1", true).await.unwrap().unwrap();
        assert_eq!(outcome.note.as_deref(), Some("패널을 닫아 녹화를 멈췄습니다"));
        matches(
            &made.session("S1"),
            json!({ "saved": {
                "tone": "warning",
                "detail": "패널을 닫아 녹화를 멈췄습니다 · 다운로드 폴더 · iPhone 16-20261123-143905.mp4",
            } }),
        );
    });
}

#[test]
fn 기기를_떼거나_끄면_녹화를_먼저_멈춰_저장하고_기기가_떨어지면_받은_만큼_저장한다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        made.attached("S1", Some("iPhone 16")).await;
        made.center.start_recording("S1").await.unwrap();
        made.center.detach("S1");
        until(|| made.center.session("S1").saved.is_some()).await.unwrap();
        let detached = made.session("S1");
        matches(&detached, json!({ "status": "idle", "saved": { "tone": "warning" } }));
        contains(detached["saved"]["detail"].as_str().unwrap(), "기기를 세션에서 떼어");

        made.attached("S1", Some("iPhone 16")).await;
        made.center.start_recording("S1").await.unwrap();
        made.ios.recording().ended.resolve("기기와 연결이 끊겼습니다.".into());
        until(|| made.center.session("S1").saved.is_some()).await.unwrap();
        let lost = made.session("S1");
        matches(&lost, json!({ "saved": { "tone": "warning" } }));
        contains(lost["saved"]["detail"].as_str().unwrap(), "기기와 연결이 끊겼습니다.");
        assert_eq!(fs::read_dir(&made.downloads).unwrap().count(), 2);

        made.center.start_recording("S1").await.unwrap();
        made.ios.recording().fail.replace(Some("녹화 파일이 비었습니다.".into()));
        made.center.shutdown("ios:U0").await.unwrap();
        matches(
            &made.session("S1"),
            json!({ "status": "idle", "saved": {
                "tone": "error", "title": "녹화를 저장하지 못했습니다",
                "detail": "기기를 꺼서 녹화를 멈췄습니다 · 녹화 파일이 비었습니다.",
            } }),
        );
        assert!(made.android.recordings.borrow().is_empty());
    });
}

#[test]
fn 읽기만_하는_것은_늘_기기를_누르는_것은_이_맥_안의_기기일_때만_묻지_않는다_실기기와_붙이기는_권한_모드를_따른다() {
    run(async {
        let made = made(None, vec![galaxy()]);
        made.center.refresh().await;
        let allowed = |session: &str, name: &str| device_auto_allowed(session, &made.center, &format!("mcp__device__{name}"), &value!(null));
        let names = ["device_screenshot", "device_inspect", "device_tap", "device_type"];
        made.attached("emulator", Some("iPhone 16")).await;
        made.attached("phone", Some("adb:R5CT")).await;
        assert_eq!(names.map(|name| allowed("emulator", name)), [true, true, true, true]);
        assert_eq!(names.map(|name| allowed("phone", name)), [true, true, false, false]);
        assert!(!allowed("emulator", "device_attach"));
        assert!(!allowed("emulator", "device_record"));
        let shot = "mcp__device__device_screenshot";
        assert!(!device_auto_allowed("emulator", &made.center, shot, &value!({ "save": true })));
        assert!(device_auto_allowed("emulator", &made.center, shot, &value!({ "save": false })));
        assert!(!allowed("emulator", "Bash"));
    });
}

#[test]
fn 무압축_프레임은_밀리면_마지막_것만_남겼다가_비면_보낸다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        let peer = Rc::new(FakePeer::default());
        let query = params(&[("device", "android:Pixel_9a"), ("width", "400"), ("height", "800")]);
        let session = made.center.open_screen(&query, peer.clone()).await.unwrap();
        let raw = |value: u8| Bytes::from(vec![SCREEN_TAG.rgb, value]);
        let seen = || peer.sent.borrow().iter().map(|frame| frame[1]).collect::<Vec<_>>();
        let sink = made.android.sink();
        sink.frame(raw(1), true);
        peer.backlog.set(10 * 1024 * 1024);
        sink.frame(raw(2), true);
        sink.frame(raw(3), true);
        assert_eq!(seen(), [1]);
        peer.backlog.set(0);
        session.drain();
        assert_eq!(seen(), [1, 3]);
    });
}

#[test]
fn h264_는_밀리면_키프레임까지_델타를_버리고_키프레임을_달라고_한다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        let peer = Rc::new(FakePeer::default());
        let _session = made.center.open_screen(&params(&[("device", "ios:U0")]), peer.clone()).await.unwrap();
        let sink = made.ios.sink();
        let push = |tag: u8, payload: &[u8]| sink.frame(screen_frame(tag, payload).into(), false);
        push(SCREEN_TAG.config, &[1, 0x64, 0, 0x1f]);
        push(SCREEN_TAG.key, &[1]);
        peer.backlog.set(20 * 1024 * 1024);
        push(SCREEN_TAG.delta, &[2]);
        peer.backlog.set(0);
        push(SCREEN_TAG.delta, &[3]);
        push(SCREEN_TAG.key, &[4]);
        push(SCREEN_TAG.delta, &[5]);
        let seen: Vec<String> = peer.sent.borrow().iter().map(|frame| format!("{}:{}", frame[0], frame[1])).collect();
        assert_eq!(seen, ["1:1", "2:1", "2:4", "3:5"]);
        assert_eq!(made.ios.stream.keyframes.get(), 1);
    });
}

#[test]
fn 화면이_올린_입력을_백엔드에_넘기고_모양이_틀린_것은_버린다_닫으면_흐름을_닫는다() {
    run(async {
        let made = make();
        made.center.refresh().await;
        let session = made.center.open_screen(&params(&[("device", "ios:U0")]), Rc::new(FakePeer::default())).await.unwrap();
        session.message(r#"{"type":"touch","phase":"down","x":0.1,"y":0.2}"#);
        session.message(r#"{"type":"touch"}"#);
        until(|| !made.ios.inputs.borrow().is_empty()).await.unwrap();
        wait(5).await;
        assert_eq!(*made.ios.inputs.borrow(), [ScreenInput::Touch { phase: ScreenTouchPhase::Down, x: 0.1.into(), y: 0.2.into() }]);
        session.close();
        assert_eq!(made.ios.stream.closed.get(), 1);
    });
}

#[test]
fn 모르는_기기의_흐름은_던진다() {
    run(async {
        let opened = make().center.open_screen(&params(&[("device", "windows:1")]), Rc::new(FakePeer::default())).await;
        assert!(opened.is_err());
    });
}

#[test]
fn 넣는_동안_쌓인_손가락_움직임은_마지막_것만_남기고_순서를_지킨다() {
    run(async {
        let (seen, gate) = (Rc::new(RefCell::new(Vec::<String>::new())), Deferred::<()>::new());
        let (log, held) = (seen.clone(), gate.clone());
        let queue = InputQueue::new(
            Rc::new(move |input| {
                let ScreenInput::Touch { phase, x, .. } = input else { panic!("손가락이 아니다") };
                log.borrow_mut().push(format!("{}:{}", phase.as_str(), num::to_string(x.0)));
                let first = log.borrow().len() == 1;
                let held = held.clone();
                rt::boxed(async move {
                    if first {
                        held.wait().await;
                    }
                    Ok(())
                })
            }),
            Rc::new(|_| {}),
        );
        let touch = |phase: ScreenTouchPhase, x: f64| queue.push(ScreenInput::Touch { phase, x: x.into(), y: 0.0.into() });
        touch(ScreenTouchPhase::Down, 0.0);
        touch(ScreenTouchPhase::Move, 0.1);
        touch(ScreenTouchPhase::Move, 0.2);
        touch(ScreenTouchPhase::Move, 0.3);
        touch(ScreenTouchPhase::Up, 0.3);
        gate.resolve(());
        until(|| seen.borrow().len() > 2).await.unwrap();
        assert_eq!(*seen.borrow(), ["down:0", "move:0.3", "up:0.3"]);
    });
}

#[test]
fn 같은_실패는_한_번만_알린다() {
    run(async {
        let failures = Rc::new(RefCell::new(Vec::<String>::new()));
        let log = failures.clone();
        let queue = InputQueue::new(Rc::new(|_| rt::ready(Err(Error::msg("끊겼습니다")))), Rc::new(move |message| log.borrow_mut().push(message.to_owned())));
        queue.push(ScreenInput::Button { button: DeviceButton::Home });
        queue.push(ScreenInput::Button { button: DeviceButton::Home });
        until(|| !failures.borrow().is_empty()).await.unwrap();
        wait(5).await;
        assert_eq!(*failures.borrow(), ["끊겼습니다"]);
    });
}

#[test]
fn 입력_하나가_패닉해도_다음_입력은_간다() {
    run(async {
        let (seen, failures) = (Rc::new(Cell::new(0)), Rc::new(RefCell::new(Vec::<String>::new())));
        let (count, log) = (seen.clone(), failures.clone());
        let queue = InputQueue::new(
            Rc::new(move |_| {
                count.set(count.get() + 1);
                let first = count.get() == 1;
                rt::boxed(async move {
                    assert!(!first, "깨졌습니다");
                    Ok(())
                })
            }),
            Rc::new(move |message| log.borrow_mut().push(message.to_owned())),
        );
        queue.push(ScreenInput::Button { button: DeviceButton::Home });
        queue.push(ScreenInput::Button { button: DeviceButton::Home });
        until(|| seen.get() == 2).await.unwrap();
        assert_eq!(*failures.borrow(), ["깨졌습니다"]);
    });
}
