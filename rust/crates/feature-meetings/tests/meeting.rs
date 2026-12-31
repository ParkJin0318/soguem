mod support;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use feature_meetings::meeting::{
    Meeting, MeetingOrigin, TranscriptMerger, TranscriptSegment, display_name, display_segments, is_seekable, meeting_schema, new_meeting, parse_legacy,
    playback_path, transcription_hint,
};
use feature_meetings::meeting_center::{MeetingCenter, MeetingCenterInit};
use feature_meetings::meeting_document::MeetingDocument;
use feature_meetings::meeting_list::{MeetingList, MeetingRow, summary_preview};
use feature_meetings::ports::{AudioMixing, MeetingRecording, MeetingSummarizing, MeetingSummary, MixInput, RecordedAudio, Transcribing};
use feature_meetings::recording_pause::new_recording_pause;
use feature_meetings::store::{LocalMeetingStore, MEETING_KIND};
use feature_meetings::transcript_coverage::{TranscriptCoverage, TranscriptGap};
use feature_meetings::transcription::{LocalTranscriptionPipeline, TranscriptionPipelineInit};
use futures::future::{join, join_all};
use indexmap::IndexMap;
use jskit::rt::{self, LocalFuture, boxed, ready};
use jskit::time::{from_local, here, now_ms};
use jskit::{Result, bail, json};
use server_data::ProcessError;
use shared_base::{from_iso, local_day_stamp, new_id, nfc, to_iso};
use shared_protocol::MeetingStatus;
use support::{
    CountingTranscriber, FakeAnalyzer, FakeRecorder, FakeTranscriber, MadeStore, MeddlingTranscriber, PassthroughMixer, TempFolder, absent_file_probe, at,
    exists, korean, make_store, run, said, seg,
};
use unicode_normalization::UnicodeNormalization;

fn names(pairs: &[(&str, &str)]) -> IndexMap<String, String> {
    pairs.iter().map(|(label, name)| ((*label).to_owned(), (*name).to_owned())).collect()
}

fn pipeline_of(transcriber: Rc<dyn Transcribing>) -> Option<Rc<LocalTranscriptionPipeline>> {
    Some(Rc::new(LocalTranscriptionPipeline::new(TranscriptionPipelineInit {
        transcriber,
        diarizer: None,
        probe: absent_file_probe(),
        glossary: String::new(),
        normalizer: None,
    })))
}

fn kickoff() -> Meeting {
    korean();
    Meeting {
        started_at: Some(at(1_786_000_000)),
        ended_at: Some(at(1_786_000_000 + 3_900)),
        status: MeetingStatus::Done,
        segments: vec![said(0.0, 4.0, "시작하겠습니다", "나"), said(4.0, 9.0, "네 좋습니다", "상대1")],
        speaker_names: names(&[("상대1", "김디자이너")]),
        transcript: "옛 사본".to_owned(),
        summary: "## 핵심 내용\n- 위젯 범위 합의".to_owned(),
        ..new_meeting("위젯 킥오프")
    }
}

fn started_day(meeting: &Meeting) -> String {
    local_day_stamp(from_iso(meeting.started_at.as_ref().unwrap()).unwrap())
}

#[test]
fn transcript_uses_current_speaker_names() {
    let text = MeetingDocument::transcript_text(&kickoff());
    assert!(text.contains("김디자이너"));
    assert!(!text.contains("상대1"));
    assert!(!text.contains("옛 사본"));
}

#[test]
fn markdown_carries_header_summary_and_transcript() {
    let doc = MeetingDocument::markdown(&kickoff());
    assert!(doc.starts_with("# 위젯 킥오프"));
    assert!(doc.contains("- 길이: 1시간 5분"));
    assert!(doc.contains("- 화자: 나, 김디자이너"));
    assert!(doc.contains("## 요약"));
    assert!(doc.contains("## 전사"));
}

#[test]
fn duration_excludes_paused_time() {
    let mut meeting = kickoff();
    meeting.paused_seconds = 600.0;
    assert_eq!(MeetingDocument::duration_text(&meeting).as_deref(), Some("55분"));

    meeting.paused_seconds = 10_000.0;
    assert_eq!(MeetingDocument::duration_text(&meeting).as_deref(), Some("0분"));
}

#[test]
fn slug_strips_path_unsafe_characters() {
    let meeting = Meeting { title: "QA/검수: 2차 (긴급)".to_owned(), ..kickoff() };
    let slug = MeetingDocument::slug(&meeting);
    assert!(!slug.contains('/'));
    assert!(!slug.contains(':'));
    assert!(slug.starts_with(&started_day(&meeting)));
}

#[test]
fn file_name_is_nfc_even_when_title_is_nfd() {
    let meeting = Meeting { title: "주간 회의".nfd().collect(), ..kickoff() };
    let name = MeetingDocument::file_name(&meeting);
    assert_eq!(name, nfc(&name));
    assert!(name.ends_with(&nfc("-주간-회의.md")));
}

#[test]
fn slug_falls_back_to_date_when_title_is_all_symbols() {
    let meeting = Meeting { title: "///".to_owned(), ..kickoff() };
    assert_eq!(MeetingDocument::slug(&meeting), started_day(&meeting));
}

fn listed(title: &str, date: i64, summary: &str, transcript: &str) -> Rc<Meeting> {
    korean();
    Rc::new(Meeting { scheduled_at: to_iso(date), summary: summary.to_owned(), transcript: transcript.to_owned(), ..new_meeting(title) })
}

fn days_before(now: i64, days: i64) -> i64 {
    let date = here(now);
    let [year, month, day, hour, minute, second] =
        [date.year().into(), date.month().into(), date.day().into(), date.hour().into(), date.minute().into(), date.second().into()];
    from_local(year, month, day - days, hour, minute, second).unwrap()
}

fn titles(meetings: &[Rc<Meeting>]) -> Vec<&str> {
    meetings.iter().map(|meeting| meeting.title.as_str()).collect()
}

#[test]
fn groups_by_recency() {
    let now = 1_786_000_000 * 1000;
    let meetings = [
        listed("오늘 것", now, "", ""),
        listed("어제 것", days_before(now, 1), "", ""),
        listed("사흘 전", days_before(now, 3), "", ""),
        listed("한 달 전", days_before(now, 30), "", ""),
    ];
    let sections = MeetingList::sections(&meetings, Some(now));
    assert_eq!(sections.iter().map(|section| section.title.as_str()).collect::<Vec<_>>(), ["오늘", "어제", "이번 주", "이전"]);
    assert_eq!(sections.iter().map(|section| section.meetings.len()).collect::<Vec<_>>(), [1, 1, 1, 1]);
}

