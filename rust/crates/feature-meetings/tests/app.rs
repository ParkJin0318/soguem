mod support;

use std::cell::{Cell, RefCell};
use std::fs;
use std::future::Future;
use std::rc::Rc;

use feature_meetings::app::meeting_prompt_window::{PromptWindow, scheduled_prompt_window};
use feature_meetings::app::prompt_scheduler::{MeetingPromptScheduler, PromptSchedulerInit};
use feature_meetings::async_stream::AsyncStream;
use feature_meetings::audio_tools::FfmpegAudioTools;
use feature_meetings::call_detector::{CallDetector, CallDetectorInit};
use feature_meetings::diarization_setup::diarization_setup;
use feature_meetings::install::MeetingsModule;
use feature_meetings::meeting::{Meeting, MeetingOrigin, new_meeting};
use feature_meetings::meeting_assembly::MeetingServices;
use feature_meetings::meeting_center::{MeetingCenter, MeetingCenterInit};
use feature_meetings::module::level_throttle::{LevelThrottle, LevelThrottleInit};
use feature_meetings::module::meetings_module::{MEETINGS_HEALTH_TOPIC, MEETINGS_LEVEL_EVENT, MEETINGS_LIST_TOPIC, MEETINGS_SESSION_TOPIC};
use feature_meetings::ports::{ConferencingWindow, MeetingRecording, MeetingSummarizing, MeetingSummary, RecordedAudio, RecordingLevels, TrackProbing};
use feature_meetings::store::{LocalMeetingStore, MEETING_KIND};
use feature_meetings::transcript_coverage::{TranscriptCoverage, TranscriptGap};
use feature_meetings::transcription::{LocalTranscriptionPipeline, TranscriptionPipelineInit};
use feature_meetings::{MeetingsModuleOptions, install};
use futures::future::join;
use jskit::regex::RegexExt;
use jskit::rt::{self, Deferred, LocalFuture, boxed, ready};
use jskit::time::{from_local, here, now_ms, parse};
use jskit::{Result, Value, bail, json, re};
use serde_json::json;
use server_data::LocalStore;
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices, CalendarSeam, KnowledgeSeam, KnowledgeSource, MeetingsSeam, Parts};
use shared_content::calendar::zoned_calendar::current_time_zone;
use shared_content::{CalendarSchedule, schedule_from_ics};
use shared_protocol::{IntegrationSettings, KnowledgeSearchArgs, KnowledgeSourceName, MeetingStatus};
use soguem_tools::app::protocol::APP_OPERATIONS as CLI;
use soguem_tools::{
    AppKnowledgeDocument, AppKnowledgeHit, AppKnowledgeMode, AppKnowledgePair, AppKnowledgeSearch, AppKnowledgeSync, KnowledgePairsArgs, KnowledgeSyncArgs,
};
use support::{
    CopyingFfmpeg, FakeAnalyzer, FakeCallSignals, FakeProbe, FakeTranscriber, PassthroughMixer, TempFolder, absent_file_probe, at, exists, matches, run, said,
    seg,
};
use unicode_normalization::UnicodeNormalization;

struct FileRecorder {
    directory: Rc<TempFolder>,
    started: RefCell<Vec<String>>,
    stopped: Cell<usize>,
    paused_states: RefCell<Vec<bool>>,
    fail_start: Cell<Option<&'static str>>,
    fail_stop: Cell<Option<&'static str>>,
    gate: RefCell<Option<Deferred<()>>>,
    feed: RefCell<Rc<AsyncStream<RecordingLevels>>>,
}

impl FileRecorder {
    fn new(directory: Rc<TempFolder>) -> Rc<Self> {
        Rc::new(FileRecorder {
            directory,
            started: RefCell::default(),
            stopped: Cell::default(),
            paused_states: RefCell::default(),
            fail_start: Cell::default(),
            fail_stop: Cell::default(),
            gate: RefCell::default(),
            feed: RefCell::new(Rc::new(AsyncStream::new(None))),
        })
    }

    fn hear(&self, mic: f64, system: Option<f64>) {
        let feed = self.feed.borrow().clone();
        feed.r#yield(RecordingLevels { mic, system });
    }

    fn die(&self) {
        let feed = self.feed.borrow().clone();
        feed.finish();
    }
}

struct SharedRecorder(Rc<FileRecorder>);

impl MeetingRecording for SharedRecorder {
    fn start(&self, meeting_id: &str) -> LocalFuture<Result<()>> {
        let (own, meeting_id) = (self.0.clone(), meeting_id.to_owned());
        boxed(async move {
            let gate = own.gate.borrow().clone();
            if let Some(gate) = gate {
                gate.wait().await;
            }
            if let Some(message) = own.fail_start.get() {
                bail!("{message}");
            }
            own.started.borrow_mut().push(meeting_id);
            Ok(())
        })
    }

    fn stop(&self) -> LocalFuture<Result<RecordedAudio>> {
        let own = self.0.clone();
        boxed(async move {
            if let Some(message) = own.fail_stop.get() {
                bail!("{message}");
            }
            own.stopped.set(own.stopped.get() + 1);
            let name = format!("{}.caf", own.started.borrow().last().unwrap());
            Ok(RecordedAudio { mic_path: Some(own.directory.write(&name, "pcm")), ..RecordedAudio::default() })
        })
    }

    fn set_paused(&self, paused: bool) {
        self.0.paused_states.borrow_mut().push(paused);
    }

    fn levels(&self) -> Option<Rc<AsyncStream<RecordingLevels>>> {
        let feed = Rc::new(AsyncStream::new(None));
        self.0.feed.replace(feed.clone());
        Some(feed)
    }
}

struct GatedAnalyzer {
    calls: Cell<usize>,
    gate: Deferred<()>,
}

impl GatedAnalyzer {
    fn new() -> Rc<Self> {
        Rc::new(GatedAnalyzer { calls: Cell::default(), gate: Deferred::new() })
    }

    fn open(&self) {
        self.gate.resolve(());
    }
}

impl MeetingSummarizing for GatedAnalyzer {
    fn summarize(&self, _prompt: &str, _title: &str) -> LocalFuture<Result<MeetingSummary>> {
        self.calls.set(self.calls.get() + 1);
        let opened = self.gate.wait();
        boxed(async move {
            opened.await;
            Ok(MeetingSummary { summary: "## 핵심 내용\n- 다시 만든 요약".to_owned() })
        })
    }
}

#[derive(Default)]
struct CalendarDouble {
    schedule: RefCell<Option<Rc<CalendarSchedule>>>,
    loads: Cell<usize>,
}

impl AppModule for CalendarDouble {
    fn name(&self) -> &str {
        "calendar"
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn CalendarSeam>(self)
    }
}

impl CalendarSeam for CalendarDouble {
    fn calendar_schedule(&self) -> Option<Rc<CalendarSchedule>> {
        self.schedule.borrow().clone()
    }

    fn load_calendar(&self, _force: bool) {
        self.loads.set(self.loads.get() + 1);
    }
}

#[derive(Default)]
struct KnowledgeDouble {
    asked: RefCell<Vec<KnowledgeSearchArgs>>,
    found: RefCell<String>,
}

impl AppModule for KnowledgeDouble {
    fn name(&self) -> &str {
        "knowledge"
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn KnowledgeSeam>(self)
    }
}

impl KnowledgeSeam for KnowledgeDouble {
    fn register(&self, _source: Rc<dyn KnowledgeSource>) {}

    fn unregister(&self, _name: KnowledgeSourceName) {}

    fn changed(&self, _name: KnowledgeSourceName) {}

    fn documents(&self, _name: KnowledgeSourceName) -> Result<i64> {
        bail!("documents is not part of this double")
    }

    fn search(&self, args: KnowledgeSearchArgs) -> LocalFuture<Result<AppKnowledgeSearch>> {
        let reranked = args.rerank != Some(false);
        self.asked.borrow_mut().push(args);
        let hit = AppKnowledgeHit {
            rank: 1,
            id: format!("meeting:{}", self.found.borrow()),
            source: KnowledgeSourceName::Meeting,
            source_label: "미팅".to_owned(),
            title: "면담".to_owned(),
            heading: "면담".to_owned(),
            anchor: None,
            snippet: "연봉 협상 정리".to_owned(),
            excerpt: None,
            text: String::new(),
            location: None,
            r#type: None,
            updated: None,
            description: None,
        };
        ready(Ok(AppKnowledgeSearch { hits: vec![hit], mode: AppKnowledgeMode::Hybrid, reranked, note: None }))
    }

    fn document(&self, _id: &str, _offset: i64) -> Result<Option<AppKnowledgeDocument>> {
        bail!("document is not part of this double")
    }

