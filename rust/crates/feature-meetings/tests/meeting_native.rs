mod support_native;

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use feature_meetings::audio_gain::AudioGain;
use feature_meetings::call_detector::{CallDetection, CallDetector, CallDetectorInit, suggested_title};
use feature_meetings::diarization_setup::{DIARIZATION_ENVIRONMENT, bundled_script_path, diarization_setup, diarization_setup_with};
use feature_meetings::environment_setup::{MeetingEnvironment, MeetingSetupCommand, MeetingSetupPaths, meeting_setup_command};
use feature_meetings::meeting::TranscriptSegment;
use feature_meetings::meeting_settings::TRANSCRIPTION_LANGUAGE_OPTIONS;
use feature_meetings::native::tiny_asr::transcription_setup;
use feature_meetings::ports::{CallSignaling, ConferencingWindow};
use feature_meetings::resources::resources_directory;
use feature_meetings::transcript_coverage::{TranscriptCoverage, coverage_note, has_loss, missing_ratio, missing_seconds};
use feature_meetings::transcription::{TranscriptRecovery, TranscriptionInput, TranscriptionPipelineInit};
use jskit::Result;
use jskit::rt::{LocalFuture, Unsubscribe, ready, sleep};
use jskit::time::now_ms;
use server_data::sys::{basename, exists, join};
use server_data::{ProcessError, ProcessErrorKind, TRANSCRIPTION_LANGUAGES, transcription_models, transcription_setup_script};
use support_native::{
    FakeDiarizer, FakeProbe, FixedTranscriber, GapFillingTranscriber, HintRecordingTranscriber, Received, TrackAwareTranscriber, collect, gap, korean, mixed,
    note_of, pipeline, run, said, seg, speakers, texts, tracks, transcribed,
};

#[test]
fn bundles_diarization_script() {
    korean();
    let path = bundled_script_path().unwrap();
    assert_eq!(basename(&path), "diarize.py");
    assert!(fs::read_to_string(&path).unwrap().contains("MEETING_DIARIZATION_ROOT"));
}

#[test]
fn reports_missing_pieces_by_name() {
    korean();
    let home = tempfile::tempdir().unwrap();
    let setup = diarization_setup_with(home.path().join("없는-루트").to_str().unwrap(), None);
    assert!(!setup.is_ready);
    assert_eq!(setup.script_path, None);
    assert!(setup.missing.iter().any(|piece| piece.contains("diarize.py")));
    assert!(setup.missing.iter().any(|piece| piece.contains("venv")));
    assert_eq!(setup.summary, "화자 구분 환경이 없어 화자를 나누지 않습니다. 설정의 미팅 카드에서 설치합니다.");
}

#[test]
fn 옛_판의_venv_패키지_표식_없음_는_준비되지_않은_것으로_읽고_설치_스크립트가_같은_표식을_남긴다() {
    korean();
    let home = tempfile::Builder::new().prefix("diarization-").tempdir().unwrap();
    let root = home.path();
    let python = root.join("venv/bin/python3");
    fs::create_dir_all(root.join("venv/bin")).unwrap();
    fs::write(&python, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&python, fs::Permissions::from_mode(0o755)).unwrap();
    fs::create_dir_all(root.join("models/sherpa-onnx-pyannote-segmentation-3-0")).unwrap();
    fs::write(root.join("models/sherpa-onnx-pyannote-segmentation-3-0/model.onnx"), "").unwrap();
    fs::write(root.join("models/3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx"), "").unwrap();
    let support = root.to_str().unwrap();
    let stale = diarization_setup(support);
    assert!(!stale.is_ready);
    assert_eq!(stale.missing, ["화자 구분 패키지(onnxruntime·scipy)"]);

    fs::write(root.join(DIARIZATION_ENVIRONMENT), "").unwrap();
    assert!(diarization_setup(support).is_ready);
    let script = fs::read_to_string(join(&[&resources_directory().unwrap(), "setup-diarization.sh"])).unwrap();
    assert!(script.contains(&format!("touch \"$ROOT/{DIARIZATION_ENVIRONMENT}\"")));
}

