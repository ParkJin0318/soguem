mod support_native;

use std::rc::Rc;

use feature_meetings::agent_summarizer::AgentSummarizer;
use feature_meetings::meeting::{Meeting, can_reprocess, meeting_schema, new_meeting, reprocesses_summary_only};
use feature_meetings::meeting_center::{MeetingCenter, MeetingCenterInit};
use feature_meetings::meeting_list::summary_preview;
use feature_meetings::meeting_summary_prompt::{MeetingSummaryPrompt, SummaryPromptInput};
use feature_meetings::ports::{AudioMixing, MeetingRecording, MeetingSummarizing, MeetingSummary, MixInput, RecordedAudio, Transcribing};
use feature_meetings::store::{LocalMeetingStore, MEETING_KIND};
use feature_meetings::transcript_coverage::{TranscriptCoverage, TranscriptGap};
use feature_meetings::transcription::LocalTranscriptionPipeline;
use indexmap::IndexMap;
use jskit::Result;
use jskit::rt::{LocalFuture, ready};
use serde_json::json;
use server_data::LocalStore;
use shared_protocol::MeetingStatus;
use support_native::{
    CountingTranscriber, FakeProbe, FixedTranscriber, TrackAwareTranscriber, gap, korean, note_of, pipeline, run, seg, speakers, tracks, transcribed,
};
use tempfile::TempDir;

fn names(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
    pairs.iter().map(|(label, name)| ((*label).to_owned(), (*name).to_owned())).collect()
}

fn coverage(duration: f64, gaps: Vec<TranscriptGap>) -> TranscriptCoverage {
    TranscriptCoverage { duration, gaps, recovered_seconds: 0.0 }
}

struct Options<'a> {
    glossary: &'a str,
    names: IndexMap<String, String>,
    coverage: Option<TranscriptCoverage>,
    language: &'a str,
}

impl Default for Options<'_> {
    fn default() -> Self {
        Options { glossary: "", names: IndexMap::new(), coverage: None, language: "ko" }
    }
}

fn build(options: Options<'_>) -> String {
    korean();
    MeetingSummaryPrompt::build(SummaryPromptInput {
        title: "서버 개발자 온보딩 세션 1주차",
        transcript: "[00:00] 상대1: 저는 검색 팀 색인 담당입니다",
        glossary: options.glossary,
        speaker_names: &options.names,
        coverage: options.coverage.as_ref(),
        language: Some(options.language),
    })
}

fn built() -> String {
    build(Options::default())
}

fn in_language(language: &str) -> String {
    build(Options { language, ..Options::default() })
}

#[test]
fn asks_for_the_summary_in_the_meeting_language() {
    assert!(in_language("ko").contains("요약 본문은 한국어로 써라"));
    assert!(in_language("en").contains("요약 본문은 English로 써라"));
    assert!(in_language("ja").contains("요약 본문은 日本語로 써라"));
}

#[test]
fn falls_back_to_korean_when_language_is_blank() {
    assert!(in_language("  ").contains("요약 본문은 한국어로 써라"));
}

#[test]
fn warns_about_remaining_transcript_gaps() {
    let prompt = build(Options { coverage: Some(coverage(3887.0, vec![gap(2249.0, 2304.0)])), ..Options::default() });
    assert!(prompt.contains("전사가 끊긴 자리"));
    assert!(prompt.contains("앞뒤를 한 흐름으로 잇지 마라"));
    assert!(prompt.contains("1곳"));
    assert!(prompt.contains("55초"));
}

#[test]
fn stays_silent_when_nothing_is_missing() {
    let prompt = build(Options { coverage: Some(coverage(600.0, Vec::new())), ..Options::default() });
    assert!(!prompt.contains("전사가 끊긴 자리"));
    assert!(!built().contains("전사가 끊긴 자리"));
}

#[test]
fn demands_chronological_order_inside_a_section() {
    assert!(built().contains("전사 시각 오름차순"));
}

#[test]
fn names_both_automatic_label_schemes() {
    let prompt = built();
    assert!(prompt.contains("상대1"));
    assert!(prompt.contains("화자1"));
}

#[test]
fn offers_conditional_sections_with_an_omit_rule() {
    let prompt = built();
    for section in ["## 핵심 요약", "## 후속 조치", "## 핵심 메시지", "## 주요 내용", "## 주요 용어", "## Q&A", "## 결정 사항"] {
        assert!(prompt.contains(section), "{section}");
    }
    assert!(prompt.contains("해당 없으면 그 섹션째 빼라"));
    assert!(prompt.contains("실제로 정한 것이 있을 때만"));
}

#[test]
fn demands_concrete_numbers_and_examples() {
    let prompt = built();
    assert!(prompt.contains("원문 그대로"));
    assert!(prompt.contains("가입자 32만 명"));
    assert!(prompt.contains("뭉뚱그리면"));
}

