#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::fs;
use std::future::Future;
use std::rc::Rc;
use std::sync::Once;

use feature_meetings::meeting::{Meeting, TranscriptSegment, meeting_schema};
use feature_meetings::meeting_host_profile::{MeetingHostProfile, MeetingPaths};
use feature_meetings::ports::{
    AudioMixing, CallSignaling, ConferencingWindow, MeetingRecording, MeetingSummarizing, MeetingSummary, MixInput, RecordedAudio, TrackProbing, Transcribing,
};
use feature_meetings::store::{LocalMeetingStore, MEETING_KIND};
use jskit::rt::{self, LocalFuture, boxed, ready};
use jskit::{Result, Value};
use server_data::sys::{basename, join};
use server_data::{LocalStore, ProcessResult, ProcessRunOptions, ProcessRunning};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale, to_iso};
use tempfile::TempDir;

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

pub fn run<T>(work: impl Future<Output = T>) -> T {
    korean();
    rt::run(work)
}

pub fn at(epoch_seconds: i64) -> String {
    to_iso(epoch_seconds * 1000)
}

pub fn seg(start: f64, end: f64, text: &str) -> TranscriptSegment {
    TranscriptSegment { speaker: None, start, end, text: text.to_owned() }
}

pub fn said(start: f64, end: f64, text: &str, speaker: &str) -> TranscriptSegment {
    TranscriptSegment { speaker: Some(speaker.to_owned()), ..seg(start, end, text) }
}

#[track_caller]
pub fn matches(actual: &Value, expected: &Value) {
    assert!(covers(actual, expected), "기대한 모양이 아니다\n  실제: {actual}\n  기대: {expected}");
}

fn covers(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Object(actual), Value::Object(expected)) => expected.iter().all(|(key, value)| actual.get(key).is_some_and(|actual| covers(actual, value))),
        (Value::Array(actual), Value::Array(expected)) => {
            actual.len() == expected.len() && actual.iter().zip(expected).all(|(actual, expected)| covers(actual, expected))
        }
        (Value::Number(actual), Value::Number(expected)) => actual.as_f64() == expected.as_f64(),
        _ => actual == expected,
    }
}

pub struct TempFolder {
    folder: TempDir,
}

impl TempFolder {
    pub fn new(prefix: &str) -> Self {
        TempFolder { folder: tempfile::Builder::new().prefix(&format!("{prefix}-")).tempdir().unwrap() }
    }

    pub fn path(&self) -> &str {
        self.folder.path().to_str().unwrap()
    }

    pub fn join(&self, name: &str) -> String {
        join(&[self.path(), name])
    }

    pub fn write(&self, name: &str, content: &str) -> String {
        let path = self.join(name);
        fs::write(&path, content).unwrap();
        path
    }
}

pub fn exists(path: &str) -> bool {
    fs::exists(path).unwrap()
}

pub struct MadeStore {
    pub local: Rc<LocalStore>,
    pub store: Rc<LocalMeetingStore>,
}

impl MadeStore {
    pub fn put(&self, meeting: &Meeting) {
        self.local.upsert(MEETING_KIND, meeting).unwrap();
    }

    pub fn fetch(&self, id: &str) -> Option<Meeting> {
        self.local.fetch(MEETING_KIND, id, &meeting_schema()).unwrap()
    }

    pub fn fetch_all(&self) -> Vec<Meeting> {
        self.local.fetch_all(MEETING_KIND, &meeting_schema(), None).unwrap()
    }
}

pub fn make_store() -> MadeStore {
    let local = LocalStore::temporary().unwrap();
    MadeStore { store: LocalMeetingStore::new(local.clone()), local }
}

pub fn meeting_profile(base: &str) -> MeetingHostProfile {
    MeetingHostProfile {
        app_support_name: basename(base),
        display_name: "meeting".to_owned(),
        paths: MeetingPaths {
            support_directory: base.to_owned(),
            recordings: join(&[base, "recordings"]),
            models: join(&[base, "models"]),
            diarization: join(&[base, "diarization"]),
        },
    }
}

#[derive(Default)]
pub struct CopyingFfmpeg {
    pub calls: RefCell<Vec<Vec<String>>>,
}

impl ProcessRunning for CopyingFfmpeg {
    fn run(&self, executable: &str, args: &[&str], _options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.calls.borrow_mut().push(std::iter::once(&executable).chain(args).map(|word| (*word).to_owned()).collect());
        let input = args.iter().position(|arg| *arg == "-i").and_then(|at| args.get(at + 1));
        let result = |exit_code, stderr: &str| ProcessResult { exit_code, stdout: String::new(), stderr: stderr.to_owned(), stdout_bytes: None };
        let (Some(input), Some(output)) = (input, args.last()) else { return ready(Ok(result(1, "인자 없음"))) };
        ready(fs::copy(input, output).map(|_| result(0, "")).map_err(Into::into))
    }
}

