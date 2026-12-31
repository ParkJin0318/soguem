mod support_native;

use std::cell::{Cell, RefCell};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

use feature_meetings::meeting::TranscriptSegment;
use feature_meetings::native::audio_helper::{
    HelperCallSignals, HelperMixer, HelperProbe, HelperRecorder, HelperRecorderOptions, HelperSpawning, local_helper,
};
use feature_meetings::native::tiny_asr::{TinyAsrOptions, TinyAsrTranscriber};
use feature_meetings::ports::{
    AudioMixing, CallSignaling, ConferencingWindow, Diarizing, MeetingRecording, MixInput, RecordedAudio, RecordingLevels, TrackProbing, Transcribing,
};
use feature_meetings::transcription::SherpaDiarizer;
use jskit::Result;
use jskit::rt;
use serde_json::json;
use server_host::HelperProcess;
use support_native::{FakeRunner, RecordedCall, collect, gap, run, said, texts};
use tempfile::TempDir;

struct FakeHelper {
    path: String,
    dir: TempDir,
}

impl FakeHelper {
    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(name)).unwrap()
    }
}

fn fake_helper(body: &str) -> FakeHelper {
    let dir = tempfile::Builder::new().prefix("inv-helper-").tempdir().unwrap();
    let path = dir.path().join("meeting-audio");
    std::fs::write(&path, format!("#!/bin/bash\necho \"$@\" >> \"{}/argv.log\"\n{body}\n", dir.path().display())).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    FakeHelper { path: path.to_str().unwrap().to_owned(), dir }
}

const RECORDER: &str = r#"
echo '{"event":"started"}'
echo '{"event":"level","value":0.5,"system":0.25}'
while read -r line; do
  case "$line" in
    pause) echo '{"event":"paused"}' ;;
    resume) echo '{"event":"resumed"}' ;;
    stop) echo '{"event":"stopped","mic":"/rec/m1-mic.m4a","system":"/rec/m1-system.m4a","micStartOffset":0.25}'; exit 0 ;;
  esac
  echo "$line" >> "$(dirname "$0")/commands.log"
done
echo '{"event":"stopped","reason":"stdin-closed","micStartOffset":0}'
"#;

fn recorder(helper: &FakeHelper, boosts_input_volume: Option<bool>) -> HelperRecorder {
    HelperRecorder::new(HelperRecorderOptions { spawn: local_helper(&helper.path), recordings_directory: "/rec".to_owned(), boosts_input_volume })
}

#[track_caller]
fn fails<T: std::fmt::Debug>(result: Result<T>, expected: &str) {
    let message = result.expect_err("던져야 한다").to_string();
    assert!(message.contains(expected), "{message}");
}

async fn recorded_levels(helper: &FakeHelper) -> Vec<RecordingLevels> {
    let recorder = recorder(helper, None);
    recorder.start("m1").await.unwrap();
    let levels = collect(recorder.levels().unwrap());
    recorder.stop().await.unwrap();
    levels.done.wait().await;
    levels.values.take()
}

#[test]
fn started_를_받아야_start_가_끝나고_stop_은_헬퍼가_알려_준_경로를_돌려준다() {
    run(async {
        let helper = fake_helper(RECORDER);
        let recorder = recorder(&helper, Some(false));
        recorder.start("m1").await.unwrap();
        recorder.set_paused(true);
        recorder.set_paused(false);
        let audio = recorder.stop().await.unwrap();
        let expected =
            RecordedAudio { system_audio_path: Some("/rec/m1-system.m4a".to_owned()), mic_path: Some("/rec/m1-mic.m4a".to_owned()), mic_start_offset: 0.25 };
        assert_eq!(audio, expected);
        assert_eq!(helper.read("argv.log").trim(), "record /rec m1 --no-boost");
        assert_eq!(helper.read("commands.log").trim().split('\n').collect::<Vec<_>>(), ["pause", "resume"]);
    });
}

#[test]
fn 트랙_레벨을_흘려_주고_녹음이_끝나면_흐름도_끝난다() {
    run(async {
        let levels = recorded_levels(&fake_helper(RECORDER)).await;
        assert_eq!(levels, [RecordingLevels { mic: 0.5, system: Some(0.25) }]);
    });
}