#[test]
fn 전사는_고를_수_있는_언어의_모델과_말소리_감지_모델이_다_있어야_준비된_것이다() {
    korean();
    let home = tempfile::Builder::new().prefix("transcription-").tempdir().unwrap();
    let support = home.path().to_str().unwrap();
    assert_eq!(TRANSCRIPTION_LANGUAGE_OPTIONS.iter().map(|option| option.value).collect::<Vec<_>>(), TRANSCRIPTION_LANGUAGES);
    let models = transcription_models(support);
    fs::create_dir_all(&models).unwrap();
    for name in ["ko.tzf", "en.tzf", "ja.tzf", "silero_vad.onnx"] {
        let setup = transcription_setup(support);
        assert!(!setup.is_ready);
        assert!(setup.missing.contains(&"전사 모델".to_owned()), "{name}");
        fs::write(join(&[&models, name]), "").unwrap();
    }
    assert!(!transcription_setup(support).missing.contains(&"전사 모델".to_owned()));
}

const PATHS: MeetingSetupPaths<'static> = MeetingSetupPaths { support_directory: "/data", diarization: "/data/diarization" };

#[test]
fn 설치_명령은_번들에_든_스크립트를_그_환경이_놓일_폴더로_돌린다() {
    korean();
    let diarization = join(&[&resources_directory().unwrap(), "setup-diarization.sh"]);
    for (environment, script, folder) in [
        (MeetingEnvironment::Transcription, transcription_setup_script().unwrap(), "/data"),
        (MeetingEnvironment::Diarization, diarization, "/data/diarization"),
    ] {
        let command = meeting_setup_command(environment, PATHS).unwrap();
        assert_eq!(command.executable, "/bin/bash");
        assert_eq!(command.args, [script, folder.to_owned()]);
        assert!(exists(&command.args[0]));
        assert!(fs::read_to_string(&command.args[0]).unwrap().contains("echo \"▸ "));
    }
}

#[test]
fn 화면_기록_권한은_녹음_도구에_요청을_맡긴다() {
    korean();
    let executable = std::env::current_exe().unwrap().to_str().unwrap().to_owned();
    let expected = MeetingSetupCommand { executable, args: vec!["screen-access".to_owned(), "--request".to_owned()] };
    assert_eq!(meeting_setup_command(MeetingEnvironment::ScreenCapture, PATHS).unwrap(), expected);
}

const RATE: usize = 16_000;

fn speech_of(level: f64, noise: f64, seconds: usize) -> Vec<f32> {
    let amplitude = |index: usize| if (index / 1600).is_multiple_of(4) { level } else { noise };
    let sample = |index: usize| if index.is_multiple_of(2) { amplitude(index) } else { -amplitude(index) };
    (0..RATE * seconds).map(|index| sample(index) as f32).collect()
}

fn speech(level: f64, noise: f64) -> Vec<f32> {
    speech_of(level, noise, 4)
}

fn measured(samples: &[f32]) -> feature_meetings::audio_gain::AudioLevel {
    AudioGain::measure(samples, AudioGain::SAMPLE_RATE)
}

fn window(samples: &mut [f32]) {
    AudioGain::normalize_windowed(samples, AudioGain::SAMPLE_RATE, AudioGain::WINDOW_SECONDS);
}

fn within_unit(samples: &[f32]) -> bool {
    samples.iter().all(|sample| (-1.0..=1.0).contains(sample))
}

#[test]
fn windowed_gain_lifts_the_quiet_half_that_one_scalar_cannot() {
    let loud = speech_of(0.30, 0.03, 60);
    let faint = speech_of(0.006, 0.0006, 60);

    let mut single = [loud.clone(), faint].concat();
    let mut windowed = single.clone();
    AudioGain::normalize(&mut single);
    window(&mut windowed);

    let quiet_start = loud.len() + RATE * 10;
    let single_quiet = measured(&single[quiet_start..]).speech;
    let windowed_quiet = measured(&windowed[quiet_start..]).speech;

    assert!(windowed_quiet > single_quiet * 3.0);
    assert!(windowed_quiet > 0.04);
}

