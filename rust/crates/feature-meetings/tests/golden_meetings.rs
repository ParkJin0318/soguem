mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Once;

use feature_meetings::async_stream::AsyncStream;
use feature_meetings::call_detector::{CallDetection, CallDetector, CallDetectorInit};
use feature_meetings::meeting::{
    Meeting, TranscriptMerger, TranscriptSegment, display_segments, meeting_schema, names_surviving_retranscription, reprocesses_summary_only, speaker_labels,
    transcription_hint,
};
use feature_meetings::meeting_document::MeetingDocument;
use feature_meetings::meeting_list::{MeetingList, summary_preview};
use feature_meetings::meeting_summary_prompt::{MeetingSummaryPrompt, SummaryPromptInput};
use feature_meetings::module::presentation::{app_meeting_document, app_meeting_export, list_rows, meeting_detail, row_model};
use feature_meetings::ports::{AudioNormalizing, CallSignaling, ConferencingWindow, Diarizing, TrackProbing, Transcribing};
use feature_meetings::transcript_coverage::{TranscriptCoverage, TranscriptGap};
use feature_meetings::transcription::{LocalTranscriptionPipeline, TranscriptionInput, TranscriptionPipelineInit};
use indexmap::IndexMap;
use jskit::json::{equals, stringify, to_value};
use jskit::rt::{self, Deferred, LocalFuture, Unsubscribe, boxed, ready};
use jskit::{Error, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use shared_base::from_iso;
use shared_protocol::MeetingListRow;
use soguem_tools::AppMeetingPart;

fn golden(name: &str) -> Value {
    static ZONE: Once = Once::new();
    ZONE.call_once(|| unsafe { std::env::set_var("TZ", "America/New_York") });
    support::korean();
    let path = format!("{}/tests/golden/{name}.json", env!("CARGO_MANIFEST_DIR"));
    jskit::json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[track_caller]
fn rows(value: &Value) -> &[Value] {
    let rows = value.as_array().unwrap();
    assert!(!rows.is_empty());
    rows
}

#[track_caller]
fn read<T: DeserializeOwned>(value: &Value) -> T {
    serde_json::from_value(value.clone()).unwrap()
}

#[track_caller]
fn same(actual: impl Serialize, expected: &Value, about: &Value) {
    let actual = to_value(actual);
    assert!(equals(&actual, expected), "다르다\n  러스트: {actual}\n  원본: {expected}\n  입력: {about}");
}

fn parse(raw: &Value) -> Option<Meeting> {
    meeting_schema().parse(raw).ok().map(|value| serde_json::from_value(value).unwrap())
}

#[test]
fn 미팅_읽기와_저장_모양이_골든과_글자까지_같다() {
    let golden = golden("meetings");
    for row in rows(&golden["meetings"]) {
        assert_eq!(stringify(&parse(&row["raw"]).unwrap()), row["stored"].as_str().unwrap(), "{}", row["raw"]);
    }
    for row in rows(&golden["accepted"]) {
        assert_eq!(parse(&row[0]).map(|meeting| stringify(&meeting)).as_deref(), row[1].as_str(), "{}", row[0]);
    }
}

#[test]
fn 미팅_문서와_화면_모양이_골든과_같다() {
    let golden = golden("meetings");
    for row in rows(&golden["meetings"]) {
        let raw = &row["raw"];
        let meeting = parse(raw).unwrap();
        same(display_segments(&meeting), &row["segments"], raw);
        same(speaker_labels(&meeting), &row["labels"], raw);
        same(transcription_hint(&meeting), &row["hint"], raw);
        same(names_surviving_retranscription(&meeting.speaker_names), &row["surviving"], raw);
        same(reprocesses_summary_only(&meeting), &row["summaryOnly"], raw);
        let gaps = meeting.coverage.as_ref().map(|coverage| coverage.gaps.as_slice()).unwrap_or_default();
        same(TranscriptMerger::plain_text(&meeting.segments, &meeting.speaker_names, gaps), &row["withGaps"], raw);
        same(MeetingDocument::markdown(&meeting), &row["markdown"], raw);
        same(MeetingDocument::file_name(&meeting), &row["fileName"], raw);
        same(MeetingDocument::link_timecodes(&meeting.summary), &row["links"], raw);
        same(summary_preview(&meeting), &row["preview"], raw);
        same(MeetingList::match_snippet(&meeting, row["query"].as_str().unwrap()), &row["snippet"], row);
        let mut shown = to_value(MeetingListRow::Meeting(row_model(&meeting, 0)));
        shown.as_object_mut().unwrap().remove("rev");
        same(shown, &row["row"], raw);
        same(meeting_detail(&meeting), &row["detail"], raw);
        let parts = [AppMeetingPart::Summary, AppMeetingPart::Transcript, AppMeetingPart::All];
        same(parts.map(|part| app_meeting_document(&meeting, part)), &row["parts"], raw);
        same(app_meeting_export(&meeting), &row["exported"], raw);
    }
}

#[test]
fn 미팅_목록과_화자_합치기가_골든과_같다() {
    let golden = golden("meetings");
    let meetings: Vec<Rc<Meeting>> = rows(&golden["meetings"]).iter().map(|row| Rc::new(parse(&row["raw"]).unwrap())).collect();
    for row in rows(&golden["lists"]) {
        let chosen: Vec<_> = read::<Vec<usize>>(&row["chosen"]).into_iter().map(|at| meetings[at].clone()).collect();
        let kept = MeetingList::filter(&chosen, row["query"].as_str().unwrap());
        same(kept.iter().map(|meeting| &meeting.id).collect::<Vec<_>>(), &row["filtered"], row);
        let listed = list_rows(&chosen, |meeting| row_model(meeting, 0), from_iso(row["now"].as_str().unwrap()));
        let brief: Vec<Value> = listed
            .iter()
            .map(|row| match row {
                MeetingListRow::Header(header) => json!([header.id, header.title, header.is_first]),
                MeetingListRow::Meeting(meeting) => json!(meeting.id),
            })
            .collect();
        same(brief, &row["rows"], row);
    }
    for row in rows(&golden["merges"]) {
        same(TranscriptMerger::merge(&read::<Vec<_>>(&row["transcript"]), &read::<Vec<_>>(&row["turns"])), &row["merged"], row);
    }
}

#[test]
fn 요약_프롬프트가_골든과_글자까지_같다() {
    for row in rows(&golden("summary-prompt")) {
        let input = &row["input"];
        let coverage: Option<TranscriptCoverage> = input.get("coverage").map(read);
        let prompt = MeetingSummaryPrompt::build(SummaryPromptInput {
            title: input["title"].as_str().unwrap(),
            transcript: input["transcript"].as_str().unwrap(),
            glossary: input["glossary"].as_str().unwrap(),
            speaker_names: &read::<IndexMap<String, String>>(&input["speakerNames"]),
            coverage: coverage.as_ref(),
            language: input.get("language").and_then(Value::as_str),
        });
        assert_eq!(prompt, row["prompt"].as_str().unwrap(), "{input}");
    }
}

struct Script {
    script: Value,
    calls: RefCell<Vec<Value>>,
}

impl Script {
    fn call(&self, call: Value) {
        self.calls.borrow_mut().push(call);
    }
}

struct Played(Rc<Script>);
struct PlayedWithClips(Rc<Script>);

fn heard(script: &Script, audio_path: &str, hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
    script.call(json!(["transcribe", audio_path, hint]));
    let copied = audio_path.strip_prefix("/copy/").and_then(|name| name.strip_suffix(".wav")).map(|name| format!("/r/{name}"));
    let segments = script.script["heard"].get(copied.as_deref().unwrap_or(audio_path)).map(read);
    ready(segments.ok_or_else(|| Error::msg("받아쓰지 못했다")))
}

impl Transcribing for Played {
    fn transcribe(&self, audio_path: &str, hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        heard(&self.0, audio_path, hint)
    }
}

impl Transcribing for PlayedWithClips {
    fn transcribe(&self, audio_path: &str, hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        heard(&self.0, audio_path, hint)
    }

    fn transcribe_clips(&self, audio_path: &str, hint: Option<&str>, clips: &[TranscriptGap]) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        self.0.call(json!(["clips", audio_path, hint, clips]));
        let refill = &self.0.script["refill"];
        if refill == "fail" {
            return ready(Err(Error::msg("다시 받아쓰지 못했다")));
        }
        let lines = refill["lines"].as_u64().unwrap() as usize;
        let texts: Vec<String> = read(&refill["texts"]);
        let spoken = clips.iter().enumerate().flat_map(|(at, clip)| {
            let width = (clip.end - clip.start) / lines as f64;
            let texts = &texts;
            (0..lines).map(move |line| TranscriptSegment {
                speaker: None,
                start: clip.start + width * line as f64,
                end: clip.start + width * (line + 1) as f64,
                text: texts[(at + line) % texts.len()].clone(),
            })
        });
        ready(Ok(spoken.collect()))
    }
}

impl TrackProbing for Played {
    fn has_speech(&self, path: Option<&str>) -> LocalFuture<Result<bool>> {
        self.0.call(json!(["hasSpeech", path]));
        ready(Ok(path.is_some() && self.0.script["online"] == true))
    }

    fn duration(&self, path: Option<&str>) -> LocalFuture<Result<Option<f64>>> {
        self.0.call(json!(["duration", path]));
        ready(Ok(self.0.script["duration"].as_f64()))
    }
}

impl Diarizing for Played {
    fn diarize(&self, audio_path: &str) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        self.0.call(json!(["diarize", audio_path]));
        let turns = &self.0.script["turns"];
        ready(if turns == "fail" { Err(Error::msg("모델이 없다")) } else { Ok(read(&turns[audio_path])) })
    }
}