#[test]
fn 시스템_레벨을_싣지_않는_옛_헬퍼의_표본은_마이크만_담는다() {
    run(async {
        let levels = recorded_levels(&fake_helper(&RECORDER.replace(",\"system\":0.25", ""))).await;
        assert_eq!(levels, [RecordingLevels { mic: 0.5, system: None }]);
    });
}

#[test]
fn 녹음_도중_헬퍼가_죽으면_레벨_흐름이_끝난다() {
    run(async {
        let helper = fake_helper("echo '{\"event\":\"started\"}'\nsleep 0.05\nexit 3");
        let recorder = recorder(&helper, None);
        recorder.start("m1").await.unwrap();
        let levels = collect(recorder.levels().unwrap());
        levels.done.wait().await;
        assert_eq!(levels.values.take(), []);
    });
}

#[test]
fn 헬퍼가_error_를_내면_start_가_그_문구로_실패한다() {
    run(async {
        let helper = fake_helper(r#"echo '{"event":"error","message":"탭을 만들 수 없습니다"}'; exit 1"#);
        fails(recorder(&helper, None).start("m1").await, "탭을 만들 수 없습니다");
    });
}

#[test]
fn 헬퍼가_아무_말_없이_죽으면_start_가_실패한다() {
    run(async {
        let helper = fake_helper("exit 7");
        fails(recorder(&helper, None).start("m1").await, "종료 코드 7");
    });
}

#[test]
fn 녹음_도중_헬퍼가_죽으면_stop_이_실패한다() {
    run(async {
        let helper = fake_helper("echo '{\"event\":\"started\"}'; read -r line; exit 9");
        let recorder = recorder(&helper, None);
        recorder.start("m1").await.unwrap();
        fails(recorder.stop().await, "종료 코드 9");
    });
}

#[test]
fn 녹음_중이_아닐_때_stop_은_던진다() {
    run(async {
        let helper = fake_helper(RECORDER);
        fails(recorder(&helper, None).stop().await, "녹음 중이 아닙니다");
    });
}

fn mix_input(system: &str, mic: &str, mic_start_offset: f64) -> MixInput {
    MixInput { system: Some(system.to_owned()), mic: Some(mic.to_owned()), mic_start_offset }
}

#[test]
fn mix_는_output_경로를_트랙이_없으면_없음을_돌려준다() {
    run(async {
        let helper = fake_helper(r#"if [ "$4" = "--system" ]; then echo '{"output":"/rec/a.mixed.m4a"}'; else echo '{}'; fi"#);
        let mixer = HelperMixer::new(&helper.path);
        let mixed = mixer.mix_for_transcription(mix_input("/rec/a.m4a", "/rec/b.m4a", 1.5)).await.unwrap();
        assert_eq!(mixed.as_deref(), Some("/rec/a.mixed.m4a"));
        assert_eq!(mixer.mix_for_transcription(MixInput::default()).await.unwrap(), None);
        assert_eq!(helper.read("argv.log").split('\n').next(), Some("mix --offset 1.5 --system /rec/a.m4a --mic /rec/b.m4a"));
    });
}

#[test]
fn mix_가_error_를_내면_그_문구로_던진다() {
    run(async {
        let helper = fake_helper(r#"echo '{"error":"오디오 트랙을 읽을 수 없습니다: a.m4a"}'; exit 1"#);
        let mixed = HelperMixer::new(&helper.path).mix_for_transcription(mix_input("a", "b", 0.0)).await;
        fails(mixed, "오디오 트랙을 읽을 수 없습니다");
    });
}

#[test]
fn probe_는_값을_읽고_경로가_없거나_헬퍼가_실패하면_말_없음_길이_없음이다() {
    run(async {
        let helper = fake_helper(r#"echo '{"duration":12.5,"hasSpeech":true}'"#);
        let probe = HelperProbe::new(&helper.path);
        assert!(probe.has_speech(Some("/rec/a.m4a")).await.unwrap());
        assert_eq!(probe.duration(Some("/rec/a.m4a")).await.unwrap(), Some(12.5));
        assert!(!probe.has_speech(None).await.unwrap());
        assert_eq!(probe.duration(None).await.unwrap(), None);
        let failing = fake_helper("exit 3");
        let broken = HelperProbe::new(&failing.path);
        assert!(!broken.has_speech(Some("/rec/a.m4a")).await.unwrap());
        assert_eq!(broken.duration(Some("/rec/a.m4a")).await.unwrap(), None);
    });
}

#[test]
fn signals_와_window_는_빈_답을_없음으로_읽는다() {
    run(async {
        let helper = fake_helper(r#"case "$1" in signals) echo '{"micApp":"us.zoom.xos"}' ;; window) echo '{"appName":"Zoom","title":"주간 회의"}' ;; esac"#);
        let signals = HelperCallSignals::new(&helper.path, "dev.host", None, None);
        assert_eq!(signals.conferencing_app_on_microphone().await.unwrap().as_deref(), Some("us.zoom.xos"));
        let window = ConferencingWindow { app_name: "Zoom".to_owned(), title: "주간 회의".to_owned() };
        assert_eq!(signals.conferencing_window("us.zoom.xos").await.unwrap(), Some(window));
        assert_eq!(helper.read("argv.log").split('\n').next(), Some("signals --self dev.host"));
        let silent = fake_helper("echo '{}'");
        let empty = HelperCallSignals::new(&silent.path, "", None, None);
        assert_eq!(empty.conferencing_app_on_microphone().await.unwrap(), None);
        assert_eq!(empty.conferencing_window("x").await.unwrap(), None);
    });
}

const LONGEST_WAIT: Duration = Duration::from_secs(20);

async fn until(condition: impl Fn() -> bool) {
    let deadline = Instant::now() + LONGEST_WAIT;
    while !condition() {
        assert!(Instant::now() <= deadline, "기다린 조건이 끝내 참이 되지 않았다");
        rt::sleep(10).await;
    }
}

#[test]
fn 지켜보는_동안에는_signals_watch_하나만_띄우고_바뀔_때만_알린다() {
    run(async {
        let helper = fake_helper(
            r#"
echo '{}'
while read -r line; do
  case "$line" in
    zoom) echo '{"micApp":"us.zoom.xos"}' ;;
    none) echo '{}' ;;
    quit) exit 0 ;;
  esac
done
echo closed >> "$(dirname "$0")/closed.log""#,
        );
        let spawned: Rc<RefCell<Vec<Rc<dyn HelperProcess>>>> = Rc::default();
        let local = local_helper(&helper.path);
        let children = spawned.clone();
        let spawn: HelperSpawning = Rc::new(move |args| {
            let child = local(args)?;
            children.borrow_mut().push(child.clone());
            Ok(child)
        });
        let signals = HelperCallSignals::new(&helper.path, "dev.host", None, Some(spawn));
        let changes = Rc::new(Cell::new(0));
        let counted = changes.clone();
        let unobserve = signals.observe(Rc::new(move || counted.set(counted.get() + 1))).unwrap();
        assert_eq!(spawned.borrow().len(), 1);
        let first = spawned.borrow()[0].clone();

        first.write("zoom\n");
        until(|| changes.get() == 1).await;
        assert_eq!(signals.conferencing_app_on_microphone().await.unwrap().as_deref(), Some("us.zoom.xos"));
        assert_eq!(signals.conferencing_app_on_microphone().await.unwrap().as_deref(), Some("us.zoom.xos"));
        first.write("zoom\n");
        first.write("none\n");
        until(|| changes.get() == 2).await;
        assert_eq!(signals.conferencing_app_on_microphone().await.unwrap(), None);

        first.write("zoom\n");
        until(|| changes.get() == 3).await;
        first.write("quit\n");
        until(|| changes.get() == 4).await;
        assert_eq!(signals.conferencing_app_on_microphone().await.unwrap(), None);
        until(|| spawned.borrow().len() == 2).await;

        unobserve();
        let closed = helper.dir.path().join("closed.log");
        until(|| Path::exists(&closed)).await;
        let argv = helper.read("argv.log");
        assert_eq!(argv.trim().split('\n').collect::<Vec<_>>(), ["signals --self dev.host --watch", "signals --self dev.host --watch"]);
    });
}

fn tiny_asr(language: &str, runner: &Rc<FakeRunner>) -> TinyAsrTranscriber {
    TinyAsrTranscriber::new(TinyAsrOptions {
        helper: "/app/meeting-audio".to_owned(),
        support_directory: "/data".to_owned(),
        language: language.to_owned(),
        runner: Some(runner.clone()),
    })
}

#[test]
fn 첫_패스는_언어와_문맥을_넘기고_결과를_시작_시각_순으로_돌려준다() {
    run(async {
        let stdout = "{\"end\":6,\"start\":5,\"text\":\"둘\"}\n{\"end\":4,\"start\":0,\"text\":\"하나\"}\n";
        let runner = FakeRunner::new(0, stdout, "");
        let heard = tiny_asr("en", &runner).transcribe("/rec/a.m4a", Some("주간회의, 테스트")).await.unwrap();
        assert_eq!(texts(&heard), ["하나", "둘"]);
        assert_eq!(runner.calls.borrow()[0].executable, "/app/meeting-audio");
        let models = "/data/transcription/tinyasr-1";
        assert_eq!(runner.args(0), ["transcribe", "/rec/a.m4a", "--models", models, "--lang", "en", "--hint", "주간회의, 테스트"]);
    });
}

#[test]
fn 둘째_패스는_구간을_clips_로_넘기고_구간이_없으면_전사_도구를_띄우지_않는다() {
    run(async {
        let runner = FakeRunner::new(0, "", "");
        let transcriber = tiny_asr("ko", &runner);
        assert_eq!(transcriber.transcribe_clips("/rec/a.m4a", None, &[]).await.unwrap(), []);
        assert_eq!(runner.calls.borrow().len(), 0);
        assert_eq!(transcriber.transcribe_clips("/rec/a.m4a", None, &[gap(30.0, 61.5), gap(70.0, 80.0)]).await.unwrap(), []);
        let args = runner.args(0);
        assert_eq!(args[args.len() - 2..], ["--clips", "30:61.5,70:80"]);
        assert!(!args.iter().any(|arg| arg == "--hint"));
    });
}

#[test]
fn 전사_도구가_실패하면_던진다() {
    run(async {
        let failing = tiny_asr("ko", &FakeRunner::new(1, "", "경고\n전사 모델이 없습니다: /data/ko.tzf"));
        fails(failing.transcribe("/rec/a.m4a", None).await, "(종료 코드 1): 전사 모델이 없습니다: /data/ko.tzf");
        let garbage = tiny_asr("ko", &FakeRunner::new(0, "진행 표시가 섞임", ""));
        fails(garbage.transcribe("/rec/a.m4a", None).await, "출력을 읽지 못했습니다");
    });
}

fn sherpa(runner: &Rc<FakeRunner>) -> SherpaDiarizer {
    SherpaDiarizer::new("/res/diarize.py", "/data/diarization", runner.clone())
}

#[test]
fn 화자_구분은_설치_폴더를_넘기고_화자_턴을_읽는다() {
    run(async {
        let stdout = json!([{ "speaker": "S1", "start": 0, "end": 3.2 }, { "speaker": "S2", "start": 3.5, "end": 5 }]).to_string();
        let runner = FakeRunner::new(0, &stdout, "");
        let turns = sherpa(&runner).diarize("/rec/a.m4a").await.unwrap();
        assert_eq!(turns, [said(0.0, 3.2, "", "S1"), said(3.5, 5.0, "", "S2")]);
        let call = RecordedCall { executable: "python3".to_owned(), args: vec!["/res/diarize.py".to_owned(), "/rec/a.m4a".to_owned()], cwd: None };
        assert_eq!(*runner.calls.borrow(), [call]);
    });
}

#[test]
fn 화자_구분_스크립트가_실패하면_그_까닭으로_던진다() {
    run(async {
        let reason = "화자 구분 환경에 onnxruntime 이 없습니다. 설정의 미팅 카드에서 화자 구분을 다시 설치합니다.";
        fails(sherpa(&FakeRunner::new(1, "", reason)).diarize("/rec/a.m4a").await, "onnxruntime 이 없습니다");
        let garbage = sherpa(&FakeRunner::new(0, "진행 표시", "")).diarize("/rec/a.m4a").await.unwrap();
        assert_eq!(garbage, Vec::<TranscriptSegment>::new());
    });
}
