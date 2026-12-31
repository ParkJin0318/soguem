use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::collections::VecDeque;
use std::rc::{Rc, Weak};

use futures::future::join_all;
use httpkit::Bytes;
use indexmap::IndexMap;
use jskit::intl::Collator;
use jskit::rt::{self, Deferred, LocalFuture, Unsubscribe};
use jskit::{Error, Result, Value, bail, json, num, text};
use server_host::{StreamPeer, StreamSession};
use shared_base::{error_message, t};
use shared_protocol::devices::screen::{SCREEN_TAG, ScreenInput, ScreenNotice, ScreenTouchPhase, parse_screen_input};
use shared_protocol::protocol::devices::{
    DEVICES_TOPIC, DevicePlatform, DevicePower, DeviceSavedView, DeviceSessionStatus, DeviceSessionValue, DeviceView, DevicesUnavailable, DevicesValue,
    device_open_topic, device_session_topic,
};

use crate::backend::{DeviceBackend, ScreenSink, ScreenStream, Size, held};
use crate::captures::{CaptureDesk, CaptureDeskInit, RecordingOutcome, StopRecordingOptions};

const RAW_BACKLOG: usize = 4 * 1024 * 1024;
const VIDEO_BACKLOG: usize = 8 * 1024 * 1024;
const NAMED_DEVICES: usize = 12;

pub type DevicePublish = Rc<dyn Fn(&str, &Value)>;

pub struct DeviceCenterInit {
    pub backends: Vec<Rc<dyn DeviceBackend>>,
    pub publish: DevicePublish,
    pub emit: DevicePublish,
    pub downloads: Option<Rc<dyn Fn() -> String>>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

#[derive(Clone)]
struct Attachment {
    device_id: String,
    status: DeviceSessionStatus,
    device: Option<DeviceView>,
    error_title: Option<String>,
    error: Option<String>,
    lost: bool,
}

impl Attachment {
    fn new(device_id: &str, status: DeviceSessionStatus, device: DeviceView) -> Self {
        Attachment { device_id: device_id.to_owned(), status, device: Some(device), error_title: None, error: None, lost: false }
    }
}

#[derive(Clone)]
pub struct DeviceTarget {
    pub backend: Rc<dyn DeviceBackend>,
    pub id: String,
    pub device: DeviceView,
}

fn platform_order(platform: DevicePlatform) -> u8 {
    match platform {
        DevicePlatform::Ios => 0,
        DevicePlatform::Android => 1,
    }
}

fn power_order(power: DevicePower) -> u8 {
    match power {
        DevicePower::Booted | DevicePower::Booting => 0,
        DevicePower::Shutdown => 1,
        DevicePower::Blocked => 2,
    }
}

fn compare_devices(collator: &Collator, left: &DeviceView, right: &DeviceView) -> Ordering {
    let detail = |device: &DeviceView| device.detail.clone().unwrap_or_default();
    power_order(left.power)
        .cmp(&power_order(right.power))
        .then_with(|| platform_order(left.platform).cmp(&platform_order(right.platform)))
        .then_with(|| collator.compare(&detail(right), &detail(left)))
        .then_with(|| collator.compare(&left.name, &right.name))
}

fn no_device() -> Error {
    Error::msg("No device is attached to this session. Call device_attach first.")
}

pub struct DeviceCenter {
    init: DeviceCenterInit,
    devices: RefCell<Vec<DeviceView>>,
    unavailable: RefCell<Vec<DevicesUnavailable>>,
    attachments: RefCell<IndexMap<String, Attachment>>,
    boots: RefCell<IndexMap<String, Deferred<Result<()>>>>,
    refreshing: RefCell<Option<Deferred<DevicesValue>>>,
    unwatch: RefCell<Vec<Unsubscribe>>,
    captures: Rc<CaptureDesk>,
}

impl DeviceCenter {
    pub fn new(init: DeviceCenterInit) -> Rc<Self> {
        Rc::new_cyclic(|center: &Weak<DeviceCenter>| {
            let (target, device_of, device, session) = (center.clone(), center.clone(), center.clone(), center.clone());
            let captures = CaptureDesk::new(CaptureDeskInit {
                target: Rc::new(move |session_id| target.upgrade().ok_or_else(no_device)?.target(session_id)),
                device_of: Rc::new(move |session_id| device_of.upgrade()?.device_of(session_id)),
                publish_device: Rc::new(move |device_id| {
                    if let Some(center) = device.upgrade() {
                        center.publish_device(device_id);
                    }
                }),
                publish_session: Rc::new(move |session_id| {
                    if let Some(center) = session.upgrade() {
                        center.publish_session(session_id);
                    }
                }),
                downloads: init.downloads.clone(),
                now: init.now.clone(),
            });
            DeviceCenter {
                init,
                devices: RefCell::default(),
                unavailable: RefCell::default(),
                attachments: RefCell::default(),
                boots: RefCell::default(),
                refreshing: RefCell::default(),
                unwatch: RefCell::default(),
                captures,
            }
        })
    }