#[test]
fn flattens_sections_into_rows_with_unique_i_ds() {
    let now = 1_786_000_000 * 1000;
    let meetings = [listed("오늘 것", now, "", ""), listed("어제 것", days_before(now, 1), "", "")];
    let rows = MeetingList::rows(&meetings, Some(now));
    let ids: Vec<String> = rows.iter().map(MeetingList::row_id).collect();
    assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
    let shown: Vec<&str> = rows
        .iter()
        .map(|row| match row {
            MeetingRow::Header { title } => title.as_str(),
            MeetingRow::Meeting { meeting } => meeting.title.as_str(),
        })
        .collect();
    assert_eq!(shown, ["오늘", "오늘 것", "어제", "어제 것"]);
}

#[test]
fn searches_summary_and_transcript() {
    let now = now_ms();
    let meetings = [
        listed("주간 회의", now, "## 핵심\n- QR 스캔 정리", ""),
        listed("스펙 리뷰", now, "", "[00:10] 나: 카메라 권한 이야기"),
        listed("관계 없는 회의", now, "", ""),
    ];
    assert_eq!(titles(&MeetingList::filter(&meetings, "QR")), ["주간 회의"]);
    assert_eq!(titles(&MeetingList::filter(&meetings, "카메라")), ["스펙 리뷰"]);
    assert_eq!(MeetingList::filter(&meetings, "  ").len(), 3);
}

#[test]
fn summary_preview_strips_markers() {
    let meeting = Meeting { summary: "## 핵심 내용\n- 위젯 범위 합의 [04:12]".to_owned(), ..new_meeting("회의") };
    assert_eq!(summary_preview(&meeting).as_deref(), Some("위젯 범위 합의 [04:12]"));
    assert_eq!(summary_preview(&new_meeting("회의")), None);
}

#[test]
fn timecodes_become_playable_links() {
    let linked = MeetingDocument::link_timecodes("- 범위 합의 [04:12]\n- 권한 [1:02:03]");
    assert!(linked.contains("[04:12](meeting-time:252)"));
    assert!(linked.contains("[1:02:03](meeting-time:3723)"));
}

#[test]
fn leaves_non_timecode_brackets_alone() {
    let text = "이미 [04:12](meeting-time:252) 이고 [메모] 와 [99] 는 그대로";
    assert_eq!(MeetingDocument::link_timecodes(text), text);
}

struct Made {
    center: Rc<MeetingCenter>,
    rows: MadeStore,
    recorder: Rc<FakeRecorder>,
}

fn full_init(store: Rc<LocalMeetingStore>, recorder: Rc<dyn MeetingRecording>) -> MeetingCenterInit {
    MeetingCenterInit {
        transcription: pipeline_of(Rc::new(FakeTranscriber)),
        analyzer: Some(Rc::new(FakeAnalyzer)),
        ..MeetingCenterInit::new(store, recorder, Rc::new(PassthroughMixer))
    }
}

fn make_center(change: impl FnOnce(&mut MeetingCenterInit)) -> Made {
    let rows = make_store();
    let recorder = Rc::new(FakeRecorder::default());
    let mut init = full_init(rows.store.clone(), recorder.clone());
    change(&mut init);
    Made { center: MeetingCenter::new(init), rows, recorder }
}

fn transcribed_by(transcriber: Rc<dyn Transcribing>) -> Made {
    make_center(|init| init.transcription = pipeline_of(transcriber))
}

fn bare_with(store: &Rc<LocalMeetingStore>, recorder: Rc<dyn MeetingRecording>) -> Rc<MeetingCenter> {
    MeetingCenter::new(MeetingCenterInit::new(store.clone(), recorder, Rc::new(PassthroughMixer)))
}

fn bare_center(store: &Rc<LocalMeetingStore>) -> Rc<MeetingCenter> {
    bare_with(store, Rc::new(FakeRecorder::default()))
}

fn start_finishing(center: &Rc<MeetingCenter>) -> rt::Deferred<bool> {
    let center = center.clone();
    rt::start(async move { center.finish_recording(None).await.is_ok_and(|finished| finished.is_some()) })
}

fn start_recording(center: &Rc<MeetingCenter>) -> rt::Deferred<bool> {
    let center = center.clone();
    rt::start(async move { center.start_adhoc_recording("미팅", None).await.is_ok() })
}

#[test]
fn finished_meeting_stays_in_database_only() {
    run(async {
        let Made { center, rows, .. } = make_center(|_| {});
        center.start_adhoc_recording("위젯 킥오프", None).await.unwrap();
        let done = center.stop_recording().await.unwrap().unwrap();
        assert_eq!(done.status, MeetingStatus::Done);
        assert_ne!(done.summary, "");

        center.rename_meeting(&done.id, "위젯 킥오프 (수정)").await.unwrap();
        center.rename_speaker(&done.id, "나", "이영희").await.unwrap();

        let stored = rows.fetch(&done.id).unwrap();
        assert_eq!(stored.title, "위젯 킥오프 (수정)");
        assert_eq!(stored.summary, done.summary);
        assert!(!json::to_value(&stored).as_object().unwrap().keys().any(|key| key.starts_with("vault")));
    });
}

#[test]
fn assigns_speaker_with_largest_overlap() {
    let transcript = [seg(0.0, 4.0, "안녕하세요"), seg(4.0, 9.0, "네 반갑습니다")];
    let diarization = [said(0.0, 4.5, "", "S1"), said(4.5, 10.0, "", "S2")];
    let merged = TranscriptMerger::merge(&transcript, &diarization);
    assert_eq!(merged[0].speaker.as_deref(), Some("S1"));
    assert_eq!(merged[1].speaker.as_deref(), Some("S2"));
}

#[test]
fn keeps_transcript_when_no_diarization() {
    let transcript = [seg(0.0, 1.0, "테스트")];
    assert_eq!(TranscriptMerger::merge(&transcript, &[]), transcript);
}

fn plain_text(segments: &[TranscriptSegment]) -> String {
    korean();
    TranscriptMerger::plain_text(segments, &IndexMap::new(), &[])
}

#[test]
fn plain_text_includes_time_and_speaker() {
    assert_eq!(plain_text(&[said(65.0, 70.0, "진행합시다", "S1")]), "[01:05] S1: 진행합시다");
}

#[derive(Default)]
struct SlowRecorder {
    start: Option<u64>,
    stop: Option<u64>,
    stopped: Rc<Cell<usize>>,
    paused_states: RefCell<Vec<bool>>,
}

impl SlowRecorder {
    fn stopping_in(ms: u64) -> Rc<Self> {
        Rc::new(SlowRecorder { stop: Some(ms), ..SlowRecorder::default() })
    }
}