    fn sync_now(&self, _args: KnowledgeSyncArgs) -> LocalFuture<Result<AppKnowledgeSync>> {
        ready(Err(jskit::err!("sync_now is not part of this double")))
    }

    fn pairs(&self, _args: KnowledgePairsArgs) -> LocalFuture<Result<Vec<AppKnowledgePair>>> {
        ready(Err(jskit::err!("pairs is not part of this double")))
    }
}

#[derive(Default)]
struct Options {
    analyzer: Option<Rc<dyn MeetingSummarizing>>,
    notices: Vec<String>,
    now: Option<Rc<Cell<i64>>>,
    probe: Option<Rc<dyn TrackProbing>>,
}

struct Harness {
    server: Rc<FakeServer>,
    store: Rc<LocalStore>,
    host: Rc<AppHost>,
    module: Rc<MeetingsModule>,
    recorder: Rc<FileRecorder>,
    signals: Rc<FakeCallSignals>,
    detector: Rc<RefCell<Option<Rc<CallDetector>>>>,
    directory: Rc<TempFolder>,
    calendar: Rc<CalendarDouble>,
    assembles: Rc<Cell<usize>>,
    ffmpeg: Rc<CopyingFfmpeg>,
}

fn make(options: Options) -> Rc<Harness> {
    let server = FakeServer::new();
    let store = LocalStore::temporary().unwrap();
    let directory = Rc::new(TempFolder::new("meetings-module"));
    let recorder = FileRecorder::new(directory.clone());
    let signals = Rc::new(FakeCallSignals::default());
    let ffmpeg = Rc::new(CopyingFfmpeg::default());
    let detector: Rc<RefCell<Option<Rc<CallDetector>>>> = Rc::default();
    let assembles: Rc<Cell<usize>> = Rc::default();
    let Options { analyzer, notices, now, probe } = options;

    let build = {
        let (store, directory, recorder, signals) = (store.clone(), directory.clone(), recorder.clone(), signals.clone());
        let (ffmpeg, current) = (ffmpeg.clone(), detector.clone());
        move || {
            let detector = CallDetector::new(CallDetectorInit {
                sleep: Some(Rc::new(|_, signal| boxed(async move { drop(signal.cancelled().await) }))),
                ..CallDetectorInit::new(signals.clone())
            });
            current.replace(Some(detector.clone()));
            let audio_tools = FfmpegAudioTools::new(ffmpeg.clone(), directory.path());
            let recorder: Rc<dyn MeetingRecording> = Rc::new(SharedRecorder(recorder.clone()));
            let transcription = LocalTranscriptionPipeline::new(TranscriptionPipelineInit {
                transcriber: Rc::new(FakeTranscriber),
                diarizer: None,
                probe: absent_file_probe(),
                glossary: String::new(),
                normalizer: Some(Rc::new(audio_tools.clone())),
            });
            let center = MeetingCenter::new(MeetingCenterInit {
                transcription: Some(Rc::new(transcription)),
                analyzer: Some(analyzer.clone().unwrap_or_else(|| Rc::new(FakeAnalyzer))),
                ..MeetingCenterInit::new(LocalMeetingStore::new(store.clone()), recorder.clone(), Rc::new(PassthroughMixer))
            });
            MeetingServices {
                center,
                recorder,
                call_detector: detector,
                diarization: diarization_setup(&directory.join("diarization")),
                audio_tools,
                probe: probe.clone().unwrap_or_else(absent_file_probe),
                summary_notice: None,
                model_ready: Rc::new(|| true),
            }
        }
    };

    let counted = assembles.clone();
    let host = AppHost::new(AppHostInit {
        default_settings: Rc::new(|| settings("/default")),
        home: Some(directory.path().to_owned()),
        ..AppHostInit::new(server.clone(), store.clone(), move |_| {
            counted.set(counted.get() + 1);
            Ok(BaseServices { meeting_notices: notices.clone(), parts: Parts::new().with(Rc::new(build())), ..BaseServices::default() })
        })
    })
    .unwrap();

    let calendar = Rc::new(CalendarDouble::default());
    host.r#use(calendar.clone()).unwrap();
    let clock = now.map(|now| Rc::new(move || now.get()) as Rc<dyn Fn() -> i64>);
    let module = install(&host, MeetingsModuleOptions { now: clock }).unwrap();
    host.r#use(module.clone()).unwrap();

    Rc::new(Harness { server, store, host, module, recorder, signals, detector, directory, calendar, assembles, ffmpeg })
}

fn app<F: Future<Output = ()>>(options: Options, body: impl FnOnce(Rc<Harness>) -> F) {
    run(async {
        let h = make(options);
        body(h.clone()).await;
        h.module.settled().await;
        h.host.shutdown().await;
    });
}

fn settings(repo_path: &str) -> IntegrationSettings {
    IntegrationSettings { soguem_repo_path: repo_path.to_owned(), ..IntegrationSettings::default() }
}

impl Harness {
    fn put(&self, meeting: Meeting) -> Meeting {
        self.store.upsert(MEETING_KIND, &meeting).unwrap();
        meeting
    }

    async fn bootstrap(&self) {
        self.host.bootstrap().wait().await;
    }

    async fn reload(&self) {
        self.host.reload().wait().await;
    }

    async fn run(&self, name: &str, args: Value) -> Value {
        self.server.call(name, Some(args)).await.unwrap()
    }

    async fn tell(&self, name: &str) -> Value {
        self.server.call(name, None).await.unwrap()
    }

    async fn cli(&self, operation: &str, args: Value) -> Value {
        self.server.call_cli(operation, Some(args), None).await.unwrap()
    }

    async fn detail(&self, id: &str) -> Value {
        self.run("meetings.detail", json!({"id": id})).await
    }

    fn session(&self) -> Value {
        self.server.last(MEETINGS_SESSION_TOPIC).unwrap()
    }

    fn list(&self) -> Value {
        self.server.last(MEETINGS_LIST_TOPIC).unwrap()
    }

    fn health(&self) -> Value {
        self.server.last(MEETINGS_HEALTH_TOPIC).unwrap()
    }

    fn rows(&self) -> Vec<Value> {
        meeting_rows(&self.list())
    }

    fn levels(&self) -> Vec<f64> {
        let events = self.server.emitted().into_iter().filter(|entry| entry.topic == MEETINGS_LEVEL_EVENT);
        events.map(|entry| entry.value["level"].as_f64().unwrap()).collect()
    }

    fn show(&self, schedule: CalendarSchedule) {
        self.calendar.schedule.replace(Some(Rc::new(schedule)));
    }

    async fn tick(&self, now: i64) {
        let detector = self.detector.borrow().clone().unwrap();
        detector.tick(now).await.unwrap();
    }

    async fn raise_call(&self, title: &str) {
        self.signals.set(Some("us.zoom.xos"), Some(ConferencingWindow { app_name: "Zoom".to_owned(), title: title.to_owned() }));
        let start = now_ms();
        self.tick(start).await;
        self.tick(start + 2000).await;
        rt::sleep(5).await;
    }

    async fn set_scheduled_prompt(&self, change: impl FnOnce(&mut IntegrationSettings)) {
        let mut next = (*self.host.settings()).clone();
        change(&mut next);
        self.host.save_settings(next).await.unwrap();
    }
}

fn meeting_rows(value: &Value) -> Vec<Value> {
    items(&value["rows"]).iter().filter(|row| row["kind"] == "meeting").cloned().collect()
}