#[derive(Default)]
pub struct FakeRecorder {
    pub started: RefCell<Vec<String>>,
    pub stopped: Cell<usize>,
    pub paused_states: RefCell<Vec<bool>>,
}

impl MeetingRecording for FakeRecorder {
    fn start(&self, meeting_id: &str) -> LocalFuture<Result<()>> {
        self.started.borrow_mut().push(meeting_id.to_owned());
        ready(Ok(()))
    }

    fn stop(&self) -> LocalFuture<Result<RecordedAudio>> {
        self.stopped.set(self.stopped.get() + 1);
        ready(Ok(RecordedAudio { system_audio_path: Some("/tmp/fake.mov".to_owned()), mic_path: Some("/tmp/fake.caf".to_owned()), ..RecordedAudio::default() }))
    }

    fn set_paused(&self, paused: bool) {
        self.paused_states.borrow_mut().push(paused);
    }
}

pub struct FakeTranscriber;

impl Transcribing for FakeTranscriber {
    fn transcribe(&self, _audio_path: &str, _hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        ready(Ok(vec![seg(0.0, 5.0, "위젯 개선 건 논의합시다"), seg(5.0, 10.0, "다음 주까지 스펙 정리하겠습니다")]))
    }
}

pub struct PassthroughMixer;

impl AudioMixing for PassthroughMixer {
    fn mix_for_transcription(&self, input: MixInput) -> LocalFuture<Result<Option<String>>> {
        ready(Ok(input.mic.or(input.system)))
    }
}

pub struct FakeAnalyzer;

impl MeetingSummarizing for FakeAnalyzer {
    fn summarize(&self, _prompt: &str, _title: &str) -> LocalFuture<Result<MeetingSummary>> {
        ready(Ok(MeetingSummary { summary: "## 핵심 내용\n- 위젯 개선 논의".to_owned() }))
    }
}

#[derive(Clone, Copy, Default)]
pub struct FakeProbe {
    pub system_has_speech: bool,
    pub track_duration: Option<f64>,
}

impl TrackProbing for FakeProbe {
    fn has_speech(&self, path: Option<&str>) -> LocalFuture<Result<bool>> {
        ready(Ok(path.is_some() && self.system_has_speech))
    }

    fn duration(&self, _path: Option<&str>) -> LocalFuture<Result<Option<f64>>> {
        ready(Ok(self.track_duration))
    }
}

pub fn absent_file_probe() -> Rc<dyn TrackProbing> {
    Rc::new(FakeProbe::default())
}

pub type Meddling = Rc<dyn Fn() -> LocalFuture<()>>;

pub struct MeddlingTranscriber(pub Meddling);

impl Transcribing for MeddlingTranscriber {
    fn transcribe(&self, _audio_path: &str, _hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        let meddling = (self.0)();
        boxed(async move {
            meddling.await;
            Ok(vec![seg(0.0, 3.0, "위젯 개선 건 논의")])
        })
    }
}

pub struct CountingTranscriber {
    pub calls: Cell<usize>,
    text: String,
}

impl CountingTranscriber {
    pub fn new(text: &str) -> Rc<Self> {
        Rc::new(CountingTranscriber { calls: Cell::new(0), text: text.to_owned() })
    }
}

impl Transcribing for CountingTranscriber {
    fn transcribe(&self, _audio_path: &str, _hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        self.calls.set(self.calls.get() + 1);
        ready(Ok(vec![seg(0.0, 3.0, &self.text)]))
    }
}

#[derive(Default)]
pub struct FakeCallSignals {
    on_mic: RefCell<Option<String>>,
    window: RefCell<Option<ConferencingWindow>>,
}

impl FakeCallSignals {
    pub fn set(&self, on_mic: Option<&str>, window: Option<ConferencingWindow>) {
        self.on_mic.replace(on_mic.map(str::to_owned));
        self.window.replace(window);
    }
}

impl CallSignaling for FakeCallSignals {
    fn conferencing_app_on_microphone(&self) -> LocalFuture<Result<Option<String>>> {
        ready(Ok(self.on_mic.borrow().clone()))
    }

    fn conferencing_window(&self, _bundle_id: &str) -> LocalFuture<Result<Option<ConferencingWindow>>> {
        ready(Ok(self.window.borrow().clone()))
    }
}