impl AudioNormalizing for Played {
    fn normalize(&self, path: &str) -> LocalFuture<Result<String>> {
        self.0.call(json!(["normalize", path]));
        ready(self.0.script["copies"][path].as_str().map(str::to_owned).ok_or_else(|| Error::msg("ffmpeg 실패")))
    }

    fn discard(&self, path: &str) {
        self.0.call(json!(["discard", path]));
    }
}

#[test]
fn 전사_순서와_결과가_골든과_같다() {
    let golden = golden("pipeline");
    support::run(async {
        for row in rows(&golden) {
            let script = Rc::new(Script { script: row["script"].clone(), calls: RefCell::default() });
            let given = |name: &str| !script.script[name].is_null();
            let played = Rc::new(Played(script.clone()));
            let transcriber: Rc<dyn Transcribing> = if given("refill") { Rc::new(PlayedWithClips(script.clone())) } else { played.clone() };
            let pipeline = LocalTranscriptionPipeline::new(TranscriptionPipelineInit {
                transcriber,
                diarizer: given("turns").then(|| played.clone() as Rc<dyn Diarizing>),
                probe: played.clone(),
                glossary: read(&script.script["glossary"]),
                normalizer: given("copies").then(|| played.clone() as Rc<dyn AudioNormalizing>),
            });
            let input = &row["input"];
            let word = |name: &str| input.get(name).map(read::<String>);
            let result = pipeline
                .run(TranscriptionInput {
                    mixed: word("mixed").unwrap(),
                    system: word("system"),
                    mic: word("mic"),
                    mic_start_offset: input.get("micStartOffset").map_or(0.0, read),
                    hint: word("hint"),
                    normalize: input.get("normalize").is_some_and(read),
                })
                .await;
            let mut shown = match result {
                Ok(result) => json!({"value": {"segments": result.segments, "diarizationNote": result.diarization_note, "coverage": result.coverage}}),
                Err(error) => json!({"error": error.to_string()}),
            };
            if let Some(value) = shown.get_mut("value").and_then(Value::as_object_mut) {
                value.retain(|_, field| !field.is_null());
            }
            same(shown, &row["result"], row);
            same(&*script.calls.borrow(), &row["calls"], row);
        }
    });
}