impl MeetingRecording for SlowRecorder {
    fn start(&self, _meeting_id: &str) -> LocalFuture<Result<()>> {
        let delay = self.start;
        boxed(async move {
            if let Some(delay) = delay {
                rt::sleep(delay).await;
            }
            Ok(())
        })
    }

    fn stop(&self) -> LocalFuture<Result<RecordedAudio>> {
        let (delay, stopped) = (self.stop, self.stopped.clone());
        boxed(async move {
            if let Some(delay) = delay {
                rt::sleep(delay).await;
            }
            stopped.set(stopped.get() + 1);
            Ok(RecordedAudio { system_audio_path: Some("/tmp/fake.mov".to_owned()), ..RecordedAudio::default() })
        })
    }

    fn set_paused(&self, paused: bool) {
        self.paused_states.borrow_mut().push(paused);
    }
}

#[derive(Default)]
struct Meddled {
    center: OnceCell<Weak<MeetingCenter>>,
    meeting_id: RefCell<String>,
}

impl Meddled {
    fn target(&self) -> (Rc<MeetingCenter>, String) {
        (self.center.get().unwrap().upgrade().unwrap(), self.meeting_id.borrow().clone())
    }

    fn plug(&self, center: &Rc<MeetingCenter>) {
        self.center.set(Rc::downgrade(center)).unwrap();
    }
}

#[test]
fn rename_during_transcription_is_not_clobbered() {
    run(async {
        let held = Rc::new(Meddled::default());
        let meddled = held.clone();
        let Made { center, rows, .. } = transcribed_by(Rc::new(MeddlingTranscriber(Rc::new(move || {
            let (center, id) = meddled.target();
            boxed(async move {
                let _ = center.rename_meeting(&id, "스프린트 계획 회의").await;
            })
        }))));
        held.plug(&center);

        let meeting = center.start_adhoc_recording("미팅 7월 10일 15:00", None).await.unwrap();
        held.meeting_id.replace(meeting.id.clone());
        center.stop_recording().await.unwrap();

        let stored = rows.fetch(&meeting.id).unwrap();
        assert_eq!(stored.title, "스프린트 계획 회의");
        assert_ne!(stored.transcript, "");
        assert_eq!(stored.status, MeetingStatus::Done);
    });
}

#[test]
fn delete_during_transcription_is_not_resurrected() {
    run(async {
        let held = Rc::new(Meddled::default());
        let meddled = held.clone();
        let Made { center, rows, .. } = transcribed_by(Rc::new(MeddlingTranscriber(Rc::new(move || {
            let (center, id) = meddled.target();
            boxed(async move {
                let _ = center.delete_meeting(&id).await;
            })
        }))));
        held.plug(&center);

        let meeting = center.start_adhoc_recording("잘못 시작한 녹음", None).await.unwrap();
        held.meeting_id.replace(meeting.id.clone());
        center.stop_recording().await.unwrap();

        assert_eq!(rows.fetch(&meeting.id), None);
    });
}

#[test]
fn concurrent_start_records_only_one_meeting() {
    run(async {
        let rows = make_store();
        let recorder = Rc::new(FakeRecorder::default());
        let center = bare_with(&rows.store, recorder.clone());

        let (first, second) = join(center.start_adhoc_recording("미팅 A", None), center.start_adhoc_recording("미팅 B", None)).await;

        assert_eq!([first.is_ok(), second.is_ok()].iter().filter(|started| **started).count(), 1);
        assert_eq!(recorder.started.borrow().len(), 1);
        let stored = rows.fetch_all();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].status, MeetingStatus::Recording);
    });
}

#[test]
fn concurrent_finish_stops_recorder_once() {
    run(async {
        let recorder = SlowRecorder::stopping_in(20);
        let center = bare_with(&make_store().store, recorder.clone());
        center.start_adhoc_recording("미팅", None).await.unwrap();

        let (first, second) = join(center.finish_recording(None), center.finish_recording(None)).await;
        let finished = [first, second].iter().filter(|result| matches!(result, Ok(Some(_)))).count();

        assert_eq!(finished, 1);
        assert_eq!(recorder.stopped.get(), 1);
    });
}

#[test]
fn delete_refused_while_recorder_is_stopping() {
    run(async {
        let rows = make_store();
        let center = bare_with(&rows.store, SlowRecorder::stopping_in(30));
        let meeting = center.start_adhoc_recording("미팅", None).await.unwrap();

        let finishing = start_finishing(&center);
        rt::sleep(5).await;
        center.delete_meeting(&meeting.id).await.unwrap();
        finishing.wait().await;

        assert_eq!(rows.fetch(&meeting.id).unwrap().status, MeetingStatus::Transcribing);
    });
}

fn with_status(title: &str, status: MeetingStatus) -> Meeting {
    Meeting { status, ..new_meeting(title) }
}

#[test]
fn delete_removes_stale_recording_row_from_previous_launch() {
    run(async {
        let rows = make_store();
        let center = bare_center(&rows.store);
        let stale = with_status("크래시 잔재", MeetingStatus::Recording);
        rows.put(&stale);

        center.delete_meeting(&stale.id).await.unwrap();

        assert_eq!(rows.fetch(&stale.id), None);
    });
}

#[test]
fn recovery_fails_interrupted_meetings_but_keeps_finished_ones() {
    run(async {
        let rows = make_store();
        let center = bare_center(&rows.store);
        let interrupted = [
            with_status("녹음 중", MeetingStatus::Recording),
            with_status("전사 중", MeetingStatus::Transcribing),
            with_status("요약 중", MeetingStatus::Summarizing),
        ];
        let kept = [with_status("완료", MeetingStatus::Done), with_status("실패", MeetingStatus::Failed)];
        for meeting in interrupted.iter().chain(&kept) {
            rows.put(meeting);
        }

        center.recover_interrupted_meetings().await.unwrap();

        for meeting in &interrupted {
            let stored = rows.fetch(&meeting.id).unwrap();
            assert_eq!(stored.status, MeetingStatus::Failed);
            assert!(stored.failure_reason.is_some());
            assert_eq!(stored.title, meeting.title);
        }
        for meeting in &kept {
            assert_eq!(rows.fetch(&meeting.id).unwrap().status, meeting.status);
        }
    });
}

#[test]
fn recovery_is_no_op_while_recording() {
    run(async {
        let rows = make_store();
        let center = bare_center(&rows.store);
        let meeting = center.start_adhoc_recording("진행 중 녹음", None).await.unwrap();

        center.recover_interrupted_meetings().await.unwrap();

        assert_eq!(rows.fetch(&meeting.id).unwrap().status, MeetingStatus::Recording);
    });
}