fn items(value: &Value) -> &Vec<Value> {
    value.as_array().unwrap()
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

fn lacks(value: &Value, key: &str) -> bool {
    value.as_object().unwrap().get(key).is_none()
}

fn titles(rows: &[Value]) -> Vec<&str> {
    rows.iter().map(|row| text(&row["title"])).collect()
}

#[track_caller]
fn refused(outcome: Result<Value>, message: &str) {
    let error = outcome.expect_err("거절해야 한다").to_string();
    assert!(error.contains(message), "{error}");
}

fn ms(iso: &str) -> i64 {
    parse(iso).unwrap()
}

#[test]
fn 녹음_정리_중으로_남은_행을_첫_스냅샷_전에_실패로_닫는다() {
    app(Options::default(), |h| async move {
        h.put(Meeting { status: MeetingStatus::Recording, scheduled_at: at(1_786_000_000), ..new_meeting("끊긴 녹음") });
        h.put(Meeting { status: MeetingStatus::Summarizing, scheduled_at: at(1_786_000_100), ..new_meeting("끊긴 정리") });
        h.put(Meeting { status: MeetingStatus::Done, scheduled_at: at(1_786_000_200), ..new_meeting("끝난 미팅") });
        h.bootstrap().await;

        let first = h.server.published().into_iter().find(|entry| entry.topic == MEETINGS_LIST_TOPIC).unwrap().value;
        let seen: Vec<Value> = meeting_rows(&first).iter().map(|row| json!([row["title"], row["status"]])).collect();
        assert_eq!(seen, [json!(["끝난 미팅", "done"]), json!(["끊긴 정리", "failed"]), json!(["끊긴 녹음", "failed"])]);
        assert_eq!(h.session()["phase"], "idle");
    });
}

#[test]
fn 세그먼트_도입_전_전사를_세그먼트로_채운다() {
    app(Options::default(), |h| async move {
        let legacy = h.put(Meeting { status: MeetingStatus::Done, transcript: "[00:05] 나: 시작합니다".to_owned(), ..new_meeting("옛 미팅") });
        h.bootstrap().await;
        let detail = h.detail(&legacy.id).await;
        assert_eq!(
            detail["transcript"]["lines"],
            json!([{
                "kind": "spoken", "index": 0, "time": "00:05", "start": 5, "seekable": true, "speaker": "나", "speakerName": "나",
                "color": "purple", "text": "시작합니다",
            }])
        );
    });
}

#[test]
fn 날짜_머리도_같은_배열의_한_행이고_라벨은_미리_계산돼_있다() {
    app(Options::default(), |h| async move {
        let now = now_ms();
        let today = here(now);
        let midnight = from_local(today.year().into(), today.month().into(), today.day().into(), 0, 0, 0).unwrap();
        let started = midnight.max(now - 3_000_000);
        h.put(Meeting {
            status: MeetingStatus::Done,
            scheduled_at: shared_base::to_iso(started),
            started_at: Some(shared_base::to_iso(started)),
            ended_at: Some(shared_base::to_iso(started + 2_520_000)),
            segments: vec![said(0.0, 2.0, "안녕하세요", "나"), said(2.0, 4.0, "네", "상대")],
            summary: "## 핵심\n- 위젯 범위 확정".to_owned(),
            ..new_meeting("오늘 미팅")
        });
        h.put(Meeting { status: MeetingStatus::Failed, scheduled_at: at(1_700_000_000), ..new_meeting("오래된 미팅") });
        h.bootstrap().await;

        let value = h.list();
        assert_eq!(value["count"], 2);
        let rows = items(&value["rows"]);
        assert_eq!(rows.iter().map(|row| text(&row["kind"])).collect::<Vec<_>>(), ["header", "meeting", "header", "meeting"]);
        assert_eq!(rows[0], json!({"kind": "header", "id": "header-오늘", "title": "오늘", "isFirst": true}));
        matches(&rows[2], &json!({"kind": "header", "title": "이전", "isFirst": false}));
        let meetings = meeting_rows(&value);
        let [recent, old] = meetings.as_slice() else { panic!("미팅 두 행이어야 한다") };
        matches(
            recent,
            &json!({
                "title": "오늘 미팅", "status": "done", "chip": {"label": "완료", "role": "green"}, "showsChip": false,
                "preview": "위젯 범위 확정", "rev": 1,
            }),
        );
        assert!(re!(r"^\d+월 \d+일 \d{2}:\d{2} · 42분 · 화자 2$").test(text(&recent["metaText"])));
        matches(old, &json!({"chip": {"label": "실패", "role": "red"}, "showsChip": true}));
        assert!(lacks(old, "preview"));
    });
}

#[test]
fn 바뀐_것이_없으면_다시_발행하지_않고_바뀐_행만_rev_가_오른다() {
    app(Options::default(), |h| async move {
        let kept = h.put(Meeting { status: MeetingStatus::Done, scheduled_at: at(1_700_000_000), ..new_meeting("그대로") });
        let changed = h.put(Meeting { status: MeetingStatus::Done, scheduled_at: at(1_700_000_100), ..new_meeting("바뀔 미팅") });
        h.bootstrap().await;
        let before = h.server.count(MEETINGS_LIST_TOPIC);
        h.reload().await;
        assert_eq!(h.server.count(MEETINGS_LIST_TOPIC), before);

        h.run("meetings.rename", json!({"id": changed.id, "title": "바뀐 미팅"})).await;
        let rows = h.rows();
        let row = |id: &str| rows.iter().find(|row| row["id"] == id).unwrap();
        matches(row(&changed.id), &json!({"title": "바뀐 미팅", "rev": 2}));
        assert_eq!(row(&kept.id)["rev"], 1);
    });
}

#[test]
fn meetings_search_는_지식_검색이_없으면_제목_요약_전사에서_낱말로_찾아_한_줄로_세우고_걸린_자리를_싣는다() {
    app(Options::default(), |h| async move {
        h.put(Meeting { status: MeetingStatus::Done, scheduled_at: at(1_700_000_000), ..new_meeting("위젯 킥오프") });
        h.put(Meeting {
            status: MeetingStatus::Done,
            scheduled_at: at(1_700_000_100),
            transcript: "[00:01] 위젯 얘기도 했다".to_owned(),
            ..new_meeting("주간 회의")
        });
        h.put(Meeting { status: MeetingStatus::Done, scheduled_at: at(1_700_000_200), summary: "연봉".to_owned(), ..new_meeting("면담") });
        h.bootstrap().await;
        let found = h.run("meetings.search", json!({"query": " 위젯 "})).await;
        assert_eq!(found["count"], 2);
        let shown = items(&found["rows"]).iter().map(|row| match text(&row["kind"]) {
            "header" => format!("#{}", text(&row["title"])),
            _ => text(&row["title"]).to_owned(),
        });
        assert_eq!(shown.collect::<Vec<_>>(), ["#관련도 순 · 2건", "주간 회의", "위젯 킥오프"]);
        let rows = meeting_rows(&found);
        assert_eq!(rows[0]["match"], json!([{"text": "[00:01] "}, {"text": "위젯", "mark": true}, {"text": " 얘기도 했다"}]));
        assert!(lacks(&rows[1], "match"));
        assert_eq!(h.run("meetings.search", json!({"query": "없는말"})).await["rows"], json!([]));
    });
}

#[test]
fn meetings_search_는_지식_검색이_뜻으로_찾은_순위가_먼저이고_타자마다_묻는_검색은_재순위를_건너뛴다() {
    app(Options::default(), |h| async move {
        let knowledge = Rc::new(KnowledgeDouble::default());
        h.host.r#use(knowledge.clone()).unwrap();
        h.put(Meeting { status: MeetingStatus::Done, scheduled_at: at(1_700_000_000), ..new_meeting("위젯 킥오프") });
        let pay = h
            .put(Meeting { status: MeetingStatus::Done, scheduled_at: at(1_700_000_200), summary: "연봉 협상 정리".to_owned(), ..new_meeting("면담") });
        knowledge.found.replace(pay.id.clone());
        h.bootstrap().await;
        let found = h.run("meetings.search", json!({"query": "보상 협상", "rerank": false})).await;
        let seen: Vec<Value> = meeting_rows(&found).iter().map(|row| json!([row["title"], row["match"]])).collect();
        assert_eq!(seen, [json!(["면담", [{"text": "연봉 "}, {"text": "협상", "mark": true}, {"text": " 정리"}]])]);
        assert_eq!(json::to_value(&*knowledge.asked.borrow()), json!([{"query": "보상 협상", "sources": ["meeting"], "k": 30, "rerank": false}]));
    });
}

#[test]
fn 시작_일시_중지_재개_종료가_단계로_보이고_종료_뒤_전사_요약이_뒤에서_돈다() {
    let analyzer = GatedAnalyzer::new();
    app(Options { analyzer: Some(analyzer.clone()), ..Options::default() }, |h| async move {
        h.bootstrap().await;
        matches(&h.session(), &json!({"phase": "idle", "modelReady": true, "notices": []}));

        let reply = h.tell("meetings.start").await;
        let meeting_id = text(&reply["meetingID"]);
        assert_eq!(*h.recorder.started.borrow(), [meeting_id]);
        let recording = h.session();
        assert_eq!(recording["phase"], "recording");
        matches(&recording["recording"], &json!({"meetingID": meeting_id, "pausedSeconds": 0}));
        assert!(re!(r"^미팅 \d+월 \d+일 \d{2}:\d{2}$").test(text(&recording["recording"]["title"])));
        assert!(lacks(&recording["recording"], "pausedSince"));
        assert!(h.module.is_recording());
        matches(&h.rows()[0], &json!({"id": meeting_id, "chip": {"label": "녹음 중", "role": "accent"}, "showsChip": true}));

        h.tell("meetings.pause").await;
        assert_eq!(h.session()["phase"], "paused");
        assert!(h.session()["recording"]["pausedSince"].is_string());
        assert_eq!(*h.recorder.paused_states.borrow(), [true]);
        h.tell("meetings.resume").await;
        assert_eq!(h.session()["phase"], "recording");
        assert!(lacks(&h.session()["recording"], "pausedSince"));
        assert_eq!(*h.recorder.paused_states.borrow(), [true, false]);

        let stopped = h.tell("meetings.stop").await;
        assert_eq!(stopped["meetingID"], meeting_id);
        assert_eq!(h.session()["phase"], "idle");
        assert!(lacks(&h.session(), "recording"));
        assert!(!h.module.is_recording());
        assert_eq!(h.rows()[0]["chip"]["label"], "정리 중");

        analyzer.open();
        h.module.settled().await;
        matches(&h.rows()[0], &json!({"status": "done", "showsChip": false, "preview": "다시 만든 요약"}));
    });
}

#[test]
fn 누르는_중에는_준비_중이고_그_사이의_두_번째_시작은_미팅을_하나_더_만들지_않는다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        let gate = Deferred::new();
        h.recorder.gate.replace(Some(gate.clone()));

        let first = {
            let started = h.server.call("meetings.start", None);
            rt::start(async move { started.await.unwrap() })
        };
        rt::sleep(5).await;
        assert_eq!(h.session()["phase"], "starting");
        assert!(lacks(&h.session(), "recording"));
        assert!(h.module.is_recording());
        assert_eq!(h.tell("meetings.start").await, json!({}));

        gate.resolve(());
        let reply = first.wait().await;
        assert_eq!(*h.recorder.started.borrow(), [text(&reply["meetingID"])]);
        assert_eq!(h.list()["count"], 1);
        assert_eq!(h.tell("meetings.start").await, json!({}));
        assert_eq!(h.list()["count"], 1);
        h.tell("meetings.stop").await;
    });
}

