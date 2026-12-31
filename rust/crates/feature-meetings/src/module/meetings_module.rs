use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs::Metadata;
use std::rc::{Rc, Weak};
use std::time::{SystemTime, UNIX_EPOCH};

use jskit::rt::{self, Deferred, LocalFuture, Timer, boxed, ready};
use jskit::time::{iso, now_ms};
use jskit::{Error, Result, Value, bail, json};
use server_data::sys;
use shared_base::{describe_error, last_path_component, local_day_time, new_id, nfc, t};
use shared_protocol::{
    Intent, MeetingDeleteReply, MeetingDetail, MeetingDocumentKind, MeetingDocumentReply, MeetingImportReply, MeetingItemRow, MeetingLevelEvent,
    MeetingReprocessReply, MeetingStartReply, MeetingStatus, MeetingStopReply, MeetingsHealthValue, MeetingsListValue, MeetingsSessionValue, RecordingClock,
    RecordingPhase, intents,
};

use super::cli_operations::{CenterWork, MeetingCliHost, OperationHandler, checked_handler, register_meeting_cli_operations};
use super::level_throttle::{LevelThrottle, LevelThrottleInit};
use super::presentation::{diarization_status, list_rows, meeting_detail, recording_health, row_model};
use super::recording_health::{RecordingHealthInit, RecordingHealthMonitor};
use super::recording_prompt::{RecordingPrompt, TakenPrompt};
use super::search::{MeetingHit, MeetingRank, SearchOptions, search_value};
use crate::async_stream::AsyncStream;
use crate::audio_tools::is_importable;
use crate::call_detector::{detection_origin, suggested_title};
use crate::meeting::Meeting;
use crate::meeting_assembly::MeetingServices;
use crate::meeting_center::{FinishedRecording, ImportedRecording, MeetingCenter};
use crate::meeting_document::MeetingDocument;
use crate::ports::RecordingLevels;
use crate::scheduled_meeting::ScheduledMeeting;
use crate::url_paths::deleting_path_extension;

pub const MEETINGS_LIST_TOPIC: &str = "meetings.list";
pub const MEETINGS_SESSION_TOPIC: &str = "meetings.session";
pub const MEETINGS_HEALTH_TOPIC: &str = "meetings.health";
pub const MEETINGS_LEVEL_EVENT: &str = "meetings.level";

const PROCESSING_POLL_MS: u64 = 2000;

pub trait MeetingModuleHost {
    fn publish(&self, topic: &str, value: Value);
    fn emit(&self, topic: &str, value: Value);
    fn intent(&self, name: &str, handler: OperationHandler) -> Result<()>;
    fn cli(&self, name: &str, handler: OperationHandler) -> Result<()>;
    fn reload(&self) -> LocalFuture<()>;

    fn notices(&self) -> Vec<String> {
        Vec::new()
    }

    fn rank(&self, _query: &str, _limit: i64, _rerank: Option<bool>) -> LocalFuture<Result<Option<Vec<MeetingHit>>>> {
        ready(Ok(None))
    }
}

type Meetings = Rc<Vec<Rc<Meeting>>>;

pub struct MeetingsModule {
    host: Rc<dyn MeetingModuleHost>,
    services: RefCell<Option<Rc<MeetingServices>>>,
    meetings: RefCell<Meetings>,

    starting: Cell<bool>,
    finishing: Cell<bool>,
    levels: Rc<LevelThrottle>,
    level_run: Cell<u64>,
    level_iterator: RefCell<Option<Rc<AsyncStream<RecordingLevels>>>>,
    health: Rc<RecordingHealthMonitor>,

    prompt: Rc<RecordingPrompt>,

    row_cache: RefCell<HashMap<*const Meeting, (Weak<Meeting>, MeetingItemRow)>>,
    revisions: RefCell<HashMap<String, i64>>,

    background: RefCell<Vec<Deferred<()>>>,
    poll: RefCell<Option<Timer>>,
    closed: Cell<bool>,
}

fn missing_meeting() -> Error {
    Error::msg(t!("Couldn't find the meeting."))
}

fn since_epoch(time: std::io::Result<SystemTime>) -> i64 {
    time.ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |elapsed| elapsed.as_millis() as i64)
}

fn recorded_at(stats: &Metadata) -> i64 {
    match since_epoch(stats.created()) {
        0 => since_epoch(stats.modified()),
        born => born,
    }
}

fn calling(own: &Weak<MeetingsModule>, call: fn(&MeetingsModule)) -> Rc<dyn Fn()> {
    let own = own.clone();
    Rc::new(move || {
        if let Some(own) = own.upgrade() {
            call(&own);
        }
    })
}