#[test]
fn windowed_gain_never_clips() {
    let mut samples = speech_of(0.02, 0.002, 90);
    window(&mut samples);
    assert!(within_unit(&samples));
}

#[test]
fn windowed_gain_ramps_between_windows() {
    let mut samples = [speech_of(0.30, 0.03, 30), speech_of(0.006, 0.0006, 30)].concat();
    AudioGain::normalize_windowed(&mut samples, 16_000.0, 30.0);

    let before = measured(&samples[RATE * 29..RATE * 30]).speech;
    let after = measured(&samples[RATE * 30..RATE * 31]).speech;
    assert!(before > 0.0 && after > 0.0);
    assert!(after / before < 20.0);
}

#[test]
fn windowed_gain_falls_back_for_short_audio() {
    let mut windowed = speech(0.02, 0.002);
    let mut single = windowed.clone();
    window(&mut windowed);
    AudioGain::normalize(&mut single);
    assert!(windowed == single);
}

#[test]
fn measure_separates_speech_from_noise_floor() {
    let level = measured(&speech(0.02, 0.002));
    assert!((level.speech - 0.02).abs() < 0.002);
    assert!((level.noise - 0.002).abs() < 0.0005);
    assert!(level.peak > 0.015);
}

#[test]
fn speech_is_detected_at_any_distance() {
    for attenuation in [1.0, 0.25, 0.1, 0.03] {
        assert!(AudioGain::has_speech(&measured(&speech(0.02 * attenuation, 0.002 * attenuation))), "{attenuation}");
    }
}

#[test]
fn continuous_speech_over_a_high_floor_is_still_amplified() {
    let mut samples = speech_of(0.02, 0.009, 90);
    assert!(AudioGain::has_speech(&measured(&samples)));
    window(&mut samples);
    assert!(measured(&samples).speech > 0.05);
    assert!(within_unit(&samples));
}

#[test]
fn steady_noise_without_speech_is_still_rejected() {
    let mut state = 0x9e37_79b9_u32;
    let mut random = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        f64::from(state) / f64::from(u32::MAX)
    };
    let hiss: Vec<f32> = (0..RATE * 4).map(|_| (random() * 0.04 - 0.02) as f32).collect();
    assert!(!AudioGain::has_speech(&measured(&hiss)));
}

#[test]
fn silence_is_rejected() {
    assert!(!AudioGain::has_speech(&measured(&speech(0.004, 0.003))));
    assert!(!AudioGain::has_speech(&measured(&vec![0.0; RATE])));
}

#[test]
fn gain_lifts_quiet_speech_without_clipping() {
    let samples = speech(0.01, 0.001);
    let gain = AudioGain::factor(&measured(&samples));
    assert!(gain > 3.0);
    let louder = AudioGain::amplified(&samples, gain);
    assert!(within_unit(&louder));
    assert!(measured(&louder).speech > 0.05);
}

#[test]
fn loud_enough_audio_is_left_alone() {
    let samples = speech(0.3, 0.02);
    assert_eq!(AudioGain::factor(&measured(&samples)), 1.0);
    assert!(AudioGain::normalized(&samples) == samples);
    let mut in_place = samples.clone();
    AudioGain::normalize(&mut in_place);
    assert!(in_place == samples);
}

#[test]
fn in_place_normalize_matches_the_copying_one() {
    let samples = speech(0.01, 0.001);
    let mut in_place = samples.clone();
    AudioGain::normalize(&mut in_place);
    assert!(in_place == AudioGain::normalized(&samples));
}

#[test]
fn noise_is_not_amplified() {
    assert_eq!(AudioGain::factor(&measured(&speech(0.004, 0.003))), 1.0);
}