#[test]
fn 녹음기가_시작하지_못하면_사유를_돌려주고_실패_미팅을_남긴다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        h.recorder.fail_start.set(Some("마이크를 열 수 없습니다"));
        refused(h.server.call("meetings.start", None).await, "녹음 시작 실패: 마이크를 열 수 없습니다");
        rt::sleep(10).await;
        assert_eq!(h.session()["phase"], "idle");
        assert!(!h.module.is_recording());
        let row = &h.rows()[0];
        matches(row, &json!({"status": "failed", "chip": {"label": "실패", "role": "red"}}));
        let detail = h.detail(text(&row["id"])).await;
        assert!(text(&detail["failure"]["reason"]).starts_with("녹음 시작 실패: 마이크를 열 수 없습니다"));
        assert!(lacks(&detail["failure"], "retry"));
    });
}

#[test]
fn 녹음기가_닫지_못하면_사유를_돌려주고_녹음_상태에서_빠져나온다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        h.tell("meetings.start").await;
        h.recorder.fail_stop.set(Some("파일을 닫지 못했습니다"));
        refused(h.server.call("meetings.stop", None).await, "녹음 종료 실패: 파일을 닫지 못했습니다");
        rt::sleep(10).await;
        assert_eq!(h.session()["phase"], "idle");
        assert_eq!(h.rows()[0]["status"], "failed");
    });
}

#[test]
fn 녹음_중이_아닐_때의_일시_중지_종료는_아무_일도_하지_않는다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        h.tell("meetings.pause").await;
        assert_eq!(h.tell("meetings.stop").await, json!({}));
        assert!(h.recorder.paused_states.borrow().is_empty());
        assert_eq!(h.recorder.stopped.get(), 0);
        assert_eq!(h.session()["phase"], "idle");
    });
}

#[test]
fn 녹음_중에는_설정_저장이_재조립을_건너뛴다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        assert_eq!(h.assembles.get(), 1);
        h.tell("meetings.start").await;
        h.host.save_settings(settings("/changed")).await.unwrap();
        assert_eq!(h.assembles.get(), 1);
        h.tell("meetings.stop").await;
        h.module.settled().await;
        h.host.save_settings(settings("/changed-again")).await.unwrap();
        assert_eq!(h.assembles.get(), 2);
    });
}

#[test]
fn 조립의_열화_안내와_화자_구분_상태를_싣는다() {
    app(Options { notices: vec!["오디오 헬퍼를 찾지 못했습니다.".to_owned()], ..Options::default() }, |h| async move {
        h.bootstrap().await;
        let value = h.session();
        assert_eq!(value["notices"], json!(["오디오 헬퍼를 찾지 못했습니다."]));
        assert_eq!(value["diarization"]["isReady"], false);
        assert_eq!(value["diarization"]["status"], "미설치");
        assert_eq!(value["diarization"]["detail"], "설정의 미팅 카드에서 설치합니다.");
    });
}

#[test]
fn 미터는_두_트랙_가운데_큰_쪽을_그린다_듣기만_하는_통화에서도_막대가_선다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        h.tell("meetings.start").await;
        h.recorder.hear(0.0, Some(0.6));
        rt::sleep(80).await;
        assert_eq!(h.levels(), [0.6]);
        h.recorder.hear(0.5, Some(0.2));
        rt::sleep(80).await;
        assert_eq!(h.levels(), [0.6, 0.5]);
        h.recorder.hear(0.3, None);
        rt::sleep(80).await;
        assert_eq!(h.levels(), [0.6, 0.5, 0.3]);
        h.tell("meetings.stop").await;
    });
}

#[test]
fn 레벨은_사건으로만_나가고_주제에는_실리지_않는다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        h.tell("meetings.start").await;
        let sessions = h.server.count(MEETINGS_SESSION_TOPIC);
        h.recorder.hear(0.4, None);
        rt::sleep(5).await;
        assert_eq!(h.levels(), [0.4]);
        assert_eq!(h.server.count(MEETINGS_SESSION_TOPIC), sessions);

        for level in [0.1, 0.9, 0.3, 0.2] {
            h.recorder.hear(level, None);
        }
        rt::sleep(80).await;
        assert_eq!(h.levels(), [0.4, 0.9]);

        h.tell("meetings.stop").await;
        h.recorder.hear(0.7, None);
        rt::sleep(5).await;
        assert_eq!(h.levels().len(), 2);
    });
}

#[test]
fn level_throttle_초당_20번을_넘지_않는다() {
    struct Pending {
        id: usize,
        callback: Rc<dyn Fn()>,
        at: i64,
    }

    let now = Rc::new(Cell::new(1000));
    let timers: Rc<RefCell<Vec<Pending>>> = Rc::default();
    let made = Rc::new(Cell::new(0));
    let out: Rc<RefCell<Vec<f64>>> = Rc::default();
    let throttle = LevelThrottle::new(LevelThrottleInit {
        emit: {
            let out = out.clone();
            Rc::new(move |level| out.borrow_mut().push(level))
        },
        now: Some({
            let now = now.clone();
            Rc::new(move || now.get())
        }),
        set_timer: Some({
            let (now, timers) = (now.clone(), timers.clone());
            Rc::new(move |callback, ms| {
                let id = made.replace(made.get() + 1);
                timers.borrow_mut().push(Pending { id, callback, at: now.get() + ms as i64 });
                let timers = timers.clone();
                Rc::new(move || timers.borrow_mut().retain(|timer| timer.id != id))
            })
        }),
    });
    for tick in 0..200 {
        throttle.push(f64::from(tick) / 200.0);
        now.set(now.get() + 5);
        let ripe: Vec<Pending> = timers.borrow_mut().extract_if(.., |timer| timer.at <= now.get()).collect();
        for timer in ripe {
            (timer.callback)();
        }
    }
    assert!(out.borrow().len() <= 21);
    assert!(out.borrow().len() >= 19);
    assert!(out.borrow().is_sorted());

    throttle.push(0.5);
    throttle.stop();
    assert!(timers.borrow().is_empty());
}