    pub fn watch(self: &Rc<Self>) {
        if !self.unwatch.borrow().is_empty() {
            return;
        }
        for backend in &self.init.backends {
            let center = Rc::downgrade(self);
            let stop = backend.clone().watch(Rc::new(move || {
                if let Some(center) = center.upgrade() {
                    drop(center.refresh());
                }
            }));
            self.unwatch.borrow_mut().extend(stop);
        }
    }

    pub fn refresh(self: &Rc<Self>) -> LocalFuture<DevicesValue> {
        let known = self.refreshing.borrow().clone();
        let refreshing = known.unwrap_or_else(|| {
            let center = self.clone();
            let refreshing = rt::start(async move {
                let idle = center.clone();
                let _idle = rt::finally(move || drop(idle.refreshing.take()));
                center.read().await
            });
            self.refreshing.replace(Some(refreshing.clone()));
            refreshing
        });
        rt::boxed(async move { refreshing.wait().await })
    }

    pub fn list(&self) -> DevicesValue {
        DevicesValue { devices: self.devices.borrow().clone(), unavailable: self.unavailable.borrow().clone() }
    }

    pub fn environment(&self) -> IndexMap<String, String> {
        self.init.backends.iter().flat_map(|backend| backend.environment()).collect()
    }

    pub fn session(&self, session_id: &str) -> DeviceSessionValue {
        let saved = self.captures.notice(session_id);
        let Some(attachment) = self.attachments.borrow().get(session_id).cloned() else {
            return DeviceSessionValue {
                status: DeviceSessionStatus::Idle,
                device: None,
                error_title: None,
                error: None,
                buttons: Vec::new(),
                recording: None,
                capturing: None,
                saved,
            };
        };
        DeviceSessionValue {
            status: attachment.status,
            device: self.known(&attachment.device_id).or(attachment.device),
            error_title: attachment.error_title,
            error: attachment.error,
            buttons: self.backend(&attachment.device_id).map(|backend| backend.buttons()).unwrap_or_default(),
            recording: self.captures.recording(Some(&attachment.device_id)),
            capturing: self.captures.is_capturing(session_id).then_some(true),
            saved,
        }
    }

    pub fn attach(self: &Rc<Self>, session_id: &str, query: Option<&str>) -> LocalFuture<Result<DeviceSessionValue>> {
        if !self.devices.borrow().is_empty() {
            return self.attach_known(session_id, query);
        }
        let (center, session_id, query) = (self.clone(), session_id.to_owned(), query.map(str::to_owned));
        held(async move {
            center.refresh().await;
            center.attach_known(&session_id, query.as_deref()).await
        })
    }

    fn attach_known(self: &Rc<Self>, session_id: &str, query: Option<&str>) -> LocalFuture<Result<DeviceSessionValue>> {
        let (device, backend) = match self.attachable(query) {
            Ok(found) => found,
            Err(error) => return rt::ready(Err(error)),
        };
        if let Some(previous) = self.device_of(session_id).filter(|previous| *previous != device.id) {
            let cause = t!("Recording stopped because another device was attached");
            drop(self.captures.stop_device(&previous, cause, Some(session_id)));
        }
        let booted = device.power == DevicePower::Booted;
        let status = if booted { DeviceSessionStatus::Ready } else { DeviceSessionStatus::Booting };
        self.attachments.borrow_mut().insert(session_id.to_owned(), Attachment::new(&device.id, status, device.clone()));
        self.publish_session(session_id);
        if booted {
            return rt::ready(Ok(self.attached(session_id)));
        }
        let (center, session_id, boot) = (self.clone(), session_id.to_owned(), self.boot(&device.id, backend));
        held(async move {
            let id = device.id.clone();
            if let Err(error) = boot.wait().await {
                let failed = Attachment {
                    error_title: Some(t!("Couldn't start the device")),
                    error: Some(error_message(&error)),
                    ..Attachment::new(&id, DeviceSessionStatus::Failed, device)
                };
                center.set_attachment(&session_id, failed);
                return Err(error);
            }
            center.refresh().await;
            center.set_attachment(&session_id, Attachment::new(&id, DeviceSessionStatus::Ready, device));
            Ok(center.attached(&session_id))
        })
    }