fn hinted(input: TranscriptionInput, hint: &str) -> TranscriptionInput {
    TranscriptionInput { hint: Some(hint.to_owned()), ..input }
}

#[test]
fn pipeline_merges_glossary_with_meeting_hint() {
    run(async {
        let transcriber = Rc::new(HintRecordingTranscriber::default());
        let init = TranscriptionPipelineInit { glossary: "온프레미스, QR 스캔".to_owned(), ..pipeline(transcriber.clone(), FakeProbe::new(false)) };
        transcribed(init, hinted(mixed("/tmp/m.m4a"), "팀 주간회의, 이영희")).await;
        assert_eq!(*transcriber.hints.borrow(), [Some("팀 주간회의, 이영희, 온프레미스, QR 스캔".to_owned())]);
    });
}

#[test]
fn pipeline_passes_no_hint_when_nothing_to_say() {
    run(async {
        let transcriber = Rc::new(HintRecordingTranscriber::default());
        transcribed(pipeline(transcriber.clone(), FakeProbe::new(false)), hinted(mixed("/tmp/m.m4a"), "")).await;
        assert_eq!(*transcriber.hints.borrow(), [None]);
    });
}

#[test]
fn both_tracks_get_the_same_hint() {
    run(async {
        let transcriber = Rc::new(HintRecordingTranscriber::default());
        transcribed(pipeline(transcriber.clone(), FakeProbe::new(true)), hinted(tracks(), "팀 주간회의")).await;
        assert_eq!(*transcriber.hints.borrow(), [Some("팀 주간회의".to_owned()), Some("팀 주간회의".to_owned())]);
    });
}

fn call_lines() -> Rc<TrackAwareTranscriber> {
    TrackAwareTranscriber::new(&[
        ("m-mic.caf", &[seg(0.0, 4.0, "이번 스펙 정리했습니다")]),
        ("m-system.mov", &[seg(5.0, 9.0, "네 확인했습니다"), seg(10.0, 14.0, "그럼 다음 주에 뵙겠습니다")]),
    ])
}

#[test]
fn online_call_labels_mic_as_me_and_system_as_others() {
    run(async {
        let init = TranscriptionPipelineInit {
            diarizer: Some(FakeDiarizer::new(&[("m-system.mov", &[said(4.5, 9.5, "", "S1"), said(9.5, 15.0, "", "S2")])])),
            ..pipeline(call_lines(), FakeProbe::new(true))
        };
        let result = transcribed(init, tracks()).await;
        assert_eq!(speakers(&result.segments), [Some("나"), Some("상대1"), Some("상대2")]);
        assert_eq!(result.segments[0].text, "이번 스펙 정리했습니다");
        assert_eq!(result.diarization_note, None);
    });
}

#[test]
fn mic_segments_shift_by_start_offset() {
    run(async {
        let transcriber =
            TrackAwareTranscriber::new(&[("m-mic.caf", &[seg(0.0, 3.0, "제가 먼저 말합니다")]), ("m-system.mov", &[seg(1.0, 4.0, "상대가 이어 말합니다")])]);
        let shifted = transcribed(pipeline(transcriber, FakeProbe::new(true)), TranscriptionInput { mic_start_offset: 2.5, ..tracks() }).await;
        let mine = shifted.segments.iter().find(|segment| segment.speaker.as_deref() == Some("나")).unwrap();
        assert_eq!((mine.start, mine.end), (2.5, 5.5));
        assert_eq!(speakers(&shifted.segments), [Some("상대"), Some("나")]);
    });
}

#[test]
fn offline_meeting_numbers_speakers_without_claiming_me() {
    run(async {
        let turns = [said(0.0, 4.5, "", "S1"), said(4.5, 9.5, "", "S2"), said(9.5, 15.0, "", "S1")];
        let init = TranscriptionPipelineInit {
            diarizer: Some(FakeDiarizer::new(&[("m-mic.caf", &turns)])),
            ..pipeline(FixedTranscriber::three_lines(), FakeProbe::new(false))
        };
        let result = transcribed(init, tracks()).await;
        assert_eq!(speakers(&result.segments), [Some("화자1"), Some("화자2"), Some("화자1")]);
        assert!(result.segments.iter().all(|segment| segment.speaker.as_deref() != Some("나")));
    });
}