#[test]
fn full_flow_produces_summary_and_transcript_only() {
    run(async {
        let Made { center, recorder, .. } = make_center(|_| {});

        center.start_adhoc_recording("위젯 킥오프", None).await.unwrap();
        assert_eq!(recorder.started.borrow().len(), 1);

        let finished = center.stop_recording().await.unwrap().unwrap();
        assert_eq!(finished.status, MeetingStatus::Done);
        assert!(finished.transcript.contains("위젯 개선 건"));
        assert_eq!(finished.summary, "## 핵심 내용\n- 위젯 개선 논의");
        assert!(finished.mixed_audio_path.is_some());
    });
}

#[test]
fn finish_recording_shows_transcribing_before_processing() {
    run(async {
        let Made { center, rows, recorder } = make_center(|_| {});
        center.start_adhoc_recording("미팅", None).await.unwrap();

        let finished = center.finish_recording(None).await.unwrap().unwrap();

        assert_eq!(recorder.stopped.get(), 1);
        assert!(!center.is_recording());
        assert_eq!(rows.fetch(&finished.meeting.id).unwrap().status, MeetingStatus::Transcribing);

        let done = center.process_recording(finished).await.unwrap().unwrap();
        assert_eq!(done.status, MeetingStatus::Done);
    });
}

#[test]
fn reprocess_runs_transcription_again_on_failed_meeting() {
    run(async {
        let Made { center, rows, .. } = make_center(|_| {});
        let folder = TempFolder::new("reprocess");
        let meeting = Meeting {
            mic_audio_path: Some(folder.write("mic.caf", "audio")),
            failure_reason: Some("전사 실패: 깨진 JSON".to_owned()),
            ..with_status("실패 미팅", MeetingStatus::Failed)
        };
        rows.put(&meeting);

        let prepared = center.prepare_reprocess(&meeting.id, None, false).await.unwrap().unwrap();
        let mid = rows.fetch(&meeting.id).unwrap();
        assert_eq!(mid.status, MeetingStatus::Transcribing);
        assert_eq!(mid.failure_reason, None);

        assert_eq!(center.prepare_reprocess(&meeting.id, None, false).await.unwrap(), None);

        let done = center.process_recording(prepared).await.unwrap().unwrap();
        assert_eq!(done.status, MeetingStatus::Done);
        assert!(done.transcript.contains("위젯 개선 건"));
    });
}

#[test]
fn 전사부터_다시_하면_번호_라벨의_이름은_버리고_나_의_이름은_남긴다_번호가_새로_매겨진다() {
    run(async {
        let Made { center, rows, .. } = make_center(|_| {});
        let folder = TempFolder::new("reprocess-names");
        let meeting = Meeting {
            mic_audio_path: Some(folder.write("mic.caf", "audio")),
            summary: "요약".to_owned(),
            segments: vec![said(0.0, 3.0, "안녕하세요", "나"), said(3.0, 6.0, "네", "화자2")],
            speaker_names: names(&[("나", "홍길동"), ("화자2", "김OO"), ("상대1", "이OO")]),
            ..with_status("주간 회의", MeetingStatus::Done)
        };
        rows.put(&meeting);

        let prepared = center.prepare_reprocess(&meeting.id, Some(false), false).await.unwrap().unwrap();
        let done = center.process_recording(prepared).await.unwrap().unwrap();

        assert_eq!(done.speaker_names, names(&[("나", "홍길동")]));
        assert!(!done.transcript.contains("김OO"));
    });
}

#[test]
fn reprocess_refused_when_audio_files_are_gone() {
    run(async {
        let Made { center, rows, .. } = make_center(|_| {});
        let meeting = Meeting {
            mic_audio_path: Some(format!("/tmp/없음-{}.caf", new_id())),
            failure_reason: Some("전사 실패".to_owned()),
            ..with_status("파일 없는 실패", MeetingStatus::Failed)
        };
        rows.put(&meeting);

        let prepared = center.prepare_reprocess(&meeting.id, None, false).await.unwrap();

        assert_eq!(prepared, None);
        let stored = rows.fetch(&meeting.id).unwrap();
        assert_eq!(stored.status, MeetingStatus::Failed);
        assert_eq!(stored.failure_reason.as_deref(), Some("전사 실패"));
    });
}

#[test]
fn reprocess_refused_unless_failed() {
    run(async {
        let Made { center, .. } = make_center(|_| {});
        center.start_adhoc_recording("정상 미팅", None).await.unwrap();
        let done = center.stop_recording().await.unwrap().unwrap();

        assert_eq!(center.prepare_reprocess(&done.id, None, false).await.unwrap(), None);
    });
}

struct FailingRecorder {
    delay: Option<u64>,
}

impl MeetingRecording for FailingRecorder {
    fn start(&self, _meeting_id: &str) -> LocalFuture<Result<()>> {
        let delay = self.delay;
        boxed(async move {
            if let Some(delay) = delay {
                rt::sleep(delay).await;
            }
            bail!("Denied")
        })
    }

    fn stop(&self) -> LocalFuture<Result<RecordedAudio>> {
        ready(Ok(RecordedAudio::default()))
    }
}

#[test]
fn recorder_start_failure_marks_meeting_failed() {
    run(async {
        let rows = make_store();
        let center = bare_with(&rows.store, Rc::new(FailingRecorder { delay: None }));

        assert!(center.start_adhoc_recording("권한 없음", None).await.is_err());
        let meetings = rows.fetch_all();
        assert_eq!(meetings.len(), 1);
        assert_eq!(meetings[0].status, MeetingStatus::Failed);
        assert!(meetings[0].failure_reason.as_ref().unwrap().contains("녹음 시작 실패"));
        assert!(!center.is_recording());
    });
}

#[test]
fn delete_meeting_removes_audio_files() {
    run(async {
        let Made { center, rows, .. } = make_center(|_| {});
        let folder = TempFolder::new("meeting-delete");
        let [system, mic, mixed] = ["m-system.mov", "m-mic.caf", "m-system.mixed.m4a"].map(|name| folder.write(name, "녹음"));
        let meeting = Meeting {
            system_audio_path: Some(system.clone()),
            mic_audio_path: Some(mic.clone()),
            mixed_audio_path: Some(mixed.clone()),
            ..new_meeting("정리 대상")
        };
        rows.put(&meeting);

        center.delete_meeting(&meeting.id).await.unwrap();

        assert_eq!(rows.fetch_all(), []);
        for path in [system, mic, mixed] {
            assert!(!exists(&path));
        }
    });
}