    fn attachable(&self, query: Option<&str>) -> Result<(DeviceView, Rc<dyn DeviceBackend>)> {
        let device = self.resolve(query)?;
        if device.power == DevicePower::Blocked {
            let reason = device.reason.unwrap_or_else(|| t!("This device can't be attached right now."));
            bail!("{}: {reason}", device.name);
        }
        match self.backend(&device.id) {
            Some(backend) => Ok((device, backend)),
            None => bail!("{}", t!("Unknown device: {deviceID}", deviceID = device.id)),
        }
    }

    fn attached(&self, session_id: &str) -> DeviceSessionValue {
        (self.init.emit)(&device_open_topic(session_id), &Value::Null);
        self.session(session_id)
    }

    pub fn detach(self: &Rc<Self>, session_id: &str) {
        if let Some(device_id) = self.device_of(session_id) {
            let cause = t!("Recording stopped because the device was detached from the session");
            drop(self.captures.stop_device(&device_id, cause, Some(session_id)));
        }
        self.attachments.borrow_mut().shift_remove(session_id);
        self.publish_session(session_id);
    }

    pub fn shutdown(self: &Rc<Self>, device_id: &str) -> LocalFuture<Result<()>> {
        let Some(backend) = self.backend(device_id) else {
            return rt::ready(Err(Error::msg(t!("Unknown device: {deviceID}", deviceID = device_id))));
        };
        let physical = self.known(device_id).is_some_and(|device| device.physical == Some(true));
        let stopped = (!physical).then(|| self.captures.stop_device(device_id, t!("Recording stopped because the device was shut down"), None));
        let (center, device_id) = (self.clone(), device_id.to_owned());
        held(async move {
            if let Some(stopped) = stopped {
                stopped.await;
            }
            backend.shutdown(local_id(&device_id)).await?;
            for session_id in center.attached_sessions() {
                if center.device_of(&session_id).as_deref() == Some(&device_id) {
                    center.attachments.borrow_mut().shift_remove(&session_id);
                }
                center.publish_session(&session_id);
            }
            center.refresh().await;
            Ok(())
        })
    }

    pub fn start_recording(&self, session_id: &str) -> LocalFuture<Result<()>> {
        self.captures.start_recording(session_id)
    }

    pub fn stop_recording(&self, session_id: &str, closing: bool) -> LocalFuture<Result<Option<RecordingOutcome>>> {
        let options = if closing {
            StopRecordingOptions { cause: Some(t!("Recording stopped because the panel was closed")), owner_only: true }
        } else {
            StopRecordingOptions::default()
        };
        self.captures.stop_recording(session_id, options)
    }

    pub fn last_recording(&self, session_id: &str) -> Option<DeviceSavedView> {
        self.captures.last_recording(session_id)
    }

    pub fn save_screenshot(&self, session_id: &str) -> LocalFuture<Result<String>> {
        self.captures.save_screenshot(session_id)
    }

    pub fn dismiss_saved(&self, session_id: &str, notice_id: &str) {
        self.captures.dismiss(session_id, notice_id);
    }

    pub fn target(&self, session_id: &str) -> Result<DeviceTarget> {
        let Some(attachment) = self.attachments.borrow().get(session_id).cloned() else { return Err(no_device()) };
        match attachment.status {
            DeviceSessionStatus::Ready => {}
            DeviceSessionStatus::Booting => bail!("The device is still booting."),
            _ => {
                let reasons = [attachment.error_title, attachment.error].into_iter().flatten().filter(|part| !part.is_empty());
                let reasons = reasons.collect::<Vec<_>>().join(". ");
                bail!("The device is not ready: {}.", if reasons.is_empty() { "unknown" } else { &reasons });
            }
        }
        let device_id = attachment.device_id;
        let backend = self.backend(&device_id).ok_or_else(|| Error::msg(t!("Unknown device: {deviceID}", deviceID = &device_id)))?;
        let id = local_id(&device_id).to_owned();
        let device = self.known(&device_id).unwrap_or_else(|| DeviceView {
            id: device_id,
            platform: backend.platform(),
            name: id.clone(),
            detail: None,
            power: DevicePower::Booted,
            reason: None,
            physical: None,
        });
        Ok(DeviceTarget { backend, id, device })
    }