#[test]
fn diarization_failure_is_reported_not_swallowed() {
    run(async {
        let failure = || ProcessError::new(ProcessErrorKind::LaunchFailed, "python3 없음", None).into();
        let init =
            TranscriptionPipelineInit { diarizer: Some(FakeDiarizer::failing(failure)), ..pipeline(FixedTranscriber::three_lines(), FakeProbe::new(false)) };
        let result = transcribed(init, tracks()).await;
        assert!(result.segments.iter().all(|segment| segment.speaker.is_none()));
        assert!(note_of(&result).contains("실패"));
    });
}

#[test]
fn missing_diarizer_is_reported() {
    run(async {
        let result = transcribed(pipeline(FixedTranscriber::three_lines(), FakeProbe::new(false)), tracks()).await;
        assert!(note_of(&result).contains("설정되지 않아"));
    });
}

#[test]
fn online_call_splits_me_and_other_without_diarizer() {
    run(async {
        let result = transcribed(pipeline(call_lines(), FakeProbe::new(true)), tracks()).await;
        assert_eq!(speakers(&result.segments), [Some("나"), Some("상대"), Some("상대")]);
        assert!(note_of(&result).contains("한 사람으로 묶었"));
    });
}

#[test]
fn drops_segments_overlapping_what_pass_one_already_has() {
    let existing = [seg(0.0, 10.0, "이미 있는 말")];
    let recovered = [seg(8.0, 12.0, "가장자리에 걸린 중복"), seg(20.0, 25.0, "진짜 되찾은 말")];
    let kept = TranscriptRecovery::accept(&recovered, &existing, &[gap(10.0, 30.0)]);
    assert_eq!(texts(&kept), ["진짜 되찾은 말"]);
}

#[test]
fn drops_a_looped_clip_but_keeps_the_others() {
    let looped = (0..6).map(|index| seg(10.0 + f64::from(index), 11.0 + f64::from(index), "스프레드 시트에 링크 남겨놨어요"));
    let recovered: Vec<_> = looped.chain([seg(40.0, 45.0, "멀쩡한 문장")]).collect();
    let kept = TranscriptRecovery::accept(&recovered, &[], &[gap(10.0, 20.0), gap(35.0, 50.0)]);
    assert_eq!(texts(&kept), ["멀쩡한 문장"]);
}

#[test]
fn does_not_call_three_short_acknowledgements_a_loop() {
    let short: Vec<_> = (0..3).map(|index| seg(10.0 + f64::from(index), 11.0 + f64::from(index), "네.")).collect();
    assert!(!TranscriptRecovery::is_loop(&short));
}

fn filling(lines_per_clip: usize, loops: bool) -> TranscriptionPipelineInit {
    pipeline(Rc::new(GapFillingTranscriber { lines_per_clip, loops }), FakeProbe::lasting(false, 120.0))
}

#[test]
fn second_pass_fills_what_the_first_pass_left_empty() {
    run(async {
        let result = transcribed(filling(1, false), mixed("/tmp/m.m4a")).await;
        assert_eq!(texts(&result.segments), ["1패스가 받아쓴 앞머리", "되찾은 문장 0"]);
        let coverage = result.coverage.as_ref().unwrap();
        assert!(!has_loss(coverage));
        assert!(coverage.recovered_seconds > 100.0);
        assert!(note_of(&result).contains("재전사로 채웠습니다"));
    });
}

