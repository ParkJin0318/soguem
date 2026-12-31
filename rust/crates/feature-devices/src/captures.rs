use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::regex::{RegexExt, js};
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Error, Result, bail, text, time};
use server_data::sys;
use shared_base::{error_message, new_id, pad2, t, to_iso};
use shared_protocol::protocol::devices::{DeviceRecordingView, DeviceSavedTone, DeviceSavedView};

use crate::backend::{DeviceRecording, held};
use crate::device_center::DeviceTarget;

pub struct CaptureDeskInit {
    pub target: Rc<dyn Fn(&str) -> Result<DeviceTarget>>,
    pub device_of: Rc<dyn Fn(&str) -> Option<String>>,
    pub publish_device: Rc<dyn Fn(&str)>,
    pub publish_session: Rc<dyn Fn(&str)>,
    pub downloads: Option<Rc<dyn Fn() -> String>>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

struct ActiveRecording {
    device_id: String,
    owner: String,
    name: String,
    started_at: Cell<i64>,
    starting: Deferred<Result<Rc<dyn DeviceRecording>>>,
    finishing: RefCell<Option<Deferred<Result<RecordingOutcome>>>>,
    audience: RefCell<IndexSet<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecordingOutcome {
    pub files: Vec<String>,
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StopRecordingOptions {
    pub cause: Option<String>,
    pub owner_only: bool,
}

pub fn capture_stem(device: &str, at: i64) -> String {
    let safe = js(r#"[/\\:*?"<>|]+"#, "g").replace_with(device, |_| "-".to_owned());
    let spaced = js(r"\s+", "g").replace_with(&safe, |_| " ".to_owned());
    let name = Some(text::trim(&spaced)).filter(|name| !name.is_empty()).unwrap_or("device");
    let at = time::here(at);
    let date = format!("{}{}{}", at.year(), pad2(at.month()), pad2(at.day()));
    format!("{name}-{date}-{}{}{}", pad2(at.hour()), pad2(at.minute()), pad2(at.second()))
}

pub fn unique_path(folder: &str, stem: &str, extension: &str) -> String {
    for index in 1..1000 {
        let number = if index == 1 { String::new() } else { format!(" {index}") };
        let path = sys::join(&[folder, &format!("{stem}{number}{extension}")]);
        if !sys::exists(&path) {
            return path;
        }
    }
    sys::join(&[folder, &format!("{stem}-{}{extension}", time::now_ms())])
}

fn joined<'a>(parts: impl IntoIterator<Item = Option<&'a str>>) -> String {
    parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")
}

#[derive(Clone, Copy, PartialEq)]
enum NoticeKind {
    Recording,
    Screenshot,
}

struct Notice {
    tone: DeviceSavedTone,
    title: String,
    detail: String,
    path: Option<String>,
}

pub struct CaptureDesk {
    init: CaptureDeskInit,
    recordings: RefCell<IndexMap<String, Rc<ActiveRecording>>>,
    notices: RefCell<IndexMap<String, (DeviceSavedView, NoticeKind)>>,
    capturing: RefCell<IndexSet<String>>,
}

impl CaptureDesk {
    pub fn new(init: CaptureDeskInit) -> Rc<Self> {
        Rc::new(CaptureDesk { init, recordings: RefCell::default(), notices: RefCell::default(), capturing: RefCell::default() })
    }

    pub fn recording(&self, device_id: Option<&str>) -> Option<DeviceRecordingView> {
        let recordings = self.recordings.borrow();
        let active = recordings.get(device_id?)?;
        Some(DeviceRecordingView { started_at: to_iso(active.started_at.get()), saving: active.finishing.borrow().is_some() })
    }

    pub fn notice(&self, session_id: &str) -> Option<DeviceSavedView> {
        self.notices.borrow().get(session_id).map(|(view, _)| view.clone())
    }

    pub fn is_capturing(&self, session_id: &str) -> bool {
        self.capturing.borrow().contains(session_id)
    }

    pub fn start_recording(self: &Rc<Self>, session_id: &str) -> LocalFuture<Result<()>> {
        match self.begin(session_id) {
            Ok(active) => {
                let (desk, session_id) = (self.clone(), session_id.to_owned());
                held(async move { desk.begun(&active, session_id).await })
            }
            Err(error) => rt::ready(Err(error)),
        }
    }

    fn begin(&self, session_id: &str) -> Result<Rc<ActiveRecording>> {
        let target = (self.init.target)(session_id)?;
        let device_id = target.device.id;
        if self.recordings.borrow().contains_key(&device_id) {
            bail!("{}", t!("This device is already recording."));
        }
        let recording = target.backend.record(&target.id);
        let active = Rc::new(ActiveRecording {
            device_id: device_id.clone(),
            owner: session_id.to_owned(),
            name: target.device.name,
            started_at: Cell::new(self.now()),
            starting: rt::start(async move { rt::caught(recording).await.flatten() }),
            finishing: RefCell::default(),
            audience: RefCell::new(IndexSet::from([session_id.to_owned()])),
        });
        self.recordings.borrow_mut().insert(device_id.clone(), active.clone());
        self.notices.borrow_mut().shift_remove(session_id);
        (self.init.publish_device)(&device_id);
        Ok(active)
    }

    async fn begun(self: &Rc<Self>, active: &Rc<ActiveRecording>, session_id: String) -> Result<()> {
        let recording = match active.starting.wait().await {
            Ok(recording) => recording,
            Err(error) => {
                self.forget(active);
                return Err(error);
            }
        };
        active.started_at.set(self.now());
        (self.init.publish_device)(&active.device_id);
        let (desk, active) = (self.clone(), active.clone());
        rt::spawn(async move {
            let reason = recording.ended().wait().await;
            if desk.is_active(&active) && active.finishing.borrow().is_none() {
                desk.finish(&active, &session_id, Some(reason));
            }
        });
        Ok(())
    }

    pub fn stop_recording(self: &Rc<Self>, session_id: &str, options: StopRecordingOptions) -> LocalFuture<Result<Option<RecordingOutcome>>> {
        let active = (self.init.device_of)(session_id).and_then(|device_id| self.recordings.borrow().get(&device_id).cloned());
        let Some(active) = active.filter(|active| !options.owner_only || active.owner == session_id) else {
            return rt::ready(Ok(None));
        };
        let finishing = self.finish(&active, session_id, options.cause);
        rt::boxed(async move { finishing.wait().await.map(Some) })
    }

    pub fn stop_device(self: &Rc<Self>, device_id: &str, cause: String, owner: Option<&str>) -> LocalFuture<()> {
        let active = self.recordings.borrow().get(device_id).cloned();
        let Some(active) = active.filter(|active| owner.is_none_or(|owner| active.owner == owner)) else {
            return rt::ready(());
        };
        let finishing = self.finish(&active, &active.owner, Some(cause));
        rt::boxed(async move {
            let _ = finishing.wait().await;
        })
    }

    pub fn last_recording(&self, session_id: &str) -> Option<DeviceSavedView> {
        let notices = self.notices.borrow();
        notices.get(session_id).filter(|(_, kind)| *kind == NoticeKind::Recording).map(|(view, _)| view.clone())
    }

    pub fn save_screenshot(self: &Rc<Self>, session_id: &str) -> LocalFuture<Result<String>> {
        if !self.capturing.borrow_mut().insert(session_id.to_owned()) {
            return rt::ready(Err(Error::msg(t!("Already saving a screenshot."))));
        }
        (self.init.publish_session)(session_id);
        let (desk, session_id) = (self.clone(), session_id.to_owned());
        held(async move {
            let saved = rt::caught(desk.shoot(&session_id)).await.flatten();
            let notice = match &saved {
                Ok(path) => Notice {
                    tone: DeviceSavedTone::Success,
                    title: t!("Screenshot saved"),
                    detail: t!("Downloads · {path}", path = sys::basename(path)),
                    path: Some(path.clone()),
                },
                Err(error) => Notice { tone: DeviceSavedTone::Error, title: t!("Couldn't save the screenshot"), detail: error_message(error), path: None },
            };
            desk.notify(&session_id, NoticeKind::Screenshot, &notice);
            desk.capturing.borrow_mut().shift_remove(&session_id);
            (desk.init.publish_session)(&session_id);
            saved
        })
    }

    async fn shoot(&self, session_id: &str) -> Result<String> {
        let target = (self.init.target)(session_id)?;
        let png = target.backend.capture(&target.id).await?;
        let path = unique_path(&self.folder()?, &capture_stem(&target.device.name, self.now()), ".png");
        sys::write_file(&path, png)?;
        Ok(path)
    }

    pub fn dismiss(&self, session_id: &str, notice_id: &str) {
        if self.notice(session_id).is_none_or(|view| view.id != notice_id) {
            return;
        }
        self.notices.borrow_mut().shift_remove(session_id);
        (self.init.publish_session)(session_id);
    }

    fn finish(self: &Rc<Self>, active: &Rc<ActiveRecording>, requester: &str, cause: Option<String>) -> Deferred<Result<RecordingOutcome>> {
        active.audience.borrow_mut().insert(requester.to_owned());
        if let Some(finishing) = active.finishing.borrow().clone() {
            return finishing;
        }
        let (desk, saving) = (self.clone(), active.clone());
        let finishing = rt::start(async move { desk.save(&saving, cause.as_deref()).await });
        active.finishing.replace(Some(finishing.clone()));
        (self.init.publish_device)(&active.device_id);
        finishing
    }

    async fn save(&self, active: &Rc<ActiveRecording>, cause: Option<&str>) -> Result<RecordingOutcome> {
        let stopped = rt::caught(self.stop(active)).await.flatten();
        let notice = match &stopped {
            Ok(outcome) => {
                let names: Vec<String> = outcome.files.iter().map(|file| sys::basename(file)).collect();
                let place = t!("Downloads · {map}", map = names.join(", "));
                Notice {
                    tone: if cause.is_some() || outcome.note.is_some() { DeviceSavedTone::Warning } else { DeviceSavedTone::Success },
                    title: if outcome.files.len() > 1 { t!("Recording saved in parts") } else { t!("Recording saved") },
                    detail: joined([cause, outcome.note.as_deref(), Some(&place)]),
                    path: outcome.files.first().cloned(),
                }
            }
            Err(error) => Notice {
                tone: DeviceSavedTone::Error,
                title: t!("Couldn't save the recording"),
                detail: joined([cause, Some(&error_message(error))]),
                path: None,
            },
        };
        let audience = active.audience.borrow().clone();
        for session_id in &audience {
            self.notify(session_id, NoticeKind::Recording, &notice);
        }
        self.forget(active);
        let RecordingOutcome { files, note } = stopped?;
        Ok(RecordingOutcome { files, note: Some(joined([cause, note.as_deref()])).filter(|note| !note.is_empty()) })
    }

    async fn stop(&self, active: &ActiveRecording) -> Result<RecordingOutcome> {
        let recording = active.starting.wait().await?;
        let output = unique_path(&self.folder()?, &capture_stem(&active.name, active.started_at.get()), ".mp4");
        let result = recording.stop(&output).await?;
        Ok(RecordingOutcome { files: result.files, note: result.note })
    }

    fn notify(&self, session_id: &str, kind: NoticeKind, notice: &Notice) {
        let view =
            DeviceSavedView { id: new_id(), tone: notice.tone, title: notice.title.clone(), detail: Some(notice.detail.clone()), path: notice.path.clone() };
        self.notices.borrow_mut().insert(session_id.to_owned(), (view, kind));
        (self.init.publish_session)(session_id);
    }

    fn is_active(&self, active: &Rc<ActiveRecording>) -> bool {
        self.recordings.borrow().get(&active.device_id).is_some_and(|known| Rc::ptr_eq(known, active))
    }

    fn forget(&self, active: &Rc<ActiveRecording>) {
        if self.is_active(active) {
            self.recordings.borrow_mut().shift_remove(&active.device_id);
        }
        (self.init.publish_device)(&active.device_id);
    }

    fn now(&self) -> i64 {
        self.init.now.as_ref().map_or_else(time::now_ms, |now| now())
    }

    fn folder(&self) -> Result<String> {
        let folder = match &self.init.downloads {
            Some(downloads) => downloads(),
            None => sys::join(&[&sys::homedir(), "Downloads"]),
        };
        sys::mkdir_all(&folder)?;
        Ok(folder)
    }
}