#[test]
fn 녹음_상태_단계의_문구와_트랙별_소리_유무를_싣고_녹음기가_죽으면_오류로_바뀐다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        assert_eq!(h.health(), json!({}));

        h.tell("meetings.start").await;
        assert_eq!(
            h.health(),
            json!({"recording": {
                "level": "ok", "label": "정상적으로 녹음하고 있습니다", "tracks": [{"name": "마이크", "state": "quiet", "label": "조용함"}],
            }})
        );

        let sessions = h.server.count(MEETINGS_SESSION_TOPIC);
        h.recorder.hear(0.4, Some(0.0));
        rt::sleep(5).await;
        assert_eq!(
            h.health()["recording"]["tracks"],
            json!([
                {"name": "마이크", "state": "active", "label": "소리 들어옴"},
                {"name": "상대 소리", "state": "quiet", "label": "조용함"},
            ])
        );
        h.recorder.hear(0.0, Some(0.2));
        rt::sleep(5).await;
        let health = h.health();
        let states = items(&health["recording"]["tracks"]).iter().map(|track| text(&track["state"]));
        assert_eq!(states.collect::<Vec<_>>(), ["active", "active"]);

        let published = h.server.count(MEETINGS_HEALTH_TOPIC);
        h.recorder.hear(0.3, Some(0.1));
        rt::sleep(5).await;
        assert_eq!(h.server.count(MEETINGS_HEALTH_TOPIC), published);
        assert_eq!(h.server.count(MEETINGS_SESSION_TOPIC), sessions);

        h.tell("meetings.pause").await;
        assert_eq!(h.health(), json!({"recording": {"level": "ok", "label": "일시 중지했습니다", "brief": "일시 중지", "tracks": []}}));
        h.tell("meetings.resume").await;
        assert_eq!(h.health()["recording"]["label"], "정상적으로 녹음하고 있습니다");

        h.recorder.die();
        rt::sleep(5).await;
        matches(&h.health()["recording"], &json!({"level": "error", "label": "녹음이 중단되었습니다", "tracks": []}));
        assert!(text(&h.health()["recording"]["detail"]).contains("[녹음 종료]"));
        assert_eq!(h.session()["phase"], "recording");

        h.tell("meetings.stop").await;
        assert_eq!(h.health(), json!({}));
    });
}

#[test]
fn 사람이_끝낸_종료는_녹음_중단으로_읽지_않는다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        h.tell("meetings.start").await;
        h.tell("meetings.stop").await;
        rt::sleep(5).await;
        let published = h.server.published();
        assert!(!published.iter().any(|entry| entry.topic == MEETINGS_HEALTH_TOPIC && entry.value["recording"]["level"] == "error"));
        assert_eq!(h.health(), json!({}));
    });
}

#[test]
fn 통화가_잡히면_위젯이_뜨고_닫으면_같은_통화에는_다시_뜨지_않는다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        assert!(lacks(&h.session(), "prompt"));
        h.raise_call("주간 회의").await;
        assert_eq!(h.session()["prompt"], json!({"kind": "call", "title": "주간 회의", "dismissLabel": "이번 통화는 무시"}));

        h.tell("meetings.dismissPrompt").await;
        assert!(lacks(&h.session(), "prompt"));
        h.tick(now_ms() + 5000).await;
        rt::sleep(5).await;
        assert!(lacks(&h.session(), "prompt"));
    });
}

#[test]
fn 위젯의_녹음은_통화의_제목과_출처로_시작하고_녹음_중에는_위젯을_내린다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        h.raise_call("분기 리뷰").await;
        let reply = h.run("meetings.start", json!({"fromPrompt": true})).await;
        assert!(lacks(&h.session(), "prompt"));
        assert_eq!(h.session()["recording"]["title"], "분기 리뷰");
        let saved = LocalMeetingStore::new(h.store.clone()).meeting(text(&reply["meetingID"])).unwrap().unwrap();
        let origin = MeetingOrigin { app_name: "Zoom".to_owned(), bundle_id: "us.zoom.xos".to_owned(), window_title: "분기 리뷰".to_owned() };
        assert_eq!(saved.origin, Some(origin));
        h.tell("meetings.stop").await;
    });
}

#[test]
fn 목록의_녹음_시작은_떠_있는_통화의_제목을_쓰지_않는다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        h.raise_call("분기 리뷰").await;
        h.tell("meetings.start").await;
        assert!(text(&h.session()["recording"]["title"]).starts_with("미팅 "));
        h.tell("meetings.stop").await;
    });
}

fn standup() -> CalendarSchedule {
    let lines = [
        "BEGIN:VCALENDAR",
        "BEGIN:VEVENT",
        "UID:standup-1",
        "SUMMARY:데일리 스탠드업",
        "DTSTART:20260930T010000Z",
        "DTEND:20260930T013000Z",
        "END:VEVENT",
        "END:VCALENDAR",
    ];
    schedule_from_ics(&lines.join("\r\n"), &current_time_zone())
}

fn clock(iso: &str) -> (Rc<Cell<i64>>, Options) {
    let now = Rc::new(Cell::new(ms(iso)));
    (now.clone(), Options { now: Some(now), ..Options::default() })
}

fn standup_prompt() -> Value {
    json!({"kind": "scheduled", "title": "데일리 스탠드업", "dismissLabel": "이번 회의는 무시"})
}

#[test]
fn 일정_시작_1분_전부터_위젯이_뜨고_일정이_통화보다_앞선다_닫은_뒤에는_그_회차를_다시_띄우지_않는다() {
    let (now, options) = clock("2026-09-30T00:58:00Z");
    app(options, |h| async move {
        h.show(standup());
        h.bootstrap().await;
        assert!(lacks(&h.session(), "prompt"));

        now.set(ms("2026-09-30T00:59:30Z"));
        h.show(standup());
        h.reload().await;
        assert_eq!(h.session()["prompt"], standup_prompt());
        let published = h.server.count(MEETINGS_SESSION_TOPIC);
        h.reload().await;
        assert_eq!(h.server.count(MEETINGS_SESSION_TOPIC), published);

        h.raise_call("다른 창 제목").await;
        assert_eq!(h.session()["prompt"]["kind"], "scheduled");

        h.tell("meetings.dismissPrompt").await;
        assert!(lacks(&h.session(), "prompt"));
        h.show(standup());
        h.reload().await;
        assert!(lacks(&h.session(), "prompt"));
    });
}

#[test]
fn 설정에서_일정_위젯을_끄면_떠_있던_위젯이_내려가고_다시_켜면_고친_앞뒤_길이로_뜬다() {
    let (now, options) = clock("2026-09-30T00:59:30Z");
    app(options, |h| async move {
        h.show(standup());
        h.bootstrap().await;
        assert_eq!(h.session()["prompt"]["kind"], "scheduled");

        h.set_scheduled_prompt(|settings| settings.scheduled_prompt_enabled = false).await;
        assert!(lacks(&h.session(), "prompt"));

        now.set(ms("2026-09-30T00:55:00Z"));
        h.set_scheduled_prompt(|settings| settings.scheduled_prompt_enabled = true).await;
        assert!(lacks(&h.session(), "prompt"));
        h.set_scheduled_prompt(|settings| settings.scheduled_prompt_lead_minutes = 10).await;
        assert_eq!(h.session()["prompt"], standup_prompt());
    });
}

#[test]
fn 일정_위젯을_꺼도_통화_감지_위젯은_뜬다() {
    let (_, options) = clock("2026-09-30T00:59:30Z");
    app(options, |h| async move {
        h.show(standup());
        h.bootstrap().await;
        h.set_scheduled_prompt(|settings| settings.scheduled_prompt_enabled = false).await;
        h.raise_call("다른 창 제목").await;
        assert_eq!(h.session()["prompt"]["kind"], "call");
    });
}

#[test]
fn 위젯의_녹음은_일정_제목으로_시작하고_그_회차를_다시_띄우지_않는다() {
    let (_, options) = clock("2026-09-30T01:00:30Z");
    app(options, |h| async move {
        h.show(standup());
        h.bootstrap().await;
        assert_eq!(h.session()["prompt"]["kind"], "scheduled");
        h.run("meetings.start", json!({"fromPrompt": true})).await;
        assert_eq!(h.session()["recording"]["title"], "데일리 스탠드업");
        h.tell("meetings.stop").await;
        h.module.settled().await;
        assert!(lacks(&h.session(), "prompt"));
    });
}

type Offered = Rc<RefCell<Vec<Option<String>>>>;

fn last_offer(offered: &Offered) -> Option<String> {
    offered.borrow().last().unwrap().clone()
}