#[test]
fn looped_second_pass_changes_nothing() {
    run(async {
        let result = transcribed(filling(8, true), mixed("/tmp/m.m4a")).await;
        assert_eq!(texts(&result.segments), ["1패스가 받아쓴 앞머리"]);
        let coverage = result.coverage.unwrap();
        assert_eq!(coverage.recovered_seconds, 0.0);
        assert_eq!(coverage.gaps, [gap(10.0, 120.0)]);
    });
}

#[test]
fn transcriber_without_clip_support_keeps_pass_one() {
    run(async {
        let init = pipeline(FixedTranscriber::two_sentences(), FakeProbe::lasting(false, 120.0));
        let result = transcribed(init, mixed("/tmp/m.m4a")).await;
        assert_eq!(result.segments.len(), 2);
        let coverage = result.coverage.unwrap();
        assert_eq!(coverage.gaps, [gap(10.0, 120.0)]);
        assert_eq!(coverage.recovered_seconds, 0.0);
    });
}

#[test]
fn recovered_segments_get_the_same_speaker_labels() {
    run(async {
        let turns = [said(0.0, 10.0, "", "S1"), said(10.0, 120.0, "", "S2")];
        let init = TranscriptionPipelineInit { diarizer: Some(FakeDiarizer::new(&[("m.m4a", &turns)])), ..filling(1, false) };
        let result = transcribed(init, mixed("/tmp/m.m4a")).await;
        assert_eq!(speakers(&result.segments).last(), Some(&Some("화자2")));
    });
}

fn measure(segments: &[TranscriptSegment], duration: f64) -> Option<TranscriptCoverage> {
    TranscriptCoverage::measure(segments, duration, TranscriptCoverage::MINIMUM_GAP, 0.0)
}

#[test]
fn counts_gaps_at_head_middle_and_tail() {
    korean();
    let segments = [seg(60.0, 90.0, "여기서 시작합니다"), seg(150.0, 180.0, "다시 이어집니다")];
    let coverage = measure(&segments, 240.0).unwrap();
    assert_eq!(coverage.gaps, [gap(0.0, 60.0), gap(90.0, 150.0), gap(180.0, 240.0)]);
    assert_eq!(missing_seconds(&coverage), 180.0);
    assert!(coverage_note(&coverage).unwrap().contains("3곳"));
}

#[test]
fn ignores_short_pauses() {
    korean();
    let segments = [seg(0.0, 10.0, "한 마디"), seg(18.0, 30.0, "숨 쉬고 다음 마디")];
    let coverage = measure(&segments, 35.0).unwrap();
    assert!(!has_loss(&coverage));
    assert_eq!(coverage_note(&coverage), None);
}

#[test]
fn handles_overlapping_and_unsorted_segments() {
    let segments = [said(5.0, 12.0, "네", "상대1"), said(0.0, 30.0, "길게 말합니다", "나")];
    assert_eq!(measure(&segments, 35.0).unwrap().gaps, []);
}

#[test]
fn skips_measurement_without_duration() {
    assert_eq!(measure(&[seg(0.0, 5.0, "짧게")], 0.0), None);
}

#[test]
fn pipeline_measures_after_transcription() {
    run(async {
        let init = pipeline(FixedTranscriber::two_sentences(), FakeProbe::lasting(false, 120.0));
        let coverage = transcribed(init, mixed("/tmp/m.m4a")).await.coverage.unwrap();
        assert_eq!(coverage.gaps, [gap(10.0, 120.0)]);
        assert!(missing_ratio(&coverage) > 0.9);
    });
}

#[test]
fn pipeline_leaves_coverage_empty_when_duration_unknown() {
    run(async {
        let init = pipeline(FixedTranscriber::two_sentences(), FakeProbe::new(false));
        assert_eq!(transcribed(init, mixed("/tmp/m.m4a")).await.coverage, None);
    });
}

#[derive(Default)]
struct FakeCallSignals {
    on_mic: RefCell<Option<String>>,
    window: RefCell<Option<ConferencingWindow>>,
}

