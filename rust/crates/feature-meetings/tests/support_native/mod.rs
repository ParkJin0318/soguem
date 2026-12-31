#![allow(dead_code)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::rc::Rc;
use std::sync::Once;

use feature_meetings::async_stream::AsyncStream;
use feature_meetings::meeting::TranscriptSegment;
use feature_meetings::ports::{Diarizing, TrackProbing, Transcribing};
use feature_meetings::transcript_coverage::TranscriptGap;
use feature_meetings::transcription::{LocalTranscriptionPipeline, TranscriptionInput, TranscriptionPipelineInit, TranscriptionResult};
use jskit::rt::{self, Deferred, LocalFuture, ready};
use jskit::{Error, Result};
use server_data::sys::basename;
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};

pub const RESOURCES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/resources");

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
        unsafe {
            std::env::set_var("MEETING_RESOURCES", RESOURCES);
            std::env::set_var("SOGUEM_CLI_CACHE_DIR", env!("CARGO_TARGET_TMPDIR"));
            std::env::set_var("MEETING_AUDIO_HELPER", std::env::current_exe().unwrap());
        }
    });
}

pub fn run<T>(work: impl Future<Output = T>) -> T {
    korean();
    rt::run(work)
}

pub fn seg(start: f64, end: f64, text: &str) -> TranscriptSegment {
    TranscriptSegment { speaker: None, start, end, text: text.to_owned() }
}

pub fn said(start: f64, end: f64, text: &str, speaker: &str) -> TranscriptSegment {
    TranscriptSegment { speaker: Some(speaker.to_owned()), ..seg(start, end, text) }
}

pub fn gap(start: f64, end: f64) -> TranscriptGap {
    TranscriptGap { start, end }
}

pub fn texts(segments: &[TranscriptSegment]) -> Vec<&str> {
    segments.iter().map(|segment| segment.text.as_str()).collect()
}

pub fn speakers(segments: &[TranscriptSegment]) -> Vec<Option<&str>> {
    segments.iter().map(|segment| segment.speaker.as_deref()).collect()
}

#[track_caller]
pub fn note_of(result: &TranscriptionResult) -> &str {
    result.diarization_note.as_deref().expect("메모가 있어야 한다")
}

pub fn by_file(files: &[(&str, &[TranscriptSegment])]) -> HashMap<String, Vec<TranscriptSegment>> {
    files.iter().map(|(name, segments)| ((*name).to_owned(), segments.to_vec())).collect()
}

pub fn pipeline(transcriber: Rc<dyn Transcribing>, probe: FakeProbe) -> TranscriptionPipelineInit {
    TranscriptionPipelineInit { transcriber, diarizer: None, probe: Rc::new(probe), glossary: String::new(), normalizer: None }
}

pub async fn transcribed(init: TranscriptionPipelineInit, input: TranscriptionInput) -> TranscriptionResult {
    LocalTranscriptionPipeline::new(init).run(input).await.unwrap()
}

pub fn mixed(path: &str) -> TranscriptionInput {
    TranscriptionInput { mixed: path.to_owned(), ..TranscriptionInput::default() }
}

pub fn tracks() -> TranscriptionInput {
    TranscriptionInput { system: Some("/tmp/m-system.mov".to_owned()), mic: Some("/tmp/m-mic.caf".to_owned()), ..mixed("/tmp/m.mixed.m4a") }
}

pub struct Received<T> {
    pub values: Rc<RefCell<Vec<T>>>,
    pub done: Deferred<()>,
}

pub fn collect<T: 'static>(stream: Rc<AsyncStream<T>>) -> Received<T> {
    let values: Rc<RefCell<Vec<T>>> = Rc::default();
    let into = values.clone();
    let done = rt::start(async move {
        while let Some(value) = stream.next().await {
            into.borrow_mut().push(value);
        }
    });
    Received { values, done }
}

#[derive(Clone, Copy)]
pub struct FakeProbe {
    system_has_speech: bool,
    track_duration: Option<f64>,
}

impl FakeProbe {
    pub fn new(system_has_speech: bool) -> Self {
        FakeProbe { system_has_speech, track_duration: None }
    }

    pub fn lasting(system_has_speech: bool, duration: f64) -> Self {
        FakeProbe { system_has_speech, track_duration: Some(duration) }
    }
}

impl TrackProbing for FakeProbe {
    fn has_speech(&self, path: Option<&str>) -> LocalFuture<Result<bool>> {
        ready(Ok(path.is_some() && self.system_has_speech))
    }

    fn duration(&self, _path: Option<&str>) -> LocalFuture<Result<Option<f64>>> {
        ready(Ok(self.track_duration))
    }
}