#[derive(Default)]
struct Stage {
    observes: bool,
    log: RefCell<Vec<Value>>,
    heard: RefCell<Vec<Value>>,
    mic: RefCell<Option<String>>,
    window: RefCell<Option<ConferencingWindow>>,
    poke: RefCell<Option<Rc<dyn Fn()>>>,
    wake: RefCell<Option<Deferred<()>>>,
}

impl Stage {
    fn log(&self, entry: Value) {
        self.log.borrow_mut().push(entry);
    }
}

struct Signals(Rc<Stage>);

impl CallSignaling for Signals {
    fn conferencing_app_on_microphone(&self) -> LocalFuture<Result<Option<String>>> {
        self.0.log(json!(["mic"]));
        ready(Ok(self.0.mic.borrow().clone()))
    }

    fn conferencing_window(&self, bundle_id: &str) -> LocalFuture<Result<Option<ConferencingWindow>>> {
        self.0.log(json!(["window", bundle_id]));
        ready(Ok(self.0.window.borrow().clone()))
    }

    fn observe(&self, on_change: Rc<dyn Fn()>) -> Option<Unsubscribe> {
        if !self.0.observes {
            return None;
        }
        self.0.log(json!(["observe"]));
        self.0.poke.replace(Some(on_change));
        let stage = self.0.clone();
        Some(Rc::new(move || {
            stage.log(json!(["unobserve"]));
            stage.poke.take();
        }))
    }
}