#[test]
fn keeps_timecode_contract_and_exempts_glossary() {
    let prompt = built();
    assert!(prompt.contains("[mm:ss]"));
    assert!(prompt.contains("지어내지 마라"));
    assert!(prompt.contains("`## 주요 용어`만 예외"));
}

#[test]
fn carries_correction_dictionary_from_glossary_and_names() {
    let prompt = build(Options { glossary: "맨인더미들, 옵저버빌리티", names: names(&[("상대1", "이영희")]), ..Options::default() });
    assert!(prompt.contains("# 표기 사전"));
    assert!(prompt.contains("이영희"));
    assert!(prompt.contains("맨인더미들"));
    assert!(prompt.contains("옵저버빌리티"));
}

#[test]
fn sorts_dictionary_and_drops_duplicates() {
    korean();
    let prompt = MeetingSummaryPrompt::build(SummaryPromptInput {
        title: "t",
        transcript: "x",
        glossary: "홍길동, 이영희, 홍길동",
        speaker_names: &names(&[("상대1", "이영희")]),
        coverage: None,
        language: None,
    });
    let line = prompt.split('\n').find(|line| line.contains("이영희") && line.contains("홍길동"));
    assert_eq!(line, Some("이영희, 홍길동"));
}

#[test]
fn omits_dictionary_section_when_there_is_nothing_to_correct() {
    assert!(!built().contains("# 표기 사전"));
}

#[test]
fn carries_title_and_transcript() {
    let prompt = built();
    assert!(prompt.contains("서버 개발자 온보딩 세션 1주차"));
    assert!(prompt.contains("저는 검색 팀 색인 담당입니다"));
    assert!(!prompt.contains("`summary` 필드"));
    assert_eq!(AgentSummarizer::output_schema()["required"], json!(["summary"]));
    assert!(!prompt.contains("speakers"));
}

#[test]
fn summary_preview_survives_new_section_names() {
    korean();
    let summary = "## 핵심 요약\n\n- AI가 짠 서버 코드를 판단하는 능력이 목표 [05:48]".to_owned();
    let meeting = Meeting { summary, ..new_meeting("세미나") };
    assert_eq!(summary_preview(&meeting).as_deref(), Some("AI가 짠 서버 코드를 판단하는 능력이 목표 [05:48]"));
}

fn decoded(json: &str) -> Meeting {
    let parsed = meeting_schema().parse(&jskit::json::parse(json).unwrap()).unwrap();
    for key in ["speakerNameSuggestions", "vaultNotePath", "vaultTranscriptPath"] {
        assert!(parsed.get(key).is_none(), "{key}");
    }
    serde_json::from_value(parsed).unwrap()
}