#[test]
fn rename_meeting_updates_title_and_rejects_empty() {
    run(async {
        let Made { center, rows, .. } = make_center(|_| {});
        let meeting = new_meeting("미팅 7월 10일 14:30");
        rows.put(&meeting);

        center.rename_meeting(&meeting.id, "  위젯 킥오프  ").await.unwrap();
        assert_eq!(rows.fetch(&meeting.id).unwrap().title, "위젯 킥오프");

        center.rename_meeting(&meeting.id, "   ").await.unwrap();
        assert_eq!(rows.fetch(&meeting.id).unwrap().title, "위젯 킥오프");
    });
}

struct FixedMixer(&'static str);

impl AudioMixing for FixedMixer {
    fn mix_for_transcription(&self, _input: MixInput) -> LocalFuture<Result<Option<String>>> {
        ready(Ok(Some(self.0.to_owned())))
    }
}

#[test]
fn mixed_audio_path_persists_without_transcription() {
    run(async {
        let mixed_path = "/tmp/mixed-fixed.m4a";
        let init = MeetingCenterInit::new(make_store().store, Rc::new(FakeRecorder::default()), Rc::new(FixedMixer(mixed_path)));
        let center = MeetingCenter::new(init);

        center.start_adhoc_recording("전사 없음", None).await.unwrap();
        let finished = center.stop_recording().await.unwrap().unwrap();

        assert_eq!(finished.status, MeetingStatus::Done);
        assert_eq!(finished.mixed_audio_path.as_deref(), Some(mixed_path));
        assert_eq!(finished.transcript, "");
    });
}

struct ScriptedAnalyzer(fn() -> Result<MeetingSummary>);

impl MeetingSummarizing for ScriptedAnalyzer {
    fn summarize(&self, _prompt: &str, _title: &str) -> LocalFuture<Result<MeetingSummary>> {
        ready((self.0)())
    }
}

#[test]
fn summary_failure_marks_meeting_failed_and_keeps_transcript() {
    run(async {
        let Made { center, .. } = make_center(|init| init.analyzer = Some(Rc::new(ScriptedAnalyzer(|| bail!("Down")))));

        center.start_adhoc_recording("요약이 죽은 미팅", None).await.unwrap();
        let finished = center.stop_recording().await.unwrap().unwrap();

        assert_eq!(finished.status, MeetingStatus::Failed);
        assert!(finished.failure_reason.unwrap().contains("요약 실패"));
        assert!(finished.transcript.contains("위젯 개선 건"));
    });
}

#[test]
fn empty_summary_is_failure_not_silent_done() {
    run(async {
        let blank = ScriptedAnalyzer(|| Ok(MeetingSummary { summary: "   \n  ".to_owned() }));
        let Made { center, .. } = make_center(|init| init.analyzer = Some(Rc::new(blank)));

        center.start_adhoc_recording("빈 요약", None).await.unwrap();
        let finished = center.stop_recording().await.unwrap().unwrap();

        assert_eq!(finished.status, MeetingStatus::Failed);
        assert!(finished.failure_reason.unwrap().contains("비어 있"));
    });
}

fn with_audio_pair(folder: &TempFolder, meeting: Meeting) -> Meeting {
    Meeting { mic_audio_path: Some(folder.write("mic.caf", "녹음")), mixed_audio_path: Some(folder.write("mixed.m4a", "녹음")), ..meeting }
}

#[test]
fn reprocess_after_summary_failure_skips_transcription() {
    run(async {
        let transcriber = CountingTranscriber::new("다시 전사됨");
        let Made { center, rows, .. } = transcribed_by(transcriber.clone());
        let folder = TempFolder::new("summary-retry");
        let meeting = with_audio_pair(
            &folder,
            Meeting {
                segments: vec![seg(0.0, 4.0, "이미 전사된 내용")],
                transcript: "[00:00] 이미 전사된 내용".to_owned(),
                failure_reason: Some("요약 실패: 세션이 죽었습니다.".to_owned()),
                ..with_status("요약만 실패", MeetingStatus::Failed)
            },
        );
        rows.put(&meeting);

        let prepared = center.prepare_reprocess(&meeting.id, None, false).await.unwrap().unwrap();
        let done = center.process_recording(prepared).await.unwrap().unwrap();

        assert_eq!(transcriber.calls.get(), 0);
        assert_eq!(done.status, MeetingStatus::Done);
        assert!(done.transcript.contains("이미 전사된 내용"));
        assert_ne!(done.summary, "");
    });
}

#[test]
fn reprocess_after_transcription_failure_runs_transcription_again() {
    run(async {
        let transcriber = CountingTranscriber::new("더 좋은 모델로 다시 전사");
        let Made { center, rows, .. } = transcribed_by(transcriber.clone());
        let folder = TempFolder::new("retranscribe");
        let meeting = with_audio_pair(
            &folder,
            Meeting {
                segments: vec![seg(0.0, 4.0, "옛 모델의 엉망 전사")],
                transcript: "[00:00] 옛 모델의 엉망 전사".to_owned(),
                failure_reason: Some("전사 실패: 깨진 JSON".to_owned()),
                ..with_status("전사가 나빴던 미팅", MeetingStatus::Failed)
            },
        );
        rows.put(&meeting);

        let prepared = center.prepare_reprocess(&meeting.id, None, false).await.unwrap().unwrap();
        let done = center.process_recording(prepared).await.unwrap().unwrap();

        assert_eq!(transcriber.calls.get(), 1);
        assert!(done.transcript.contains("다시 전사"));
    });
}

#[test]
fn done_meeting_can_be_forced_to_transcribe_again() {
    run(async {
        let folder = TempFolder::new("force-retranscribe");
        let make_done_meeting = |rows: &MadeStore| {
            let meeting = with_audio_pair(
                &folder,
                Meeting {
                    segments: vec![seg(0.0, 4.0, "구멍 뚫린 옛 전사")],
                    transcript: "[00:00] 구멍 뚫린 옛 전사".to_owned(),
                    summary: "옛 요약".to_owned(),
                    ..with_status("58%만 전사된 미팅", MeetingStatus::Done)
                },
            );
            rows.put(&meeting);
            meeting
        };
        let center_of = |rows: &MadeStore, transcriber: &Rc<CountingTranscriber>| {
            MeetingCenter::new(MeetingCenterInit {
                transcription: pipeline_of(transcriber.clone()),
                ..full_init(rows.store.clone(), Rc::new(FakeRecorder::default()))
            })
        };

        let rows = make_store();
        let transcriber = CountingTranscriber::new("2패스까지 붙은 새 전사");
        let meeting = make_done_meeting(&rows);
        let prepared = center_of(&rows, &transcriber).prepare_reprocess(&meeting.id, Some(false), false).await.unwrap().unwrap();
        assert_eq!(prepared.meeting.status, MeetingStatus::Transcribing);
        let done = center_of(&rows, &transcriber).process_recording(prepared).await.unwrap().unwrap();
        assert_eq!(transcriber.calls.get(), 1);
        assert!(done.transcript.contains("새 전사"));

        let rows = make_store();
        let transcriber = CountingTranscriber::new("2패스까지 붙은 새 전사");
        let meeting = make_done_meeting(&rows);
        let prepared = center_of(&rows, &transcriber).prepare_reprocess(&meeting.id, None, false).await.unwrap().unwrap();
        assert_eq!(prepared.meeting.status, MeetingStatus::Summarizing);
        center_of(&rows, &transcriber).process_recording(prepared).await.unwrap();
        assert_eq!(transcriber.calls.get(), 0);
    });
}

#[test]
fn playback_url_fallback_chain() {
    let meeting = Meeting {
        system_audio_path: Some("/rec/a-system.mov".to_owned()),
        mic_audio_path: Some("/rec/a-mic.caf".to_owned()),
        mixed_audio_path: Some("/rec/a-system.mixed.m4a".to_owned()),
        ..new_meeting("재생")
    };
    assert_eq!(playback_path(&meeting, Some(&|_| true)).as_deref(), Some("/rec/a-system.mixed.m4a"));
    let meeting = Meeting { mixed_audio_path: None, ..meeting };
    let only = |existing: &'static str| playback_path(&meeting, Some(&move |path| path == existing));
    assert_eq!(only("/rec/a-system.mixed.m4a").as_deref(), Some("/rec/a-system.mixed.m4a"));
    assert_eq!(only("/rec/a-mic.caf").as_deref(), Some("/rec/a-mic.caf"));
    assert_eq!(only("/rec/a-system.mov").as_deref(), Some("/rec/a-system.mov"));
    assert_eq!(playback_path(&meeting, Some(&|_| false)), None);
}

#[test]
fn delete_meeting_refuses_active_recording() {
    run(async {
        let Made { center, rows, .. } = make_center(|_| {});
        let meeting = center.start_adhoc_recording("녹음 중", None).await.unwrap();

        center.delete_meeting(&meeting.id).await.unwrap();

        assert!(rows.fetch(&meeting.id).is_some());
        center.stop_recording().await.unwrap();
    });
}

#[test]
fn pause_outside_recording_is_ignored() {
    run(async {
        let Made { center, recorder, .. } = make_center(|_| {});

        center.pause_recording(None);
        center.resume_recording(None);

        assert_eq!(*recorder.paused_states.borrow(), [] as [bool; 0]);
        assert!(!center.is_paused());
    });
}

#[test]
fn pause_and_resume_reach_recorder_once() {
    run(async {
        let Made { center, recorder, .. } = make_center(|_| {});
        center.start_adhoc_recording("쉬는 시간", None).await.unwrap();

        center.pause_recording(None);
        center.pause_recording(None);
        assert!(center.is_paused());
        assert!(center.is_recording());

        center.resume_recording(None);
        center.resume_recording(None);
        assert!(!center.is_paused());
        assert_eq!(*recorder.paused_states.borrow(), [true, false]);
        center.stop_recording().await.unwrap();
    });
}

#[test]
fn finishing_while_paused_records_paused_seconds() {
    run(async {
        let Made { center, rows, recorder } = make_center(|_| {});
        let meeting = center.start_adhoc_recording("쉬는 시간", None).await.unwrap();
        let base = now_ms();
        let after = |seconds: i64| Some(base + seconds * 1000);

        center.pause_recording(after(60));
        center.resume_recording(after(90));
        center.pause_recording(after(120));
        let end = after(180);
        let finished = center.finish_recording(end).await.unwrap().unwrap();

        assert_eq!(recorder.stopped.get(), 1);
        assert_eq!(finished.meeting.ended_at, end.map(to_iso));
        assert_eq!(finished.meeting.paused_seconds, 90.0);
        assert!(!center.is_paused());
        assert_eq!(center.recording_pause(), new_recording_pause());

        let stored = rows.fetch(&meeting.id).unwrap();
        assert_eq!(stored.paused_seconds, 90.0);
        assert_eq!(stored.status, MeetingStatus::Transcribing);
    });
}

#[test]
fn pause_during_finish_is_ignored() {
    run(async {
        let recorder = SlowRecorder::stopping_in(30);
        let center = bare_with(&make_store().store, recorder.clone());
        center.start_adhoc_recording("미팅", None).await.unwrap();

        let finishing = start_finishing(&center);
        rt::sleep(5).await;
        center.pause_recording(None);

        assert!(finishing.wait().await);
        assert_eq!(*recorder.paused_states.borrow(), [] as [bool; 0]);
        assert!(!center.is_paused());
    });
}

#[test]
fn delete_meeting_refused_while_paused() {
    run(async {
        let Made { center, rows, .. } = make_center(|_| {});
        let meeting = center.start_adhoc_recording("쉬는 중", None).await.unwrap();
        center.pause_recording(None);

        center.delete_meeting(&meeting.id).await.unwrap();

        assert!(rows.fetch(&meeting.id).is_some());
        center.stop_recording().await.unwrap();
    });
}

#[test]
fn pause_before_recorder_starts_stays_paused() {
    run(async {
        let recorder = Rc::new(SlowRecorder { start: Some(30), ..SlowRecorder::default() });
        let center = bare_with(&make_store().store, recorder.clone());

        let starting = start_recording(&center);
        rt::sleep(5).await;
        center.pause_recording(None);
        starting.wait().await;

        assert!(center.is_recording());
        assert!(center.is_paused());
        assert_eq!(*recorder.paused_states.borrow(), [true]);
        center.stop_recording().await.unwrap();
    });
}

#[test]
fn failed_start_clears_pause_ledger() {
    run(async {
        let center = bare_with(&make_store().store, Rc::new(FailingRecorder { delay: Some(30) }));

        let starting = start_recording(&center);
        rt::sleep(5).await;
        center.pause_recording(None);
        starting.wait().await;

        assert!(!center.is_recording());
        assert!(!center.is_paused());
    });
}

struct FailingTranscriber;

impl Transcribing for FailingTranscriber {
    fn transcribe(&self, _audio_path: &str, _hint: Option<&str>) -> LocalFuture<Result<Vec<TranscriptSegment>>> {
        ready(Err(ProcessError::launch_failed("전사 모델 없음").into()))
    }
}

#[test]
fn transcription_failure_marks_meeting_failed() {
    run(async {
        let Made { center, .. } = make_center(|init| {
            init.transcription = pipeline_of(Rc::new(FailingTranscriber));
            init.analyzer = None;
        });

        center.start_adhoc_recording("미팅", None).await.unwrap();
        let finished = center.stop_recording().await.unwrap().unwrap();
        assert_eq!(finished.status, MeetingStatus::Failed);
        assert!(finished.failure_reason.unwrap().contains("전사 실패"));
    });
}

fn hint_of(title: &str, speakers: &[(&str, &str)]) -> String {
    korean();
    transcription_hint(&Meeting { speaker_names: names(speakers), ..new_meeting(title) })
}

#[test]
fn hint_carries_title_and_named_speakers() {
    assert_eq!(hint_of("팀 주간회의", &[("상대1", "이영희"), ("나", "홍길동")]), "팀 주간회의, 이영희, 홍길동");
}

#[test]
fn hint_skips_auto_labels_and_blank_names() {
    assert_eq!(hint_of("스펙 리뷰", &[("상대1", "  ")]), "스펙 리뷰");
    assert_eq!(hint_of("   ", &[]), "");
}

fn far_apart() -> [TranscriptSegment; 2] {
    [said(0.0, 10.0, "앞머리", "화자1"), said(120.0, 130.0, "한참 뒤", "화자2")]
}

#[test]
fn stored_transcript_keeps_its_shape() {
    let text = plain_text(&far_apart());

    assert_eq!(text, "[00:00] 화자1: 앞머리\n[02:00] 화자2: 한참 뒤");
    assert_eq!(parse_legacy(&text).len(), 2);
}

#[test]
fn prompt_copy_shows_the_holes() {
    korean();
    let text = TranscriptMerger::plain_text(&far_apart(), &IndexMap::new(), &[TranscriptGap { start: 10.0, end: 120.0 }]);

    assert_eq!(text, "[00:00] 화자1: 앞머리\n[00:10] ⟨전사 없음 · 110초⟩\n[02:00] 화자2: 한참 뒤");
}

#[test]
fn keeps_minute_seconds_past_an_hour() {
    assert!(plain_text(&[seg(3776.0, 3780.0, "막바지")]).starts_with("[62:56]"));
}

#[test]
fn document_lists_missing_ranges() {
    korean();
    let meeting = Meeting {
        segments: vec![seg(0.0, 10.0, "시작")],
        coverage: Some(TranscriptCoverage { duration: 120.0, gaps: vec![TranscriptGap { start: 10.0, end: 120.0 }], recovered_seconds: 0.0 }),
        summary: "## 핵심 내용".to_owned(),
        ..with_status("위클리", MeetingStatus::Done)
    };
    let markdown = MeetingDocument::markdown(&meeting);

    assert!(markdown.contains("전사 누락:"));
    assert!(markdown.contains("00:10 ~ 02:00"));
}

fn decoded(text: &str) -> Meeting {
    meeting_schema().decode(&json::parse(text).unwrap()).unwrap()
}

#[test]
fn legacy_row_without_new_keys_still_decodes() {
    let meeting = decoded(
        r###"{"id":"m1","title":"7월 킥오프","scheduledAt":"2025-05-27T00:53:20Z","status":"done",
      "transcript":"[00:03] S1: 시작합시다","summary":"## 핵심 내용","micAudioPath":"/tmp/a.caf"}"###,
    );

    assert_eq!(meeting.title, "7월 킥오프");
    assert_eq!(meeting.segments, []);
    assert!(meeting.speaker_names.is_empty());
    assert_eq!(meeting.diarization_note, None);
    assert_eq!(meeting.origin, None);
    assert_eq!(meeting.coverage, None);
    assert_eq!(meeting.paused_seconds, 0.0);
}