fn listen(stage: &Rc<Stage>, stream: Rc<AsyncStream<Option<CallDetection>>>, name: &Value) {
    let (stage, name) = (stage.clone(), name.clone());
    rt::spawn(async move {
        while let Some(detection) = stream.next().await {
            stage.heard.borrow_mut().push(json!([name, detection.map(|found| json!([found.app_name, found.bundle_id, found.window_title]))]));
        }
        stage.heard.borrow_mut().push(json!([name, "ended"]));
    });
}

async fn play(row: &Value) {
    let stage = Rc::new(Stage { observes: read(&row["observes"]), ..Stage::default() });
    let time = Rc::new(Cell::new(1_790_812_800_000_i64));
    let (clock, sleeping) = (time.clone(), stage.clone());
    let detector = CallDetector::new(CallDetectorInit {
        poll_interval: None,
        now: Some(Rc::new(move || clock.get())),
        sleep: Some(Rc::new(move |seconds, signal| {
            sleeping.log(json!(["sleep", seconds]));
            let woken = Deferred::new();
            sleeping.wake.replace(Some(woken.clone()));
            boxed(async move {
                let _ = signal.race(woken.wait()).await;
            })
        })),
        signals: Rc::new(Signals(stage.clone())),
    });
    for (at, step) in rows(&row["steps"]).iter().enumerate() {
        let action = &step[0];
        match action[0].as_str().unwrap() {
            "listen" => listen(&stage, detector.detections(), &action[1]),
            "set" => {
                stage.mic.replace(read(&action[1]));
                stage
                    .window
                    .replace(action[2].as_object().map(|window| ConferencingWindow { app_name: read(&window["appName"]), title: read(&window["title"]) }));
                let poke = stage.poke.borrow().clone();
                if let Some(poke) = poke {
                    poke();
                }
            }
            "wake" => {
                time.set(time.get() + action[1].as_i64().unwrap());
                if let Some(wake) = &*stage.wake.borrow() {
                    wake.resolve(());
                }
            }
            "tick" => {
                time.set(time.get() + action[1].as_i64().unwrap());
                detector.tick(time.get()).await.unwrap();
            }
            "suppress" => detector.set_suppressed(true),
            "release" => detector.set_suppressed(false),
            "stop" => detector.stop(),
            other => panic!("모르는 걸음 {other}"),
        }
        for _ in 0..20 {
            rt::tick().await;
        }
        let about = json!({"at": at, "steps": row["steps"]});
        same(stage.log.take(), &step[1], &about);
        same(stage.heard.take(), &step[2], &about);
    }
}

#[test]
fn 통화_감지_시간선이_골든과_같다() {
    let golden = golden("call-detector");
    support::run(async {
        for row in rows(&golden) {
            play(row).await;
        }
    });
}
