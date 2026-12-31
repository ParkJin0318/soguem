mod support_native;

use std::cell::RefCell;
use std::rc::Rc;

use feature_meetings::meeting::TranscriptSegment;
use feature_meetings::ports::{AudioNormalizing, Transcribing};
use feature_meetings::transcript_coverage::TranscriptGap;
use feature_meetings::transcription::{TranscriptGarbage, TranscriptionInput, TranscriptionPipelineInit};
use jskit::rt::{LocalFuture, ready};
use jskit::{Result, err};
use support_native::{FakeProbe, gap, korean, mixed, note_of, pipeline, run, seg, texts, transcribed};

#[derive(Default)]
struct ScriptedTranscriber {
    calls: RefCell<Vec<String>>,
    clip_calls: RefCell<Vec<String>>,
    first: Vec<TranscriptSegment>,
    clips: Vec<TranscriptSegment>,
}

impl ScriptedTranscriber {
    fn new(first: Vec<TranscriptSegment>, clips: Vec<TranscriptSegment>) -> Rc<Self> {
        Rc::new(ScriptedTranscriber { first, clips, ..ScriptedTranscriber::default() })
    }
}

impl Transcribing for ScriptedTranscriber {
    fn transcribe(&self, path: &str, _hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        self.calls.borrow_mut().push(path.to_owned());
        ready(Ok(self.first.clone()))
    }

    fn transcribe_clips(&self, path: &str, _hint: Option<&str>, _clips: &[TranscriptGap]) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        self.clip_calls.borrow_mut().push(path.to_owned());
        ready(Ok(self.clips.clone()))
    }
}

struct FakeNormalizer {
    discarded: RefCell<Vec<String>>,
    failing: Option<&'static str>,
}

impl FakeNormalizer {
    fn new(failing: Option<&'static str>) -> Rc<Self> {
        Rc::new(FakeNormalizer { discarded: RefCell::default(), failing })
    }
}

impl AudioNormalizing for FakeNormalizer {
    fn normalize(&self, path: &str) -> LocalFuture<Result<String>> {
        ready(if self.failing == Some(path) { Err(err!("ffmpeg 없음")) } else { Ok(format!("{path}.norm.wav")) })
    }

    fn discard(&self, path: &str) {
        self.discarded.borrow_mut().push(path.to_owned());
    }
}

#[test]
fn 같은_말이_도는_줄_글자가_없는_줄은_알아볼_수_없다() {
    korean();
    assert!(TranscriptGarbage::is_garbage("c-A, A, A, A, A, A, A"));
    assert!(TranscriptGarbage::is_garbage("감사합니다감사합니다감사합니다감사합니다감사합니다감사합니다감사합니다"));
    assert!(TranscriptGarbage::is_garbage("... ... ..."));
    assert!(TranscriptGarbage::is_garbage("아아아아아아아아"));
}

#[test]
fn 짧은_맞장구와_보통_문장은_그대로다() {
    korean();
    assert!(!TranscriptGarbage::is_garbage("네 네 네"));
    assert!(!TranscriptGarbage::is_garbage("1, 2, 3, 4, 5, 6 순서로 갑니다"));
    assert!(!TranscriptGarbage::is_garbage("다음 주까지 스펙 정리하겠습니다"));
    assert!(!TranscriptGarbage::is_garbage(""));
}

#[test]
fn 알아볼_수_없는_줄이_덮던_시간은_빈_구간으로_세고_2패스가_다시_채운다() {
    run(async {
        let first = vec![seg(0.0, 5.0, "시작하겠습니다"), seg(5.0, 35.0, "c-A, A, A, A, A, A, A"), seg(35.0, 40.0, "마치겠습니다")];
        let transcriber = ScriptedTranscriber::new(first, vec![seg(10.0, 20.0, "중간에 한 말")]);
        let result = transcribed(pipeline(transcriber.clone(), FakeProbe::lasting(false, 40.0)), mixed("/r/m.m4a")).await;
        assert_eq!(texts(&result.segments), ["시작하겠습니다", "중간에 한 말", "마치겠습니다"]);
        assert_eq!(*transcriber.clip_calls.borrow(), ["/r/m.m4a"]);
        assert!(note_of(&result).contains("알아볼 수 없는 1줄을 빈 구간으로 치고 다시 전사했습니다."));
        assert_eq!(result.coverage.unwrap().gaps, [gap(20.0, 35.0)]);
    });
}

#[test]
fn 음량을_맞추면_사본으로_전사하고_끝나면_사본을_지운다() {
    run(async {
        let transcriber = ScriptedTranscriber::new(vec![seg(0.0, 5.0, "안녕하세요")], Vec::new());
        let normalizer = FakeNormalizer::new(None);
        let init = pipeline(transcriber.clone(), FakeProbe::lasting(false, 5.0));
        let init = TranscriptionPipelineInit { normalizer: Some(normalizer.clone()), ..init };
        let input = TranscriptionInput { mic: Some("/r/m-mic.m4a".to_owned()), normalize: true, ..mixed("/r/m.m4a") };
        let result = transcribed(init, input).await;
        assert_eq!(*transcriber.calls.borrow(), ["/r/m.m4a.norm.wav"]);
        let mut discarded = normalizer.discarded.take();
        discarded.sort();
        assert_eq!(discarded, ["/r/m-mic.m4a.norm.wav", "/r/m.m4a.norm.wav"]);
        assert!(note_of(&result).contains("음량을 고르게 맞춘 사본으로 전사했습니다."));
    });
}

#[test]
fn 사본을_못_만들면_원본으로_전사하고_까닭을_남긴다() {
    run(async {
        let transcriber = ScriptedTranscriber::new(vec![seg(0.0, 5.0, "안녕하세요")], Vec::new());
        let init = pipeline(transcriber.clone(), FakeProbe::lasting(false, 5.0));
        let init = TranscriptionPipelineInit { normalizer: Some(FakeNormalizer::new(Some("/r/m.m4a"))), ..init };
        let result = transcribed(init, TranscriptionInput { normalize: true, ..mixed("/r/m.m4a") }).await;
        assert_eq!(*transcriber.calls.borrow(), ["/r/m.m4a"]);
        assert!(note_of(&result).contains("m.m4a의 음량을 맞추지 못해 원본으로 전사했습니다: ffmpeg 없음."));
    });
}