impl MeetingsModule {
    pub fn new(host: Rc<dyn MeetingModuleHost>) -> Result<Rc<Self>> {
        let module = Rc::new_cyclic(|own: &Weak<MeetingsModule>| {
            let emitter = host.clone();
            MeetingsModule {
                host,
                services: RefCell::default(),
                meetings: RefCell::default(),
                starting: Cell::default(),
                finishing: Cell::default(),
                levels: LevelThrottle::new(LevelThrottleInit {
                    emit: Rc::new(move |level: f64| emitter.emit(MEETINGS_LEVEL_EVENT, json::to_value(MeetingLevelEvent { level: level.into() }))),
                    now: None,
                    set_timer: None,
                }),
                level_run: Cell::default(),
                level_iterator: RefCell::default(),
                health: RecordingHealthMonitor::new(RecordingHealthInit { on_change: calling(own, MeetingsModule::publish_health), now: None, every: None }),
                prompt: RecordingPrompt::new(calling(own, MeetingsModule::publish_session)),
                row_cache: RefCell::default(),
                revisions: RefCell::default(),
                background: RefCell::default(),
                poll: RefCell::default(),
                closed: Cell::default(),
            }
        });
        module.register_intents()?;
        register_meeting_cli_operations(Rc::new(CliHost(module.clone())))?;
        Ok(module)
    }

    pub fn is_recording(&self) -> bool {
        self.starting.get() || self.finishing.get() || self.services().is_some_and(|services| services.center.is_recording())
    }

    pub fn is_processing(&self) -> bool {
        !self.background.borrow().is_empty()
    }

    pub async fn settled(&self) {
        loop {
            let runs = self.background.borrow().clone();
            if runs.is_empty() {
                return;
            }
            for run in runs {
                run.wait().await;
            }
        }
    }

    pub fn install(&self, next: Rc<MeetingServices>) {
        let previous = self.services();
        if previous.as_ref().is_some_and(|previous| Rc::ptr_eq(previous, &next)) {
            return;
        }
        if let Some(previous) = previous {
            previous.call_detector.stop();
        }
        self.services.replace(Some(next.clone()));
        self.prompt.watch(&next.call_detector);
    }

    pub async fn bootstrapped(&self) -> Result<()> {
        let Some(services) = self.services() else { return Ok(()) };
        services.center.recover_interrupted_meetings().await?;
        services.center.backfill_transcript_segments().await
    }

    pub async fn reload(&self) -> Result<()> {
        let Some(services) = self.services() else { return Ok(()) };
        let meetings = services.center.meetings().await?;
        self.meetings.replace(meetings.clone());
        self.row_cache.borrow_mut().retain(|_, (meeting, _)| meeting.strong_count() > 0);
        self.host.publish(MEETINGS_LIST_TOPIC, json::to_value(self.list_value(&meetings)));
        self.publish_session();
        Ok(())
    }

    pub async fn client_quitting(self: &Rc<Self>) -> Result<()> {
        if self.services().is_some_and(|services| services.center.is_recording()) {
            self.stop_recording().await?;
        }
        Ok(())
    }

    pub fn shutdown(&self) {
        self.closed.set(true);
        self.stop_levels();
        self.prompt.stop();
        if let Some(services) = self.services() {
            services.call_detector.stop();
        }
        self.stop_poll();
    }

    pub fn offer_scheduled(&self, meeting: Option<ScheduledMeeting>) {
        self.prompt.offer_scheduled(meeting);
    }

    pub async fn all_meetings(&self) -> Result<Option<Meetings>> {
        match self.services() {
            Some(services) => services.center.meetings().await.map(Some),
            None => Ok(None),
        }
    }

    fn services(&self) -> Option<Rc<MeetingServices>> {
        self.services.borrow().clone()
    }

    fn center(&self) -> Option<Rc<MeetingCenter>> {
        self.services.borrow().as_ref().map(|services| services.center.clone())
    }

    fn ranking(&self) -> MeetingRank {
        let host = self.host.clone();
        Rc::new(move |query, limit, rerank| host.rank(query, limit, rerank))
    }

    fn list_value(&self, meetings: &[Rc<Meeting>]) -> MeetingsListValue {
        MeetingsListValue { rows: list_rows(meetings, |meeting| self.row(meeting), None), count: meetings.len() as i64 }
    }