    pub fn open_screen(&self, params: &IndexMap<String, String>, peer: Rc<dyn StreamPeer>) -> LocalFuture<Result<Rc<dyn StreamSession>>> {
        let device_id = params.get("device").map_or("", String::as_str);
        let Some(backend) = self.backend(device_id) else {
            return rt::ready(Err(Error::msg(t!("Unknown device: {deviceID}", deviceID = device_id))));
        };
        let id = local_id(device_id).to_owned();
        let side = |name: &str| clamp_size(params.get(name).map(String::as_str));
        let screen = Rc::new(PeerScreen { peer: peer.clone(), pending: RefCell::default(), waiting_key: Cell::default(), stream: RefCell::default() });
        let opening = backend.clone().screen(&id, Size { width: side("width"), height: side("height") }, screen.clone());
        rt::boxed(async move {
            screen.stream.replace(Some(opening.await?));
            let inputs =
                InputQueue::new(Rc::new(move |input| backend.clone().input(&id, input)), Rc::new(move |message| peer.send_text(&error_notice(message))));
            Ok(Rc::new(ScreenSession { screen, inputs }) as Rc<dyn StreamSession>)
        })
    }

    pub fn close(&self) {
        for stop in self.unwatch.take() {
            stop();
        }
        for backend in &self.init.backends {
            backend.close();
        }
    }

    async fn read(self: &Rc<Self>) -> DevicesValue {
        let (devices, unavailable) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
        join_all(self.init.backends.iter().map(async |backend| {
            let reason = match backend.clone().unavailable().await {
                Ok(None) => match backend.clone().list().await {
                    Ok(found) => {
                        let found = found.into_iter().map(|device| DeviceView { id: format!("{}:{}", backend.scheme(), device.id), ..device });
                        devices.borrow_mut().extend(found);
                        return;
                    }
                    Err(error) => error_message(&error),
                },
                Ok(Some(reason)) => reason,
                Err(error) => error_message(&error),
            };
            unavailable.borrow_mut().push(DevicesUnavailable { platform: backend.platform(), reason });
        }))
        .await;
        let (mut devices, mut unavailable) = (devices.into_inner(), unavailable.into_inner());
        for device in &mut devices {
            if device.power == DevicePower::Shutdown && self.boots.borrow().contains_key(&device.id) {
                device.power = DevicePower::Booting;
            }
        }
        let collator = Collator::new(None, true);
        devices.sort_by(|left, right| compare_devices(&collator, left, right));
        unavailable.sort_by_key(|entry| platform_order(entry.platform));
        self.devices.replace(devices);
        self.unavailable.replace(unavailable);
        let value = self.list();
        (self.init.publish)(DEVICES_TOPIC, &json::to_value(&value));
        self.follow();
        for session_id in self.attached_sessions() {
            self.publish_session(&session_id);
        }
        value
    }

    fn follow(&self) {
        for attachment in self.attachments.borrow_mut().values_mut() {
            let device = self.known(&attachment.device_id);
            let usable = device.as_ref().is_some_and(|device| device.power != DevicePower::Blocked);
            if attachment.status == DeviceSessionStatus::Ready && !usable {
                attachment.status = DeviceSessionStatus::Failed;
                attachment.lost = true;
                attachment.error_title = Some(t!("Lost connection to the device"));
                attachment.error = Some(
                    device
                        .and_then(|device| device.reason)
                        .unwrap_or_else(|| t!("The device disappeared from the list. Plug it back in or turn on wireless debugging and it shows up again.")),
                );
            } else if let Some(device) = device {
                if attachment.lost && device.power == DevicePower::Booted {
                    *attachment = Attachment::new(&attachment.device_id, DeviceSessionStatus::Ready, device);
                } else {
                    attachment.device = Some(device);
                }
            }
        }
    }