#[test]
fn meeting_prompt_scheduler_경계까지_자되_길게_자지_않고_깨어나면_피드를_다시_당긴다() {
    support::korean();
    let now = Rc::new(Cell::new(ms("2026-09-30T00:00:00Z")));
    let schedule = Rc::new(standup());
    let offered: Offered = Rc::default();
    let sleeps: Rc<RefCell<Vec<f64>>> = Rc::default();
    let refreshes = Rc::new(Cell::new(0));
    let sleeper: Rc<RefCell<Rc<dyn Fn()>>> = Rc::new(RefCell::new(Rc::new(|| {})));
    let wake = || {
        let callback = sleeper.borrow().clone();
        callback();
    };
    let scheduler = MeetingPromptScheduler::new(PromptSchedulerInit {
        schedule: Rc::new(move || Some(schedule.clone())),
        window: None,
        refresh: {
            let refreshes = refreshes.clone();
            Rc::new(move || refreshes.set(refreshes.get() + 1))
        },
        offer: {
            let offered = offered.clone();
            Rc::new(move |meeting| offered.borrow_mut().push(meeting.map(|meeting| meeting.title)))
        },
        now: Some({
            let now = now.clone();
            Rc::new(move || now.get())
        }),
        set_timer: Some({
            let (sleeps, sleeper) = (sleeps.clone(), sleeper.clone());
            Rc::new(move |callback, seconds| {
                sleeps.borrow_mut().push(seconds);
                sleeper.replace(callback);
                Rc::new(|| {})
            })
        }),
    });
    scheduler.start();
    assert_eq!(*offered.borrow(), [None]);
    assert_eq!(*sleeps.borrow(), [60.0]);

    now.set(ms("2026-09-30T00:58:40Z"));
    wake();
    assert_eq!(refreshes.get(), 1);
    assert_eq!(sleeps.borrow().last(), Some(&20.0));

    now.set(ms("2026-09-30T00:59:00Z"));
    wake();
    assert_eq!(last_offer(&offered).as_deref(), Some("데일리 스탠드업"));

    let evaluated = offered.borrow().len();
    scheduler.inputs_may_have_changed();
    assert_eq!(offered.borrow().len(), evaluated);

    now.set(ms("2026-09-30T01:03:00Z"));
    wake();
    assert_eq!(last_offer(&offered), None);
    scheduler.stop();
}

#[test]
fn meeting_prompt_scheduler_끄면_위젯을_내리고_깨지_않는다_창_설정이_바뀌면_다시_잰다() {
    support::korean();
    let now = ms("2026-09-30T00:50:00Z");
    let schedule = Rc::new(standup());
    let offered: Offered = Rc::default();
    let sleeps: Rc<RefCell<Vec<f64>>> = Rc::default();
    let window = Rc::new(Cell::new(Some(PromptWindow { lead: 600, trail: 180 })));
    let refreshes = Rc::new(Cell::new(0));
    let scheduler = MeetingPromptScheduler::new(PromptSchedulerInit {
        schedule: Rc::new(move || Some(schedule.clone())),
        window: Some({
            let window = window.clone();
            Rc::new(move || window.get())
        }),
        refresh: {
            let refreshes = refreshes.clone();
            Rc::new(move || refreshes.set(refreshes.get() + 1))
        },
        offer: {
            let offered = offered.clone();
            Rc::new(move |meeting| offered.borrow_mut().push(meeting.map(|meeting| meeting.title)))
        },
        now: Some(Rc::new(move || now)),
        set_timer: Some({
            let sleeps = sleeps.clone();
            Rc::new(move |_, seconds| {
                sleeps.borrow_mut().push(seconds);
                Rc::new(|| {})
            })
        }),
    });
    scheduler.start();
    assert_eq!(*offered.borrow(), [Some("데일리 스탠드업".to_owned())]);

    window.set(Some(PromptWindow { lead: 600, trail: 180 }));
    scheduler.inputs_may_have_changed();
    assert_eq!(offered.borrow().len(), 1);

    window.set(None);
    let timers = sleeps.borrow().len();
    scheduler.inputs_may_have_changed();
    assert_eq!(last_offer(&offered), None);
    assert_eq!(sleeps.borrow().len(), timers);
    assert_eq!(refreshes.get(), 0);

    window.set(Some(PromptWindow { lead: 60, trail: 180 }));
    scheduler.inputs_may_have_changed();
    assert_eq!(last_offer(&offered), None);
    assert_eq!(sleeps.borrow().last(), Some(&60.0));
    scheduler.stop();
}

#[test]
fn scheduled_prompt_window_끄면_없고_분을_초로_풀고_범위_밖은_자른다() {
    let base = IntegrationSettings::default();
    let minutes = |lead, trail| {
        scheduled_prompt_window(&IntegrationSettings { scheduled_prompt_lead_minutes: lead, scheduled_prompt_trail_minutes: trail, ..base.clone() })
    };
    assert_eq!(scheduled_prompt_window(&base), Some(PromptWindow { lead: 60, trail: 180 }));
    assert_eq!(scheduled_prompt_window(&IntegrationSettings { scheduled_prompt_enabled: false, ..base.clone() }), None);
    assert_eq!(minutes(-5, 0), Some(PromptWindow { lead: 0, trail: 60 }));
    assert_eq!(minutes(999, 999), Some(PromptWindow { lead: 7200, trail: 7200 }));
}

async fn finished(h: &Harness) -> String {
    h.bootstrap().await;
    let reply = h.tell("meetings.start").await;
    h.tell("meetings.stop").await;
    h.module.settled().await;
    text(&reply["meetingID"]).to_owned()
}

#[test]
fn meetings_detail_요약_전사_화자_재처리_여부가_라벨까지_계산돼_온다() {
    app(Options::default(), |h| async move {
        let id = finished(&h).await;
        let detail = h.detail(&id).await;
        matches(
            &detail,
            &json!({
                "id": id, "status": "done", "chip": {"label": "완료", "role": "green"},
                "hasContent": true, "canReprocess": true, "hasSummary": true, "hasTranscript": true,
                "summary": {"markdown": "## 핵심 내용\n- 위젯 개선 논의"},
            }),
        );
        assert!(re!(r"^\d+월 \d+일 \d{2}:\d{2} · 0분$").test(text(&detail["metaText"])));
        assert!(lacks(&detail, "guidance"));
        assert!(lacks(&detail, "failure"));
        assert!(text(&detail["audioPath"]).ends_with(".caf"));
        let lines = items(&detail["transcript"]["lines"]).iter().map(|line| match text(&line["kind"]) {
            "spoken" => format!("{} {}", text(&line["time"]), text(&line["text"])),
            _ => text(&line["label"]).to_owned(),
        });
        assert_eq!(lines.collect::<Vec<_>>(), ["00:00 위젯 개선 건 논의합시다", "00:05 다음 주까지 스펙 정리하겠습니다"]);
        assert_eq!(detail["transcript"]["speakers"], json!([]));
    });
}

#[test]
fn meetings_import_파일을_녹음_폴더로_구워_들이고_녹음한_미팅과_같은_길로_전사_요약한다() {
    let probe = Rc::new(FakeProbe { system_has_speech: false, track_duration: Some(90.0) });
    app(Options { probe: Some(probe), ..Options::default() }, |h| async move {
        h.bootstrap().await;
        let name: String = "워크숍 녹화.m4a".nfd().collect();
        let source = h.directory.write(&name, "audio");
        let reply = h.run("meetings.import", json!({"path": source})).await;
        let meeting_id = text(&reply["meetingID"]);
        h.module.settled().await;
        let detail = h.detail(meeting_id).await;
        assert_eq!(detail["title"], "워크숍 녹화");
        assert_eq!(detail["status"], "done");
        assert!(text(&detail["metaText"]).contains(" · 1분 · "));
        assert!(text(&detail["metaText"]).ends_with(&format!("{name}에서 가져옴")));
        assert_eq!(detail["hasTranscript"], true);
        let calls = h.ffmpeg.calls.borrow();
        let input = calls[0].iter().position(|word| word == "-i").unwrap();
        assert_eq!(calls[0][input + 1], source);
        assert_eq!(calls[0].last(), Some(&h.directory.join(&format!("{meeting_id}-mic.m4a"))));
    });
}

#[test]
fn meetings_import_오디오_영상이_아니거나_없는_파일은_들이지_않는다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        let notes = h.directory.write("notes.txt", "x");
        refused(h.server.call("meetings.import", Some(json!({"path": notes}))).await, "오디오나 영상 파일만 가져올 수 있습니다.");
        let missing = h.directory.join("없음.m4a");
        refused(h.server.call("meetings.import", Some(json!({"path": missing}))).await, "파일을 찾지 못했습니다.");
        assert!(h.ffmpeg.calls.borrow().is_empty());
    });
}

#[test]
fn meetings_reprocess_normalize_면_음량을_맞춘_사본으로_전사부터_다시_한다() {
    app(Options::default(), |h| async move {
        let id = finished(&h).await;
        assert_eq!(h.detail(&id).await["normalizeRetry"]["label"], "음량 맞춰 다시 전사");
        let reply = h.run("meetings.reprocess", json!({"id": id, "normalize": true})).await;
        assert_eq!(reply["started"], true);
        h.module.settled().await;
        assert!(h.ffmpeg.calls.borrow().iter().any(|call| call.iter().any(|word| word == "dynaudnorm")));
        assert_eq!(h.detail(&id).await["status"], "done");
    });
}