#[test]
fn round_trip_keeps_new_fields() {
    let meeting = Meeting {
        paused_seconds: 90.0,
        segments: vec![said(0.0, 3.0, "안녕하세요", "상대1")],
        speaker_names: names(&[("상대1", "김OO")]),
        diarization_note: Some("건너뜀".to_owned()),
        origin: Some(MeetingOrigin {
            app_name: "Google Chrome".to_owned(),
            bundle_id: "com.google.Chrome".to_owned(),
            window_title: "위클리 - Google Meet".to_owned(),
        }),
        ..with_status("위클리", MeetingStatus::Done)
    };
    let decoded = decoded(&json::stringify(&meeting));

    assert_eq!(decoded.segments, meeting.segments);
    assert_eq!(decoded.speaker_names, names(&[("상대1", "김OO")]));
    assert_eq!(decoded.origin.unwrap().bundle_id, "com.google.Chrome");
    assert_eq!(decoded.paused_seconds, 90.0);
}

#[test]
fn parses_legacy_transcript_back_into_segments() {
    let segments = parse_legacy("[00:03] S1: 시작합시다\n[01:05] S2: 네 좋습니다\n[1:02:07] S1: 마무리하죠\n형식이 없는 줄");

    assert_eq!(segments.len(), 4);
    assert_eq!(segments[0].speaker.as_deref(), Some("S1"));
    assert_eq!(segments[0].start, 3.0);
    assert_eq!(segments[1].start, 65.0);
    assert_eq!(segments[2].start, 3727.0);
    assert!(!is_seekable(&segments[3]));
    assert_eq!(segments[3].text, "형식이 없는 줄");
}