    fn boot(self: &Rc<Self>, device_id: &str, backend: Rc<dyn DeviceBackend>) -> Deferred<Result<()>> {
        if let Some(known) = self.boots.borrow().get(device_id) {
            return known.clone();
        }
        let (center, id, booting) = (self.clone(), device_id.to_owned(), backend.boot(local_id(device_id)));
        let boot = rt::start(async move {
            let booted = rt::caught(booting).await.flatten();
            center.boots.borrow_mut().shift_remove(&id);
            drop(center.refresh());
            booted
        });
        self.boots.borrow_mut().insert(device_id.to_owned(), boot.clone());
        drop(self.refresh());
        boot
    }

    fn resolve(&self, query: Option<&str>) -> Result<DeviceView> {
        let usable = self.devices.borrow();
        if usable.is_empty() {
            let unavailable = self.unavailable.borrow();
            let reasons = unavailable.iter().map(|entry| format!(" {}: {}", entry.platform.as_str(), entry.reason));
            bail!("No emulator, simulator or connected Android device is available.{}", reasons.collect::<String>());
        }
        let is_booted = |device: &&DeviceView| device.power == DevicePower::Booted;
        let text = query.map_or("", text::trim);
        if text.is_empty() {
            let booted: Vec<&DeviceView> = usable.iter().filter(is_booted).collect();
            return match booted.as_slice() {
                [only] => Ok((*only).clone()),
                [] => bail!("Name the device to attach. Available: {}", describe_all(usable.iter())),
                _ => bail!("Name the device to attach. Booted: {}", describe_all(booted.into_iter())),
            };
        }
        let suffix = format!(":{text}");
        if let Some(exact) = usable.iter().find(|device| device.id == text || device.id.ends_with(&suffix)) {
            return Ok(exact.clone());
        }
        let pick = |matches: &dyn Fn(&DeviceView) -> bool| {
            let matching = || usable.iter().filter(|device| matches(device));
            matching().find(is_booted).or_else(|| matching().next()).cloned()
        };
        let lower = text.to_lowercase();
        let named = |device: &DeviceView| {
            let full = format!("{} {}", device.name, device.detail.as_deref().unwrap_or_default()).to_lowercase();
            device.name.to_lowercase() == lower || text::trim(&full) == lower
        };
        pick(&|device| device.platform.as_str() == lower)
            .or_else(|| pick(&named))
            .or_else(|| pick(&|device| device.name.to_lowercase().contains(&lower)))
            .ok_or_else(|| Error::msg(format!("No device matches \"{text}\". Available: {}", describe_all(usable.iter()))))
    }

    fn backend(&self, device_id: &str) -> Option<Rc<dyn DeviceBackend>> {
        let scheme = device_id.split_once(':').map_or_else(|| text::slice(device_id, 0, -1), |(scheme, _)| scheme);
        self.init.backends.iter().find(|backend| backend.scheme() == scheme).cloned()
    }

    fn known(&self, device_id: &str) -> Option<DeviceView> {
        self.devices.borrow().iter().find(|device| device.id == device_id).cloned()
    }

    fn device_of(&self, session_id: &str) -> Option<String> {
        self.attachments.borrow().get(session_id).map(|attachment| attachment.device_id.clone())
    }

    fn attached_sessions(&self) -> Vec<String> {
        self.attachments.borrow().keys().cloned().collect()
    }

    fn set_attachment(&self, session_id: &str, attachment: Attachment) {
        if self.device_of(session_id).as_deref() != Some(&attachment.device_id) {
            return;
        }
        self.attachments.borrow_mut().insert(session_id.to_owned(), attachment);
        self.publish_session(session_id);
    }

    fn publish_session(&self, session_id: &str) {
        (self.init.publish)(&device_session_topic(session_id), &json::to_value(self.session(session_id)));
    }

    fn publish_device(&self, device_id: &str) {
        for session_id in self.attached_sessions() {
            if self.device_of(&session_id).as_deref() == Some(device_id) {
                self.publish_session(&session_id);
            }
        }
    }
}

fn error_notice(message: &str) -> String {
    json::stringify(&ScreenNotice::Error { message: message.to_owned() })
}

struct PeerScreen {
    peer: Rc<dyn StreamPeer>,
    pending: RefCell<Option<Bytes>>,
    waiting_key: Cell<bool>,
    stream: RefCell<Option<Rc<dyn ScreenStream>>>,
}

impl PeerScreen {
    fn stream(&self) -> Option<Rc<dyn ScreenStream>> {
        self.stream.borrow().clone()
    }
}

impl ScreenSink for PeerScreen {
    fn frame(&self, bytes: Bytes, droppable: bool) {
        if droppable {
            if self.peer.buffered() > RAW_BACKLOG {
                self.pending.replace(Some(bytes));
                return;
            }
            self.pending.take();
            self.peer.send(bytes);
            return;
        }
        let tag = bytes.first().copied();
        if self.waiting_key.get() {
            if tag == Some(SCREEN_TAG.delta) {
                return;
            }
            if tag == Some(SCREEN_TAG.key) {
                self.waiting_key.set(false);
            }
        } else if tag == Some(SCREEN_TAG.delta) && self.peer.buffered() > VIDEO_BACKLOG {
            self.waiting_key.set(true);
            if let Some(stream) = self.stream() {
                stream.keyframe();
            }
            return;
        }
        self.peer.send(bytes);
    }