#[test]
fn 없는_미팅의_상세는_던진다() {
    app(Options::default(), |h| async move {
        h.bootstrap().await;
        refused(h.server.call("meetings.detail", Some(json!({"id": "없는-id"}))).await, "미팅을 찾을 수 없습니다.");
        refused(h.server.call("meetings.detail", Some(json!({}))).await, "잘못된 인자입니다 (meetings.detail): id");
    });
}

#[test]
fn 빠진_구간은_그_시각의_줄_앞에_끼워지고_타임코드는_재생_링크가_된다() {
    app(Options::default(), |h| async move {
        let meeting = h.put(Meeting {
            status: MeetingStatus::Done,
            segments: vec![seg(0.0, 5.0, "앞머리"), said(60.0, 65.0, "뒷부분", "상대1")],
            coverage: Some(TranscriptCoverage {
                duration: 120.0,
                gaps: vec![TranscriptGap { start: 5.0, end: 60.0 }, TranscriptGap { start: 65.0, end: 120.0 }],
                recovered_seconds: 0.0,
            }),
            diarization_note: Some("모델이 없습니다".to_owned()),
            summary: "- [01:00] 뒷부분 시작\n- [참고] 링크 아님".to_owned(),
            ..new_meeting("긴 강의")
        });
        h.bootstrap().await;
        let detail = h.detail(&meeting.id).await;
        let transcript = &detail["transcript"];
        let lines: Vec<Value> = items(&transcript["lines"]).iter().map(|line| json!([line["kind"], line["index"], line["start"]])).collect();
        assert_eq!(lines, [json!(["spoken", 0, 0]), json!(["missing", -1, 5]), json!(["spoken", 1, 60]), json!(["missing", -2, 65])]);
        matches(&transcript["lines"][1], &json!({"label": "00:05 ~ 01:00 · 55초 동안 전사가 없습니다"}));
        assert_eq!(transcript["diarizationNote"], "화자 구분을 건너뛰었습니다: 모델이 없습니다");
        assert!(text(&transcript["coverageNote"]).starts_with("전사가 2곳에서 110초를 비웠습니다"));
        assert_eq!(detail["summary"]["markdown"], "- [01:00](#meeting-time:60) 뒷부분 시작\n- [참고] 링크 아님");
        assert_eq!(detail["canReprocess"], false);
    });
}

#[test]
fn 요약의_정본은_앱_db_옛_행이_쥔_vault_노트는_읽지_않는다() {
    app(Options::default(), |h| async move {
        fs::create_dir_all(h.directory.join("notes")).unwrap();
        let note = h.directory.write("notes/note.md", "---\ntype: meeting\n---\n# 제목\n\n## 결정\n- 노트 쪽 요약\n");
        let mut legacy = json::to_value(Meeting { status: MeetingStatus::Done, summary: "앱 사본".to_owned(), ..new_meeting("옛 미팅") });
        legacy["vaultNotePath"] = json!(note);
        h.store.upsert(MEETING_KIND, &legacy).unwrap();
        let empty = h.put(new_meeting("요약 없음"));
        h.bootstrap().await;

        let detail = h.detail(text(&legacy["id"])).await;
        assert_eq!(detail["summary"], json!({"markdown": "앱 사본"}));
        assert!(lacks(&detail, "notePath"));
        let blank = h.detail(&empty.id).await;
        assert_eq!(blank["summary"], json!({}));
        assert_eq!(blank["hasContent"], false);
        assert_eq!(blank["guidance"], "녹음이 시작되지 않은 미팅입니다. 필요 없으면 위 삭제 버튼으로 정리해 주십시오.");
        assert!(h.server.call("meetings.openNote", Some(json!({"id": legacy["id"]}))).await.is_err());
    });
}

#[test]
fn 화자_이름_사람이_붙인_이름은_전사에_바로_보인다() {
    app(Options::default(), |h| async move {
        let meeting = h.put(Meeting {
            status: MeetingStatus::Done,
            segments: vec![said(0.0, 2.0, "안녕하세요", "나"), said(2.0, 4.0, "반갑습니다", "상대")],
            ..new_meeting("면담")
        });
        h.bootstrap().await;
        let before = h.detail(&meeting.id).await;
        matches(&before["transcript"]["speakers"][1], &json!({"label": "상대", "name": "", "placeholder": "참석자 이름"}));
        matches(&before["transcript"]["lines"][1], &json!({"speakerName": "상대"}));

        h.run("meetings.renameSpeaker", json!({"id": meeting.id, "label": "나", "name": " 진행자 "})).await;
        let renamed = h.detail(&meeting.id).await;
        matches(&renamed["transcript"]["lines"][0], &json!({"speaker": "나", "speakerName": "진행자"}));
        assert!(text(&renamed["metaText"]).ends_with("진행자, 상대"));

        h.run("meetings.renameSpeaker", json!({"id": meeting.id, "label": "나", "name": ""})).await;
        matches(&h.detail(&meeting.id).await["transcript"]["lines"][0], &json!({"speakerName": "나"}));
    });
}

#[test]
fn meetings_reprocess_선점한_한_번만_돌고_녹음_파일이_없으면_시작하지_않는다() {
    let analyzer = GatedAnalyzer::new();
    app(Options { analyzer: Some(analyzer.clone()), ..Options::default() }, |h| async move {
        h.bootstrap().await;
        let reply = h.tell("meetings.start").await;
        h.tell("meetings.stop").await;
        analyzer.open();
        h.module.settled().await;
        assert_eq!(analyzer.calls.get(), 1);

        let again = json!({"id": reply["meetingID"], "summaryOnly": true});
        let (first, second) = join(h.run("meetings.reprocess", again.clone()), h.run("meetings.reprocess", again)).await;
        let mut started = [first["started"].as_bool().unwrap(), second["started"].as_bool().unwrap()];
        started.sort_unstable();
        assert_eq!(started, [false, true]);
        h.module.settled().await;
        assert_eq!(analyzer.calls.get(), 2);
        assert_eq!(h.rows()[0]["status"], "done");

        let no_audio =
            h.put(Meeting { status: MeetingStatus::Failed, failure_reason: Some("전사 실패: 파일 없음".to_owned()), ..new_meeting("파일 없음") });
        h.reload().await;
        assert_eq!(h.run("meetings.reprocess", json!({"id": no_audio.id})).await, json!({"started": false}));
        assert_eq!(h.run("meetings.reprocess", json!({"id": "없는-id"})).await, json!({"started": false}));
    });
}

#[test]
fn 실패한_미팅은_사유와_다시_처리_버튼의_문구를_싣는다() {
    app(Options::default(), |h| async move {
        let audio = h.directory.write("kept.caf", "pcm");
        let failed = |title: &str, reason: &str| Meeting {
            status: MeetingStatus::Failed,
            mic_audio_path: Some(audio.clone()),
            failure_reason: Some(reason.to_owned()),
            ..new_meeting(title)
        };
        let summary_failed = h.put(failed("요약 실패", "요약 실패: 시간 초과"));
        let transcribe_failed = h.put(failed("전사 실패", "전사 실패: 모델 없음"));
        h.bootstrap().await;
        assert_eq!(
            h.detail(&summary_failed.id).await["failure"],
            json!({"reason": "요약 실패: 시간 초과", "retry": {"label": "요약 다시", "help": "전사는 그대로 두고 요약만 다시 만듭니다."}})
        );
        assert_eq!(
            h.detail(&transcribe_failed.id).await["failure"],
            json!({"reason": "전사 실패: 모델 없음", "retry": {"label": "다시 처리", "help": "남은 녹음 파일로 전사부터 다시 처리합니다."}})
        );
    });
}

#[test]
fn meetings_rename_빈_제목은_무시한다() {
    app(Options::default(), |h| async move {
        let meeting = h.put(Meeting { status: MeetingStatus::Done, ..new_meeting("원래 제목") });
        h.bootstrap().await;
        h.run("meetings.rename", json!({"id": meeting.id, "title": "   "})).await;
        assert_eq!(h.rows()[0]["title"], "원래 제목");
        h.run("meetings.rename", json!({"id": meeting.id, "title": " 새 제목 "})).await;
        assert_eq!(h.rows()[0]["title"], "새 제목");
    });
}