    fn row(&self, meeting: &Rc<Meeting>) -> MeetingItemRow {
        if let Some((_, row)) = self.row_cache.borrow().get(&Rc::as_ptr(meeting)) {
            return row.clone();
        }
        let rev = {
            let mut revisions = self.revisions.borrow_mut();
            let rev = revisions.entry(meeting.id.clone()).or_default();
            *rev += 1;
            *rev
        };
        let row = row_model(meeting, rev);
        self.row_cache.borrow_mut().insert(Rc::as_ptr(meeting), (Rc::downgrade(meeting), row.clone()));
        row
    }

    fn find(&self, id: &str) -> Option<Rc<Meeting>> {
        self.meetings.borrow().iter().find(|meeting| meeting.id == id).cloned()
    }

    fn phase(&self, center: &MeetingCenter) -> RecordingPhase {
        if self.finishing.get() {
            RecordingPhase::Finishing
        } else if self.starting.get() {
            RecordingPhase::Starting
        } else if !center.is_recording() {
            RecordingPhase::Idle
        } else if center.is_paused() {
            RecordingPhase::Paused
        } else {
            RecordingPhase::Recording
        }
    }

    fn publish_session(&self) {
        let Some(services) = self.services().filter(|_| !self.closed.get()) else { return };
        let phase = self.phase(&services.center);
        let pause = services.center.recording_pause();
        let recording = self.meetings.borrow().iter().find(|meeting| phase != RecordingPhase::Idle && meeting.status == MeetingStatus::Recording).cloned();
        let value = MeetingsSessionValue {
            phase,
            recording: recording.map(|recording| RecordingClock {
                meeting_id: recording.id.clone(),
                title: recording.title.clone(),
                started_at: recording.started_at.as_ref().unwrap_or(&recording.scheduled_at).clone(),
                paused_seconds: pause.accumulated.into(),
                paused_since: pause.since.map(iso),
            }),
            prompt: self.prompt.value(self.is_recording()),
            model_ready: (services.model_ready)(),
            diarization: Some(diarization_status(&services.diarization)),
            notices: self.host.notices(),
        };
        self.host.publish(MEETINGS_SESSION_TOPIC, json::to_value(value));
        self.publish_health();
    }

    fn publish_health(&self) {
        let Some(services) = self.services().filter(|_| !self.closed.get()) else { return };
        let recording = recording_health(self.phase(&services.center), self.health.state());
        self.host.publish(MEETINGS_HEALTH_TOPIC, json::to_value(MeetingsHealthValue { recording }));
    }

    async fn start_recording(self: &Rc<Self>, from_prompt: bool) -> Result<MeetingStartReply> {
        let Some(services) = self.services().filter(|_| !self.is_recording()) else { return Ok(MeetingStartReply::default()) };
        let TakenPrompt { call, scheduled } = self.prompt.take(from_prompt);
        self.starting.set(true);
        services.call_detector.set_suppressed(true);
        self.publish_session();
        let title = scheduled
            .map(|scheduled| scheduled.title)
            .or_else(|| call.as_ref().map(|call| suggested_title(call).to_owned()))
            .unwrap_or_else(|| t!("Meeting {localDayTime}", localDayTime = local_day_time(now_ms())));
        let meeting = match services.center.start_adhoc_recording(&title, call.as_ref().map(detection_origin)).await {
            Ok(meeting) => meeting,
            Err(error) => {
                services.call_detector.set_suppressed(false);
                self.starting.set(false);
                self.host.reload().await;
                return Err(Error::msg(t!("Couldn't start recording: {error}", error = describe_error(&error))));
            }
        };
        self.subscribe_levels(&services);
        self.starting.set(false);
        self.host.reload().await;
        Ok(MeetingStartReply { meeting_id: Some(meeting.id) })
    }

    fn subscribe_levels(self: &Rc<Self>, services: &MeetingServices) {
        self.stop_levels();
        let Some(levels) = services.recorder.levels() else { return };
        let run = self.level_run.get();
        self.level_iterator.replace(Some(levels.clone()));
        self.health.start();
        let own = Rc::downgrade(self);
        services.recorder.on_mic_gave_up(Rc::new(move || {
            if let Some(own) = own.upgrade().filter(|own| own.level_run.get() == run) {
                own.health.mic_gave_up();
            }
        }));
        let own = self.clone();
        rt::spawn(async move {
            loop {
                let next = levels.next().await;
                if run != own.level_run.get() {
                    return;
                }
                let Some(next) = next else {
                    own.health.interrupted();
                    return;
                };
                own.levels.push(next.mic.max(next.system.unwrap_or(0.0)));
                own.health.sample(next);
            }
        });
    }