pub type Failure = Box<dyn Fn() -> Error>;

#[derive(Default)]
pub struct FakeDiarizer {
    pub turns_by_file: HashMap<String, Vec<TranscriptSegment>>,
    pub failure: Option<Failure>,
}

impl FakeDiarizer {
    #[allow(clippy::new_ret_no_self)]
    pub fn new(files: &[(&str, &[TranscriptSegment])]) -> Rc<dyn Diarizing> {
        Rc::new(FakeDiarizer { turns_by_file: by_file(files), failure: None })
    }

    pub fn failing(failure: impl Fn() -> Error + 'static) -> Rc<dyn Diarizing> {
        Rc::new(FakeDiarizer { failure: Some(Box::new(failure)), ..FakeDiarizer::default() })
    }
}

impl Diarizing for FakeDiarizer {
    fn diarize(&self, audio_path: &str) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        ready(match &self.failure {
            Some(failure) => Err(failure()),
            None => Ok(self.turns_by_file.get(&basename(audio_path)).cloned().unwrap_or_default()),
        })
    }
}

pub struct FixedTranscriber(pub Vec<TranscriptSegment>);

impl FixedTranscriber {
    pub fn two_sentences() -> Rc<Self> {
        Rc::new(FixedTranscriber(vec![seg(0.0, 5.0, "위젯 개선 건 논의합시다"), seg(5.0, 10.0, "다음 주까지 스펙 정리하겠습니다")]))
    }

    pub fn three_lines() -> Rc<Self> {
        Rc::new(FixedTranscriber(vec![seg(0.0, 4.0, "이번 스펙 정리했습니다"), seg(5.0, 9.0, "네 확인했습니다"), seg(10.0, 14.0, "그럼 다음 주에 뵙겠습니다")]))
    }
}

impl Transcribing for FixedTranscriber {
    fn transcribe(&self, _audio_path: &str, _hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        ready(Ok(self.0.clone()))
    }
}

pub struct TrackAwareTranscriber(HashMap<String, Vec<TranscriptSegment>>);

impl TrackAwareTranscriber {
    pub fn new(files: &[(&str, &[TranscriptSegment])]) -> Rc<Self> {
        Rc::new(TrackAwareTranscriber(by_file(files)))
    }
}

impl Transcribing for TrackAwareTranscriber {
    fn transcribe(&self, audio_path: &str, _hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        ready(Ok(self.0.get(&basename(audio_path)).cloned().unwrap_or_default()))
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
pub struct HintRecordingTranscriber {
    pub hints: RefCell<Vec<Option<String>>>,
}

impl Transcribing for HintRecordingTranscriber {
    fn transcribe(&self, _audio_path: &str, hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        self.hints.borrow_mut().push(hint.map(str::to_owned));
        ready(Ok(vec![seg(0.0, 1.0, "한 줄")]))
    }
}

pub struct GapFillingTranscriber {
    pub lines_per_clip: usize,
    pub loops: bool,
}

impl Transcribing for GapFillingTranscriber {
    fn transcribe(&self, _audio_path: &str, _hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        ready(Ok(vec![seg(0.0, 10.0, "1패스가 받아쓴 앞머리")]))
    }

    fn transcribe_clips(&self, _audio_path: &str, _hint: Option<&str>, clips: &[TranscriptGap]) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        let line = |clip: &TranscriptGap, index: usize| {
            let span = (clip.end - clip.start).max(0.0) / self.lines_per_clip as f64;
            let text = if self.loops { "같은 말".to_owned() } else { format!("되찾은 문장 {index}") };
            seg(clip.start + span * index as f64, clip.start + span * (index + 1) as f64, &text)
        };
        let filled = clips.iter().flat_map(|clip| (0..self.lines_per_clip).map(move |index| (clip, index)));
        ready(Ok(filled.map(|(clip, index)| line(clip, index)).collect()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RecordedCall {
    pub executable: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
}

pub struct FakeRunner {
    pub calls: RefCell<Vec<RecordedCall>>,
    result: ProcessResult,
}

impl FakeRunner {
    pub fn new(exit_code: i64, stdout: &str, stderr: &str) -> Rc<Self> {
        let result = ProcessResult { exit_code, stdout: stdout.to_owned(), stderr: stderr.to_owned(), stdout_bytes: None };
        Rc::new(FakeRunner { calls: RefCell::default(), result })
    }

    pub fn args(&self, index: usize) -> Vec<String> {
        self.calls.borrow()[index].args.clone()
    }
}

impl ProcessRunning for FakeRunner {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        self.calls.borrow_mut().push(RecordedCall {
            executable: executable.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: options.current_directory,
        });
        ready(Ok(self.result.clone()))
    }
}