#[test]
fn meetings_document_복사_저장용_본문과_파일_이름() {
    app(Options::default(), |h| async move {
        let meeting = h.put(Meeting {
            status: MeetingStatus::Done,
            scheduled_at: at(1_786_000_000),
            started_at: Some(at(1_786_000_000)),
            segments: vec![said(0.0, 2.0, "시작합니다", "나")],
            summary: "## 핵심\n- 범위 확정".to_owned(),
            ..new_meeting("위젯 킥오프")
        });
        h.bootstrap().await;
        let args = |kind: &str| json!({"id": meeting.id, "kind": kind});
        assert_eq!(h.run("meetings.document", args("summary")).await["text"], "## 핵심\n- 범위 확정");
        assert_eq!(h.run("meetings.document", args("transcript")).await["text"], "[00:00] 나: 시작합니다");
        let markdown = h.run("meetings.document", args("markdown")).await;
        assert!(text(&markdown["text"]).starts_with("# 위젯 킥오프\n"));
        assert!(text(&markdown["text"]).contains("## 전사\n\n[00:00] 나: 시작합니다"));
        assert!(re!(r"^\d{4}-\d{2}-\d{2}-위젯-킥오프\.md$").test(text(&markdown["fileName"])));
        refused(h.server.call("meetings.document", Some(args("pdf"))).await, "잘못된 인자입니다 (meetings.document): kind");
    });
}

#[test]
fn meetings_delete_행과_녹음_파일을_함께_지운다_녹음_중인_미팅은_지우지_않는다() {
    app(Options::default(), |h| async move {
        let id = finished(&h).await;
        let detail = h.detail(&id).await;
        let audio = text(&detail["audioPath"]);
        assert!(exists(audio));
        assert_eq!(h.run("meetings.delete", json!({"id": id})).await, json!({"deleted": true}));
        assert_eq!(h.list(), json!({"rows": [], "count": 0}));
        assert!(!exists(audio));

        let reply = h.tell("meetings.start").await;
        assert_eq!(h.run("meetings.delete", json!({"id": reply["meetingID"]})).await, json!({"deleted": false}));
        assert_eq!(h.list()["count"], 1);
        h.tell("meetings.stop").await;
    });
}

struct Seeded {
    weekly: Meeting,
    interview: Meeting,
}

fn seeded(h: &Harness) -> Seeded {
    let weekly = h.put(Meeting {
        status: MeetingStatus::Done,
        scheduled_at: at(2_000_000_000),
        started_at: Some(at(2_000_000_000)),
        ended_at: Some(at(2_000_000_000 + 1830)),
        paused_seconds: 30.0,
        summary: "## 결정\n- 금요일에 올린다".to_owned(),
        segments: vec![said(0.0, 2.0, "안녕하세요", "나"), said(2.0, 4.0, "위젯 범위를 정하죠", "상대1")],
        transcript: "[00:00] 나: 안녕하세요\n[00:02] 상대1: 위젯 범위를 정하죠".to_owned(),
        ..new_meeting("주간 회의")
    });
    let interview = h.put(Meeting { scheduled_at: at(1_900_000_000), ..new_meeting("면담") });
    Seeded { weekly, interview }
}

fn ids(meetings: &Value) -> Vec<&str> {
    items(meetings).iter().map(|meeting| text(&meeting["id"])).collect()
}

#[test]
fn 목록은_최근_순이고_검색어_상한을_받는다_길이는_멈춘_시간을_뺀_초다() {
    app(Options::default(), |h| async move {
        let Seeded { weekly, interview } = seeded(&h);
        h.bootstrap().await;
        let all = h.cli(CLI.meeting_list, json!({})).await;
        assert_eq!(ids(&all), [&weekly.id, &interview.id]);
        assert_eq!(
            all[0],
            json!({
                "id": weekly.id, "title": "주간 회의", "status": "done", "scheduledAt": weekly.scheduled_at,
                "startedAt": weekly.started_at, "endedAt": weekly.ended_at, "durationSeconds": 1800,
                "hasSummary": true, "hasTranscript": true,
            })
        );
        matches(&all[1], &json!({"hasSummary": false, "hasTranscript": false}));
        assert_eq!(ids(&h.cli(CLI.meeting_list, json!({"query": "위젯"})).await), [&weekly.id]);
        assert_eq!(items(&h.cli(CLI.meeting_list, json!({"limit": 1})).await).len(), 1);
    });
}

#[test]
fn 요약은_앱_db_의_것_전사는_붙인_이름으로_all_은_둘을_잇는다() {
    app(Options::default(), |h| async move {
        let Seeded { weekly, .. } = seeded(&h);
        h.bootstrap().await;
        let summary = h.cli(CLI.meeting_show, json!({"id": weekly.id[..8]})).await;
        assert_eq!(summary["text"], "## 결정\n- 금요일에 올린다");
        assert_eq!(summary["speakers"], json!([{"label": "나"}, {"label": "상대1"}]));

        let named = h.cli(CLI.meeting_rename_speaker, json!({"id": weekly.id, "label": "상대1", "name": " 홍길동 "})).await;
        assert_eq!(named["speakers"], json!([{"label": "나"}, {"label": "상대1", "name": "홍길동"}]));
        assert!(text(&named["text"]).contains("홍길동: 위젯 범위를 정하죠"));

        let all = h.cli(CLI.meeting_show, json!({"id": weekly.id, "part": "all"})).await;
        assert!(text(&all["text"]).starts_with("## 요약\n\n## 결정\n- 금요일에 올린다\n\n## 전사\n\n"));
        assert!(text(&all["text"]).contains("홍길동: 위젯 범위를 정하죠"));

        let cleared = h.cli(CLI.meeting_rename_speaker, json!({"id": weekly.id, "label": "상대1", "name": ""})).await;
        assert_eq!(cleared["speakers"][1], json!({"label": "상대1"}));
        let unknown = json!({"id": weekly.id, "label": "화자9", "name": "누구"});
        refused(h.server.call_cli(CLI.meeting_rename_speaker, Some(unknown), None).await, "없는 화자 라벨입니다: 화자9 (있는 라벨: 나, 상대1)");
    });
}

#[test]
fn 내보내기는_markdown_한_장과_파일_이름을_돌려주고_앱의_미팅은_그대로_둔다() {
    app(Options::default(), |h| async move {
        let Seeded { weekly, .. } = seeded(&h);
        h.bootstrap().await;
        h.cli(CLI.meeting_rename_speaker, json!({"id": weekly.id, "label": "상대1", "name": "홍길동"})).await;
        let exported = h.cli(CLI.meeting_export, json!({"id": weekly.id[..8]})).await;
        matches(&exported["meeting"], &json!({"id": weekly.id, "title": "주간 회의"}));
        assert!(re!(r"^\d{4}-\d{2}-\d{2}-주간-회의\.md$").test(text(&exported["fileName"])));
        let markdown = text(&exported["markdown"]);
        assert!(markdown.starts_with("# 주간 회의\n"));
        assert!(markdown.contains("- 화자: 나, 홍길동"));
        assert!(markdown.contains("## 요약\n\n## 결정\n- 금요일에 올린다"));
        assert!(markdown.contains("홍길동: 위젯 범위를 정하죠"));
        assert!(ids(&h.cli(CLI.meeting_list, json!({})).await).contains(&weekly.id.as_str()));
        refused(h.server.call_cli(CLI.meeting_export, Some(json!({"id": "없는미팅"})), None).await, "없는 미팅 id 입니다: 없는미팅");
    });
}

#[test]
fn 이름_바꾸기는_목록_주제까지_갱신하고_빈_제목은_거절한다() {
    app(Options::default(), |h| async move {
        let Seeded { interview, .. } = seeded(&h);
        h.bootstrap().await;
        let renamed = h.cli(CLI.meeting_rename, json!({"id": interview.id, "title": " 1:1 면담 "})).await;
        matches(&renamed, &json!({"title": "1:1 면담"}));
        assert!(titles(&h.rows()).contains(&"1:1 면담"));
        let blank = json!({"id": interview.id, "title": "  "});
        refused(h.server.call_cli(CLI.meeting_rename, Some(blank), None).await, "제목을 입력해 주십시오.");
        refused(h.server.call_cli(CLI.meeting_show, Some(json!({"id": "없는미팅"})), None).await, "없는 미팅 id 입니다: 없는미팅");
    });
}

#[test]
fn 삭제는_지운_미팅을_돌려주고_녹음_중인_미팅은_까닭과_함께_거절한다() {
    app(Options::default(), |h| async move {
        let Seeded { interview, .. } = seeded(&h);
        h.bootstrap().await;
        let deleted = h.cli(CLI.meeting_delete, json!({"id": interview.id})).await;
        matches(&deleted, &json!({"id": interview.id, "title": "면담"}));
        assert!(!ids(&h.cli(CLI.meeting_list, json!({})).await).contains(&interview.id.as_str()));

        let reply = h.tell("meetings.start").await;
        let recording = json!({"id": reply["meetingID"]});
        refused(h.server.call_cli(CLI.meeting_delete, Some(recording), None).await, "녹음 중인 미팅은 지울 수 없습니다.");
        h.tell("meetings.stop").await;
    });
}