    fn stop_levels(&self) {
        self.level_run.set(self.level_run.get() + 1);
        if let Some(iterator) = self.level_iterator.take() {
            iterator.r#return();
        }
        self.levels.stop();
        self.health.stop();
    }

    async fn set_paused(&self, paused: bool) -> Result<()> {
        let Some(center) = self.center().filter(|center| center.is_recording()) else { return Ok(()) };
        if paused {
            center.pause_recording(None);
        } else {
            center.resume_recording(None);
        }
        self.host.reload().await;
        Ok(())
    }

    fn retry_mic(&self) {
        let Some(services) = self.services().filter(|services| services.center.is_recording()) else { return };
        services.recorder.retry_mic();
        self.health.retrying();
    }

    async fn stop_recording(self: &Rc<Self>) -> Result<MeetingStopReply> {
        let Some(services) = self.services().filter(|_| !self.finishing.get()) else { return Ok(MeetingStopReply::default()) };
        self.finishing.set(true);
        self.publish_session();
        self.stop_levels();
        let finished = rt::caught(services.center.finish_recording(None)).await.flatten();
        services.call_detector.set_suppressed(false);
        self.finishing.set(false);
        self.host.reload().await;
        let finished = finished.map_err(|failure| Error::msg(t!("Couldn't stop recording: {failure}", failure = describe_error(&failure))))?;
        let Some(finished) = finished else { return Ok(MeetingStopReply::default()) };
        let meeting_id = finished.meeting.id.clone();
        self.process(services.center.clone(), finished);
        Ok(MeetingStopReply { meeting_id: Some(meeting_id) })
    }

    fn process(self: &Rc<Self>, center: Rc<MeetingCenter>, finished: FinishedRecording) {
        let run = Deferred::new();
        self.background.borrow_mut().push(run.clone());
        self.start_poll();
        let own = self.clone();
        rt::spawn(async move {
            let _ = rt::caught(center.process_recording(finished)).await;
            own.host.reload().await;
            own.background.borrow_mut().retain(|other| !other.same(&run));
            if !own.is_processing() {
                own.stop_poll();
            }
            run.resolve(());
        });
    }

    fn start_poll(self: &Rc<Self>) {
        let own = Rc::downgrade(self);
        self.poll.borrow_mut().get_or_insert_with(|| {
            rt::set_interval(PROCESSING_POLL_MS, move || {
                if let Some(own) = own.upgrade() {
                    rt::spawn(async move {
                        let _ = own.reload().await;
                    });
                }
            })
        });
    }

    fn stop_poll(&self) {
        if let Some(poll) = self.poll.take() {
            poll.clear();
        }
    }

    async fn reprocess(self: &Rc<Self>, id: &str, summary_only: Option<bool>, normalize: bool) -> Result<MeetingReprocessReply> {
        let Some(center) = self.center() else { return Ok(MeetingReprocessReply { started: false }) };
        let Some(prepared) = center.prepare_reprocess(id, summary_only, normalize).await? else {
            return Ok(MeetingReprocessReply { started: false });
        };
        self.host.reload().await;
        self.process(center, prepared);
        Ok(MeetingReprocessReply { started: true })
    }

    async fn import_file(self: &Rc<Self>, path: String) -> Result<MeetingImportReply> {
        let Some(services) = self.services() else { bail!("{}", t!("The app is still starting up. Try again in a moment.")) };
        if !is_importable(&path) {
            bail!("{}", t!("You can only import audio or video files."));
        }
        let Some(stats) = sys::stat(&path).ok().filter(Metadata::is_file) else { bail!("{}", t!("Couldn't find the file.")) };
        let id = new_id();
        let mic_path = services.audio_tools.import_track(&path, &id).await?;
        let duration = services.probe.duration(Some(&mic_path)).await?;
        let imported = ImportedRecording {
            id: id.clone(),
            title: nfc(&deleting_path_extension(last_path_component(&path))),
            mic_path,
            started_at: recorded_at(&stats),
            source: path,
            duration,
        };
        let finished = services.center.create_imported(imported).await?;
        self.host.reload().await;
        self.process(services.center.clone(), finished);
        Ok(MeetingImportReply { meeting_id: id })
    }

    async fn act(&self, run: CenterWork) -> Result<()> {
        let Some(center) = self.center() else { return Ok(()) };
        let done = run(center).await;
        self.host.reload().await;
        done
    }

    async fn delete_meeting(&self, id: String) -> Result<MeetingDeleteReply> {
        let target = id.clone();
        self.act(Box::new(move |center| boxed(async move { center.delete_meeting(&target).await }))).await?;
        Ok(MeetingDeleteReply { deleted: self.find(&id).is_none() })
    }