impl FakeCallSignals {
    fn set(&self, on_mic: Option<&str>, window: Option<ConferencingWindow>) {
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

type Observers = Rc<RefCell<BTreeMap<usize, Rc<dyn Fn()>>>>;

#[derive(Default)]
struct ObservableCallSignals {
    signals: FakeCallSignals,
    observers: Observers,
    subscribed: Cell<usize>,
    reads: Cell<usize>,
}

impl ObservableCallSignals {
    fn set(&self, on_mic: Option<&str>, window: Option<ConferencingWindow>) {
        self.signals.set(on_mic, window);
        let observers: Vec<_> = self.observers.borrow().values().cloned().collect();
        for observer in observers {
            observer();
        }
    }
}

impl CallSignaling for ObservableCallSignals {
    fn conferencing_app_on_microphone(&self) -> LocalFuture<Result<Option<String>>> {
        self.reads.set(self.reads.get() + 1);
        self.signals.conferencing_app_on_microphone()
    }

    fn conferencing_window(&self, bundle_id: &str) -> LocalFuture<Result<Option<ConferencingWindow>>> {
        self.signals.conferencing_window(bundle_id)
    }

    fn observe(&self, on_change: Rc<dyn Fn()>) -> Option<Unsubscribe> {
        let id = self.subscribed.replace(self.subscribed.get() + 1);
        self.observers.borrow_mut().insert(id, on_change);
        let observers = self.observers.clone();
        Some(Rc::new(move || {
            observers.borrow_mut().remove(&id);
        }))
    }
}

const CHROME: &str = "com.google.Chrome";

fn meet() -> CallDetection {
    CallDetection { app_name: "Google Chrome".to_owned(), bundle_id: CHROME.to_owned(), window_title: "팀 위클리 - Google Meet".to_owned() }
}

fn tab(title: &str) -> Option<ConferencingWindow> {
    Some(ConferencingWindow { app_name: "Google Chrome".to_owned(), title: title.to_owned() })
}

fn meet_window() -> Option<ConferencingWindow> {
    tab("팀 위클리 - Google Meet")
}

struct Watch {
    signals: Rc<FakeCallSignals>,
    detector: Rc<CallDetector>,
    received: Received<Option<CallDetection>>,
    start: i64,
}

impl Watch {
    fn new() -> Self {
        let signals = Rc::new(FakeCallSignals::default());
        let detector = CallDetector::new(CallDetectorInit { poll_interval: Some(3600.0), ..CallDetectorInit::new(signals.clone()) });
        let received = collect(detector.detections());
        Watch { signals, detector, received, start: now_ms() }
    }

    async fn tick(&self, seconds: f64) {
        self.detector.tick(self.start + (seconds * 1000.0) as i64).await.unwrap();
    }

    fn so_far(&self) -> Vec<Option<CallDetection>> {
        self.received.values.borrow().clone()
    }

    async fn finish(self) -> Vec<Option<CallDetection>> {
        self.detector.stop();
        self.received.done.wait().await;
        self.received.values.take()
    }
}

#[test]
fn rises_only_after_debounce() {
    run(async {
        let watch = Watch::new();
        watch.signals.set(Some(CHROME), meet_window());
        watch.tick(0.0).await;
        watch.tick(1.0).await;
        assert_eq!(watch.so_far(), []);

        watch.tick(1.5).await;
        let received = watch.finish().await;
        assert_eq!(received.into_iter().flatten().collect::<Vec<_>>(), [meet()]);
    });
}

#[test]
fn mic_alone_is_not_a_call() {
    run(async {
        let watch = Watch::new();
        watch.signals.set(None, meet_window());
        watch.tick(0.0).await;
        watch.tick(30.0).await;
        assert_eq!(watch.finish().await, []);
    });
}

#[test]
fn detects_call_without_any_conferencing_window() {
    run(async {
        let watch = Watch::new();
        watch.signals.set(Some("com.tinyspeck.slackmacgap"), None);
        watch.tick(0.0).await;
        watch.tick(2.0).await;
        let detected: Vec<_> = watch.finish().await.into_iter().flatten().collect();
        assert_eq!(detected.len(), 1);
        assert_eq!(suggested_title(&detected[0]), "Slack");
    });
}

#[test]
fn keeps_first_title_while_call_continues() {
    run(async {
        let watch = Watch::new();
        watch.signals.set(Some(CHROME), meet_window());
        watch.tick(0.0).await;
        watch.tick(2.0).await;
        watch.signals.set(Some(CHROME), tab("다른 탭"));
        watch.tick(4.0).await;
        watch.tick(6.0).await;
        assert_eq!(watch.finish().await, [Some(meet())]);
    });
}

#[test]
fn falls_only_after_longer_debounce() {
    run(async {
        for (gap, expected) in [(10.0, 1), (30.0, 2)] {
            let watch = Watch::new();
            watch.signals.set(Some(CHROME), meet_window());
            watch.tick(0.0).await;
            watch.tick(6.0).await;

            watch.signals.set(None, None);
            watch.tick(7.0).await;
            watch.tick(7.0 + gap).await;
            let received = watch.finish().await;

            assert_eq!(received.len(), expected, "{gap}");
            if expected == 2 {
                assert_eq!(received.last(), Some(&None));
            }
        }
    });
}

#[test]
fn suppressed_while_recording() {
    run(async {
        let watch = Watch::new();
        watch.detector.set_suppressed(true);
        watch.signals.set(Some(CHROME), meet_window());
        watch.tick(0.0).await;
        watch.tick(60.0).await;
        assert_eq!(watch.finish().await, []);
    });
}

#[test]
fn observing_detector_wakes_only_on_changes_and_debounce_deadlines() {
    run(async {
        let signals = Rc::new(ObservableCallSignals::default());
        let clock = Rc::new(Cell::new(now_ms()));
        let sleeps: Rc<RefCell<Vec<f64>>> = Rc::default();
        let (reading, winding, slept) = (clock.clone(), clock.clone(), sleeps.clone());
        let detector = CallDetector::new(CallDetectorInit {
            now: Some(Rc::new(move || reading.get())),
            sleep: Some(Rc::new(move |seconds, signal| {
                slept.borrow_mut().push(seconds);
                if !signal.aborted() {
                    winding.set(winding.get() + (seconds * 1000.0) as i64);
                }
                ready(())
            })),
            ..CallDetectorInit::new(signals.clone())
        });
        let Received { values, done } = collect(detector.detections());
        sleep(5).await;
        assert_eq!(signals.observers.borrow().len(), 1);
        assert_eq!(signals.reads.get(), 1);
        assert!(sleeps.borrow().is_empty());

        signals.set(Some(CHROME), meet_window());
        sleep(5).await;
        assert_eq!(*values.borrow(), [Some(meet())]);
        assert_eq!(*sleeps.borrow(), [1.5]);

        signals.set(None, None);
        sleep(5).await;
        assert_eq!(*values.borrow(), [Some(meet()), None]);
        assert_eq!(*sleeps.borrow(), [1.5, 15.0]);
        assert_eq!(signals.reads.get(), 5);

        detector.set_suppressed(true);
        signals.set(Some(CHROME), meet_window());
        sleep(5).await;
        assert_eq!(*values.borrow(), [Some(meet()), None]);
        detector.set_suppressed(false);
        sleep(5).await;
        assert_eq!(*values.borrow(), [Some(meet()), None, Some(meet())]);

        detector.stop();
        done.wait().await;
        assert_eq!(signals.observers.borrow().len(), 0);
    });
}

#[test]
fn suggested_title_falls_back_to_app_name() {
    let bare = CallDetection { app_name: "Slack".to_owned(), bundle_id: "com.tinyspeck.slackmacgap".to_owned(), window_title: String::new() };
    assert_eq!(suggested_title(&bare), "Slack");
    assert_eq!(suggested_title(&meet()), "팀 위클리 - Google Meet");
}