#[test]
fn display_segments_prefers_stored_segments() {
    let shown = |meeting: &Meeting| display_segments(meeting).iter().map(|segment| segment.text.clone()).collect::<Vec<_>>();
    let legacy = Meeting { transcript: "[00:00] 옛 경로".to_owned(), ..new_meeting("a") };
    assert_eq!(shown(&legacy), ["옛 경로"]);

    let stored = Meeting { segments: vec![seg(0.0, 1.0, "새 경로")], ..legacy };
    assert_eq!(shown(&stored), ["새 경로"]);
}

#[test]
fn plain_text_uses_assigned_names() {
    korean();
    let segments = [said(0.0, 3.0, "안녕하세요", "상대1"), said(3.0, 6.0, "네 반갑습니다", "나")];
    let text = TranscriptMerger::plain_text(&segments, &names(&[("상대1", "김OO")]), &[]);

    assert!(text.contains("[00:00] 김OO: 안녕하세요"));
    assert!(text.contains("[00:03] 나: 네 반갑습니다"));
}

#[test]
fn rename_speaker_rewrites_transcript() {
    run(async {
        let rows = make_store();
        let center = bare_center(&rows.store);
        let meeting = Meeting {
            segments: vec![said(0.0, 3.0, "안녕하세요", "상대1")],
            transcript: "[00:00] 상대1: 안녕하세요".to_owned(),
            ..with_status("위클리", MeetingStatus::Done)
        };
        rows.put(&meeting);

        center.rename_speaker(&meeting.id, "상대1", "김OO").await.unwrap();

        let named = rows.fetch(&meeting.id).unwrap();
        assert_eq!(named.speaker_names["상대1"], "김OO");
        assert_eq!(named.transcript, "[00:00] 김OO: 안녕하세요");
        assert_eq!(display_name(&named, "상대1"), "김OO");

        center.rename_speaker(&meeting.id, "상대1", "  ").await.unwrap();
        let cleared = rows.fetch(&meeting.id).unwrap();
        assert_eq!(cleared.speaker_names.get("상대1"), None);
        assert_eq!(cleared.transcript, "[00:00] 상대1: 안녕하세요");
    });
}