    async fn detail(&self, id: &str) -> Result<MeetingDetail> {
        let meetings = self.all_meetings().await?.unwrap_or_default();
        meetings.iter().find(|meeting| meeting.id == id).map(|meeting| meeting_detail(meeting)).ok_or_else(missing_meeting)
    }

    fn document(&self, id: &str, kind: MeetingDocumentKind) -> Result<MeetingDocumentReply> {
        let meeting = self.find(id).ok_or_else(missing_meeting)?;
        let text = match kind {
            MeetingDocumentKind::Summary => meeting.summary.clone(),
            MeetingDocumentKind::Transcript => MeetingDocument::transcript_text(&meeting),
            MeetingDocumentKind::Markdown => MeetingDocument::markdown(&meeting),
        };
        Ok(MeetingDocumentReply { text, file_name: MeetingDocument::file_name(&meeting) })
    }

    async fn search(self: &Rc<Self>, query: &str, rerank: bool) -> MeetingsListValue {
        let meetings = self.meetings.borrow().clone();
        let own = self.clone();
        search_value(&meetings, query, SearchOptions { rank: self.ranking(), rerank, row: Rc::new(move |meeting| own.row(meeting)) }).await
    }

    fn register<I: Intent>(&self, handler: impl AsyncFn(I::Args) -> Result<I::Result> + 'static) -> Result<()> {
        self.host.intent(I::NAME, checked_handler(I::NAME, I::schema().unwrap_or_else(zodlite::unknown), handler))
    }

    fn register_intents(self: &Rc<Self>) -> Result<()> {
        let own = self.clone();
        self.register::<intents::MeetingsDetail>(async move |args| own.detail(&args.id).await)?;
        let own = self.clone();
        self.register::<intents::MeetingsSearch>(async move |args| Ok(own.search(&args.query, args.rerank != Some(false)).await))?;
        let own = self.clone();
        self.register::<intents::MeetingsDocument>(async move |args| own.document(&args.id, args.kind))?;

        let own = self.clone();
        self.register::<intents::MeetingsStart>(async move |args| own.start_recording(args.from_prompt == Some(true)).await)?;
        let own = self.clone();
        self.register::<intents::MeetingsPause>(async move |_| own.set_paused(true).await)?;
        let own = self.clone();
        self.register::<intents::MeetingsResume>(async move |_| own.set_paused(false).await)?;
        let own = self.clone();
        self.register::<intents::MeetingsStop>(async move |_| own.stop_recording().await)?;
        let own = self.clone();
        self.register::<intents::MeetingsRetryMic>(async move |_| {
            own.retry_mic();
            Ok(())
        })?;
        let own = self.clone();
        self.register::<intents::MeetingsDismissPrompt>(async move |_| {
            own.prompt.dismiss();
            Ok(())
        })?;

        let own = self.clone();
        self.register::<intents::MeetingsReprocess>(async move |args| own.reprocess(&args.id, args.summary_only, args.normalize == Some(true)).await)?;
        let own = self.clone();
        self.register::<intents::MeetingsImport>(async move |args| own.import_file(args.path).await)?;
        let own = self.clone();
        self.register::<intents::MeetingsRename>(async move |args| {
            own.act(Box::new(move |center| boxed(async move { center.rename_meeting(&args.id, &args.title).await }))).await
        })?;
        let own = self.clone();
        self.register::<intents::MeetingsRenameSpeaker>(async move |args| {
            own.act(Box::new(move |center| boxed(async move { center.rename_speaker(&args.id, &args.label, &args.name).await }))).await
        })?;
        let own = self.clone();
        self.register::<intents::MeetingsDelete>(async move |args| own.delete_meeting(args.id).await)
    }
}

struct CliHost(Rc<MeetingsModule>);

impl MeetingCliHost for CliHost {
    fn register(&self, name: &str, handler: OperationHandler) -> Result<()> {
        self.0.host.cli(name, handler)
    }

    fn center(&self) -> Option<Rc<MeetingCenter>> {
        self.0.center()
    }

    fn rank(&self) -> MeetingRank {
        self.0.ranking()
    }

    fn act(&self, run: CenterWork) -> LocalFuture<Result<()>> {
        let own = self.0.clone();
        boxed(async move { own.act(run).await })
    }

    fn delete_meeting(&self, id: &str) -> LocalFuture<Result<MeetingDeleteReply>> {
        let (own, id) = (self.0.clone(), id.to_owned());
        boxed(async move { own.delete_meeting(id).await })
    }
}