#[test]
fn legacy_meeting_with_suggestion_key_still_decodes() {
    let meeting = decoded(r#"{"id":"m1","title":"옛 미팅","scheduledAt":"2025-05-03T21:20:00Z","status":"done","speakerNameSuggestions":{"상대1":"이영희"}}"#);
    assert_eq!(meeting.title, "옛 미팅");
}

#[test]
fn legacy_meeting_with_vault_paths_still_decodes() {
    let meeting = decoded(concat!(
        r###"{"id":"m2","title":"옛 미팅","scheduledAt":"2026-10-01T01:00:00Z","status":"done","summary":"## 결정\n- 금요일","###,
        r#""vaultNotePath":"/vault/meetings/옛-미팅.md","vaultTranscriptPath":"/vault/meetings/transcript/옛-미팅.md"}"#,
    ));
    assert_eq!(meeting.summary, "## 결정\n- 금요일");
}

#[test]
fn folds_echoed_mic_segments_and_keeps_the_reason() {
    run(async {
        let transcriber = TrackAwareTranscriber::new(&[
            ("m-system.mov", &[seg(0.0, 18.0, "저는 검색 팀에서 색인 파이프라인을 맡고 있습니다. 잘 부탁드리겠습니다.")]),
            ("m-mic.caf", &[seg(0.0, 18.0, "저는 검색 팀에서 색인 파이브라인을 맡고 있습니다. 잘 부탁드리겠습니다.")]),
        ]);
        let result = transcribed(pipeline(transcriber, FakeProbe::new(true)), tracks()).await;
        assert_eq!(speakers(&result.segments), [Some("상대")]);
        assert!(note_of(&result).contains("1줄을 중복으로 접었습니다"));
    });
}

#[test]
fn leaves_genuine_mic_speech_alone() {
    run(async {
        let transcriber = TrackAwareTranscriber::new(&[
            ("m-system.mov", &[seg(0.0, 6.0, "이번 VoC는 알림 설정 문의가 가장 많았습니다")]),
            ("m-mic.caf", &[seg(6.0, 14.0, "그 건은 제가 서버 쪽이랑 오후에 미팅 잡아서 확인해 보겠습니다")]),
        ]);
        let result = transcribed(pipeline(transcriber, FakeProbe::new(true)), tracks()).await;
        assert_eq!(result.segments.len(), 2);
        assert_eq!(speakers(&result.segments), [Some("상대"), Some("나")]);
        assert!(!result.diarization_note.unwrap_or_default().contains("접었습니다"));
    });
}

struct FakeRecorder;

impl MeetingRecording for FakeRecorder {
    fn start(&self, _meeting_id: &str) -> LocalFuture<Result<()>> {
        ready(Ok(()))
    }

    fn stop(&self) -> LocalFuture<Result<RecordedAudio>> {
        let path = |name: &str| Some(format!("/tmp/{name}"));
        ready(Ok(RecordedAudio { system_audio_path: path("fake.mov"), mic_path: path("fake.caf"), mic_start_offset: 0.0 }))
    }
}

struct PassthroughMixer;

impl AudioMixing for PassthroughMixer {
    fn mix_for_transcription(&self, input: MixInput) -> LocalFuture<Result<Option<String>>> {
        ready(Ok(input.mic.or(input.system)))
    }
}

struct FakeAnalyzer;

impl MeetingSummarizing for FakeAnalyzer {
    fn summarize(&self, _prompt: &str, _title: &str) -> LocalFuture<Result<MeetingSummary>> {
        ready(Ok(MeetingSummary { summary: "## 핵심 내용\n- 위젯 개선 논의".to_owned() }))
    }
}

fn meeting_with_audio(status: MeetingStatus, failure_reason: Option<&str>) -> (Meeting, TempDir) {
    let dir = tempfile::Builder::new().prefix("rerun-").tempdir().unwrap();
    let audio = |name: &str| {
        let path = dir.path().join(name);
        std::fs::write(&path, "녹음").unwrap();
        Some(path.to_str().unwrap().to_owned())
    };
    let meeting = Meeting {
        status,
        mic_audio_path: audio("mic.caf"),
        mixed_audio_path: audio("mixed.m4a"),
        segments: vec![seg(0.0, 4.0, "이미 전사된 내용")],
        transcript: "[00:00] 이미 전사된 내용".to_owned(),
        summary: "## 핵심 내용\n- 옛 프롬프트가 만든 요약".to_owned(),
        failure_reason: failure_reason.map(str::to_owned),
        ..new_meeting("서버 온보딩")
    };
    (meeting, dir)
}

fn center_of(local: &Rc<LocalStore>, transcriber: Rc<dyn Transcribing>) -> Rc<MeetingCenter> {
    let store = LocalMeetingStore::new(local.clone());
    MeetingCenter::new(MeetingCenterInit {
        transcription: Some(Rc::new(LocalTranscriptionPipeline::new(pipeline(transcriber, FakeProbe::new(false))))),
        analyzer: Some(Rc::new(FakeAnalyzer)),
        ..MeetingCenterInit::new(store, Rc::new(FakeRecorder), Rc::new(PassthroughMixer))
    })
}

#[test]
fn completed_meeting_can_rerun_summary_without_retranscribing() {
    run(async {
        let local = LocalStore::temporary().unwrap();
        let transcriber = CountingTranscriber::new("다시 전사됨");
        let center = center_of(&local, transcriber.clone());
        let (meeting, _dir) = meeting_with_audio(MeetingStatus::Done, None);
        local.upsert(MEETING_KIND, &meeting).unwrap();

        assert!(can_reprocess(&meeting));
        assert!(reprocesses_summary_only(&meeting));

        let prepared = center.prepare_reprocess(&meeting.id, None, false).await.unwrap().unwrap();
        assert_eq!(prepared.meeting.status, MeetingStatus::Summarizing);
        let done = center.process_recording(prepared).await.unwrap().unwrap();

        assert_eq!(transcriber.calls.get(), 0);
        assert_eq!(done.status, MeetingStatus::Done);
        assert!(done.transcript.contains("이미 전사된 내용"));
    });
}

#[test]
fn second_rerun_is_preempted_by_the_first() {
    run(async {
        let local = LocalStore::temporary().unwrap();
        let center = center_of(&local, FixedTranscriber::two_sentences());
        let (meeting, _dir) = meeting_with_audio(MeetingStatus::Done, None);
        local.upsert(MEETING_KIND, &meeting).unwrap();

        assert!(center.prepare_reprocess(&meeting.id, None, false).await.unwrap().is_some());
        assert!(center.prepare_reprocess(&meeting.id, None, false).await.unwrap().is_none());
    });
}

#[test]
fn transcription_failure_still_reruns_transcription() {
    korean();
    let (meeting, _dir) = meeting_with_audio(MeetingStatus::Failed, Some("전사 실패: 모델이 죽었습니다."));
    assert!(can_reprocess(&meeting));
    assert!(!reprocesses_summary_only(&meeting));
}

#[test]
fn completed_meeting_without_audio_cannot_rerun() {
    korean();
    let meeting = Meeting { status: MeetingStatus::Done, transcript: "[00:00] 내용".to_owned(), ..new_meeting("옛 미팅") };
    assert!(!can_reprocess(&meeting));
}