#[test]
fn concurrent_renames_keep_mapping_and_transcript_consistent() {
    run(async {
        let rows = make_store();
        let center = bare_center(&rows.store);
        let meeting = Meeting {
            segments: vec![said(0.0, 3.0, "안녕하세요", "상대1"), said(3.0, 6.0, "네", "상대2")],
            ..with_status("위클리", MeetingStatus::Done)
        };
        rows.put(&meeting);

        let (first, second) = join(center.rename_speaker(&meeting.id, "상대1", "김OO"), center.rename_speaker(&meeting.id, "상대2", "박OO")).await;
        first.unwrap();
        second.unwrap();

        let stored = rows.fetch(&meeting.id).unwrap();
        assert_eq!(stored.speaker_names, names(&[("상대1", "김OO"), ("상대2", "박OO")]));
        assert!(stored.transcript.contains("김OO") && stored.transcript.contains("박OO"));
    });
}

async fn record(center: &MeetingCenter, title: &str) -> Meeting {
    let meeting = center.start_adhoc_recording(title, None).await.unwrap();
    center.finish_recording(None).await.unwrap();
    meeting
}

async fn listed_as(center: &MeetingCenter, id: &str) -> Rc<Meeting> {
    center.meetings().await.unwrap().iter().find(|meeting| meeting.id == id).unwrap().clone()
}

fn change(rows: &MadeStore, id: &str, apply: impl FnOnce(&mut Meeting)) {
    rows.local
        .mutate(MEETING_KIND, id, &meeting_schema(), |meeting: &mut Meeting| {
            apply(meeting);
            true
        })
        .unwrap();
}

#[test]
fn unchanged_rows_reuse_the_same_buffer() {
    run(async {
        let center = bare_center(&make_store().store);
        record(&center, "첫 미팅").await;

        let first = center.meetings().await.unwrap();
        let second = center.meetings().await.unwrap();

        assert!(Rc::ptr_eq(&first, &second));
    });
}

#[test]
fn changed_row_is_refetched() {
    run(async {
        let center = bare_center(&make_store().store);
        let meeting = record(&center, "옛 제목").await;
        center.meetings().await.unwrap();

        center.rename_meeting(&meeting.id, "새 제목").await.unwrap();

        assert_eq!(listed_as(&center, &meeting.id).await.title, "새 제목");
    });
}

#[test]
fn concurrent_reads_never_diverge_from_store() {
    run(async {
        let rows = make_store();
        let center = bare_center(&rows.store);
        let ids: Vec<String> = (0..13)
            .map(|index| {
                let meeting = Meeting {
                    scheduled_at: at(1_786_000_000 + index),
                    transcript: "가".repeat(2000),
                    ..with_status(&format!("미팅 {index}"), MeetingStatus::Summarizing)
                };
                rows.put(&meeting);
                meeting.id
            })
            .collect();
        center.meetings().await.unwrap();

        for round in 0..40 {
            change(&rows, &ids[round % ids.len()], |value| {
                value.status = if round % 2 == 0 { MeetingStatus::Done } else { MeetingStatus::Summarizing };
            });
            change(&rows, &ids[(round + 5) % ids.len()], |value| value.summary = format!("라운드 {round}"));
            for read in join_all((0..6).map(|_| center.meetings())).await {
                read.unwrap();
            }
            let rival = bare_center(&rows.store);
            let cached = center.meetings().await.unwrap();
            let truth = rival.meetings().await.unwrap();
            assert_eq!(cached, truth);
        }
    });
}

#[test]
fn completed_meeting_never_stays_in_progress() {
    run(async {
        let rows = make_store();
        let center = bare_center(&rows.store);
        let meeting = record(&center, "재요약 대상").await;
        change(&rows, &meeting.id, |value| value.status = MeetingStatus::Summarizing);
        assert_eq!(listed_as(&center, &meeting.id).await.status, MeetingStatus::Summarizing);

        change(&rows, &meeting.id, |value| value.status = MeetingStatus::Done);
        assert_eq!(listed_as(&center, &meeting.id).await.status, MeetingStatus::Done);
    });
}

#[test]
fn added_and_deleted_rows_are_reflected() {
    run(async {
        let center = bare_center(&make_store().store);
        let first = record(&center, "하나").await;
        assert_eq!(center.meetings().await.unwrap().len(), 1);

        let second = record(&center, "둘").await;
        assert_eq!(center.meetings().await.unwrap().len(), 2);

        center.delete_meeting(&first.id).await.unwrap();
        let left: Vec<String> = center.meetings().await.unwrap().iter().map(|meeting| meeting.id.clone()).collect();
        assert_eq!(left, [second.id]);
    });
}

#[test]
fn backfill_stores_segments_for_legacy_meetings() {
    run(async {
        let rows = make_store();
        let center = bare_center(&rows.store);
        let legacy = Meeting {
            transcript: "[00:05] 나: 안녕하세요\n[00:12] 상대1: 반갑습니다".to_owned(), ..with_status("구 미팅", MeetingStatus::Done)
        };
        rows.put(&legacy);

        center.backfill_transcript_segments().await.unwrap();

        let stored = rows.fetch(&legacy.id).unwrap();
        assert_eq!(stored.segments.len(), 2);
        assert_eq!(stored.segments[0].speaker.as_deref(), Some("나"));
        assert_eq!(stored.segments[0].start, 5.0);
        assert_eq!(stored.transcript, legacy.transcript);
    });
}

#[test]
fn delete_removes_transcription_intermediates() {
    run(async {
        let rows = make_store();
        let center = bare_center(&rows.store);
        let folder = TempFolder::new("meeting-cleanup");
        let [mixed, wav, json] = ["m-system.mixed.m4a", "m-system.mixed.16k.wav", "m-system.mixed.16k.json"].map(|name| folder.write(name, "x"));
        let meeting = Meeting { mixed_audio_path: Some(mixed.clone()), ..with_status("정리 대상", MeetingStatus::Done) };
        rows.put(&meeting);

        center.delete_meeting(&meeting.id).await.unwrap();

        assert!(!exists(&mixed));
        assert!(!exists(&wav));
        assert!(!exists(&json));
    });
}