    fn notice(&self, notice: ScreenNotice) {
        self.peer.send_text(&json::stringify(&notice));
    }

    fn end(&self, error: Option<&str>) {
        if let Some(error) = error {
            self.peer.send_text(&error_notice(error));
        }
        self.peer.close(error);
    }
}

struct ScreenSession {
    screen: Rc<PeerScreen>,
    inputs: Rc<InputQueue>,
}

impl StreamSession for ScreenSession {
    fn message(&self, text: &str) {
        if let Some(input) = parse_screen_input(text) {
            self.inputs.push(input);
        }
    }

    fn drain(&self) {
        let frame = self.screen.pending.take();
        if let Some(frame) = frame {
            self.screen.peer.send(frame);
        }
    }

    fn close(&self) {
        if let Some(stream) = self.screen.stream() {
            stream.close();
        }
    }
}

fn local_id(device_id: &str) -> &str {
    device_id.split_once(':').map_or(device_id, |(_, local)| local)
}

fn describe(device: &DeviceView) -> String {
    let detail = device.detail.as_ref().map(|detail| format!(" ({detail})")).unwrap_or_default();
    let reason = device.reason.as_ref().map(|reason| format!(": {reason}")).unwrap_or_default();
    format!("{}{detail} [{}, {}{reason}]", device.name, device.id, device.power.as_str())
}

fn describe_all<'a>(devices: impl Iterator<Item = &'a DeviceView>) -> String {
    devices.take(NAMED_DEVICES).map(describe).collect::<Vec<_>>().join("; ")
}

fn clamp_size(value: Option<&str>) -> f64 {
    let number = value.map_or(f64::NAN, num::parse);
    if number.is_finite() && number >= 64.0 { num::round(number).min(4096.0) } else { 800.0 }
}

pub type RunInput = Rc<dyn Fn(ScreenInput) -> LocalFuture<Result<()>>>;

pub struct InputQueue {
    run: RunInput,
    fail: Rc<dyn Fn(&str)>,
    queue: RefCell<VecDeque<ScreenInput>>,
    running: Cell<bool>,
    last_error: RefCell<Option<String>>,
}

impl InputQueue {
    pub fn new(run: RunInput, fail: Rc<dyn Fn(&str)>) -> Rc<Self> {
        Rc::new(InputQueue { run, fail, queue: RefCell::default(), running: Cell::default(), last_error: RefCell::default() })
    }

    pub fn push(self: &Rc<Self>, input: ScreenInput) {
        {
            let mut queue = self.queue.borrow_mut();
            match queue.back_mut() {
                Some(last) if is_move(last) && is_move(&input) => *last = input,
                _ => queue.push_back(input),
            }
        }
        if self.running.replace(true) {
            return;
        }
        let (queue, mut running) = (self.clone(), self.next());
        rt::spawn(async move {
            while let Some(run) = running {
                queue.report(rt::caught(run).await.flatten());
                running = queue.next();
            }
        });
    }

    fn next(&self) -> Option<LocalFuture<Result<()>>> {
        let input = self.queue.borrow_mut().pop_front();
        self.running.set(input.is_some());
        input.map(|input| (self.run)(input))
    }

    fn report(&self, done: Result<()>) {
        let message = done.err().map(|error| error_message(&error));
        let known = self.last_error.replace(message.clone());
        if let Some(message) = message.filter(|message| known.as_ref() != Some(message)) {
            (self.fail)(&message);
        }
    }
}

fn is_move(input: &ScreenInput) -> bool {
    matches!(input, ScreenInput::Touch { phase: ScreenTouchPhase::Move, .. })
}
