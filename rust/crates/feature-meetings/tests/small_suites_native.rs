mod support_native;

use feature_meetings::echo_filter::EchoFilter;
use feature_meetings::meeting::{SegmentLabel, TranscriptSegment};
use feature_meetings::recording_pause::{RecordingPause, is_paused, new_recording_pause, pause_at, pause_total, resume_at};
use feature_meetings::transcription::TranscriptRepeats;
use support_native::{korean, said, seg};

fn mine(text: &str, start: f64, end: f64) -> TranscriptSegment {
    said(start, end, text, SegmentLabel::ME)
}

fn theirs(text: &str, start: f64, end: f64) -> TranscriptSegment {
    said(start, end, text, &SegmentLabel::other(1))
}

#[test]
fn folds_echo_despite_differing_words() {
    korean();
    let system = [theirs("저는 검색 팀에서 색인 파이프라인을 맡고 있습니다. 잘 부탁드리겠습니다. 아마 공지에서 글로는 많이 보셨죠?", 0.0, 18.0)];
    let mic = [mine("저는 검색 팀에서 색인 파이브라인을 맡고 있습니다. 잘 부탁드리겠습니다. 아마 공지에서 글로는 많이 보셨죠?", 0.0, 18.0)];
    let result = EchoFilter::fold(&mic, &system);
    assert_eq!(result.folded, 1);
    assert_eq!(result.kept, []);
}

#[test]
fn folds_lagging_echo_with_shifted_boundaries() {
    korean();
    let system = [theirs(
        concat!(
            "제가 어제 로그를 보면서 발견한 케이스가 있어가지고 캐시 만료 처리 관련해서 ",
            "만약에 작업을 하게 된다면 범위가 어느 정도 될지는 오늘 확인 예정이고 또 배치 ",
            "서버랑 웹 작업은 금요일부터 착수할 예정입니다. 이상입니다."
        ),
        343.0,
        359.0,
    )];
    let mic = [mine("서버랑 웹 작업은 금요일부터 착수할 예정입니다. 감사합니다.", 359.0, 366.0)];
    assert_eq!(EchoFilter::fold(&mic, &system).folded, 1);
}

#[test]
fn keeps_segment_that_mixes_my_words_with_echo() {
    korean();
    let system = [theirs("요즘에 데이터 팀은 바쁜 것 같긴 하고 플랫폼 쪽은 일이 어느 정도 있으세요? 혼자서 가능하시잖아요.", 992.0, 1004.0)];
    let result = EchoFilter::fold(&[mine("일은 많아요. 혼자서 가능하시잖아요.", 1004.0, 1010.0)], &system);
    assert_eq!(result.folded, 0);
    assert_eq!(result.kept.len(), 1);
}

#[test]
fn keeps_my_own_speech() {
    korean();
    let system = [theirs("네 지금 디자인 검수 진행 중이시라 이슈도 올라오고 있고 계속 추가 논의가 있어서 변경 사항도 있고 한 상태인데요.", 180.0, 200.0)];
    let mic = [mine("아 제가 위키무서로 옮겨서 그 쓰레드의 위키무서를 올렸는데 다시 불러볼게요. 네 알겠습니다.", 185.0, 198.0)];
    let result = EchoFilter::fold(&mic, &system);
    assert_eq!(result.folded, 0);
    assert_eq!(result.kept.len(), 1);
}

#[test]
fn keeps_short_backchannel() {
    korean();
    let result = EchoFilter::fold(&[mine("네 알겠습니다", 10.0, 12.0)], &[theirs("네 알겠습니다", 10.0, 12.0)]);
    assert_eq!(result.folded, 0);
}

#[test]
fn keeps_same_words_spoken_much_later() {
    korean();
    let text = "처음엔 200ms 만에 응답이 됐었는데 나중에 한 1년 뒤에 보니까 API 기능들이 붙고 붙고 붙어서 4초 걸린다든지 이런 일들이 실제로 일어나거든요.";
    let result = EchoFilter::fold(&[mine(text, 900.0, 920.0)], &[theirs(text, 60.0, 80.0)]);
    assert_eq!(result.folded, 0);
}

#[test]
fn leaves_echo_free_meeting_untouched() {
    korean();
    let system =
        [theirs("이번 VoC는 알림 설정 관련 문의가 가장 많았습니다.", 0.0, 6.0), theirs("웹에서는 비밀번호 재설정 플로우가 아예 없습니다.", 20.0, 26.0)];
    let mic = [
        mine("그 건은 제가 서버 쪽이랑 오후에 미팅 잡아서 공수 확인해 보겠습니다.", 6.0, 14.0),
        mine("iOS도 동일하게 필요한 작업인지 확인해서 공유드릴게요.", 26.0, 33.0),
    ];
    let result = EchoFilter::fold(&mic, &system);
    assert_eq!(result.folded, 0);
    assert_eq!(result.kept.len(), 2);
}

#[test]
fn keeps_everything_when_there_is_no_other_track() {
    korean();
    let mic = [mine("오늘 스프린트 회고 시작하겠습니다. 먼저 지난주 액션 아이템부터 보겠습니다.", 0.0, 8.0)];
    let result = EchoFilter::fold(&mic, &[]);
    assert_eq!(result.folded, 0);
    assert_eq!(result.kept.len(), 1);
}

#[test]
fn note_reports_folded_count_only_when_something_was_folded() {
    korean();
    assert_eq!(EchoFilter::note(0), None);
    assert!(EchoFilter::note(107).unwrap().contains("107줄"));
}

const START: i64 = 1_786_000_000 * 1000;

fn after(seconds: i64) -> i64 {
    START + seconds * 1000
}

#[test]
fn accumulates_across_two_pauses() {
    let mut pause = new_recording_pause();
    pause_at(&mut pause, after(60));
    resume_at(&mut pause, after(90));
    pause_at(&mut pause, after(200));
    resume_at(&mut pause, after(260));

    assert!(!is_paused(&pause));
    assert_eq!(pause.accumulated, 90.0);
    assert_eq!(pause_total(&pause, after(1_000)), 90.0);
}

#[test]
fn open_pause_counts_up_to_now() {
    let mut pause = new_recording_pause();
    pause_at(&mut pause, after(100));

    assert!(is_paused(&pause));
    assert_eq!(pause_total(&pause, after(130)), 30.0);
}

#[test]
fn duplicate_pause_and_resume_are_no_ops() {
    let mut pause = new_recording_pause();
    resume_at(&mut pause, START);
    assert_eq!(pause, RecordingPause::default());

    pause_at(&mut pause, after(10));
    pause_at(&mut pause, after(20));
    resume_at(&mut pause, after(30));
    assert_eq!(pause.accumulated, 20.0);
}

#[test]
fn clamps_negative_intervals() {
    let mut pause = new_recording_pause();
    pause_at(&mut pause, after(50));
    resume_at(&mut pause, after(40));
    assert_eq!(pause.accumulated, 0.0);
}

fn line(text: &str, start: f64) -> TranscriptSegment {
    seg(start, start + 5.0, text)
}

#[test]
fn folds_consecutive_repeats_of_same_speaker() {
    korean();
    let result = TranscriptRepeats::fold(vec![
        line("다음 시간에는 정렬을 봅니다.", 0.0),
        line("시청해 주셔서 감사합니다.", 5.0),
        line("시청해 주셔서 감사합니다. ", 10.0),
        line("시청해 주셔서 감사합니다.", 15.0),
    ]);
    assert_eq!(result.folded, 2);
    assert_eq!(result.kept.iter().map(|segment| segment.start).collect::<Vec<_>>(), [0.0, 5.0]);
}

#[test]
fn keeps_repeat_across_speakers() {
    korean();
    let result = TranscriptRepeats::fold(vec![mine("네, 맞아요.", 0.0, 5.0), theirs("네, 맞아요.", 5.0, 10.0)]);
    assert_eq!(result.folded, 0);
    assert_eq!(result.kept.len(), 2);
}

#[test]
fn keeps_repeat_separated_by_other_line() {
    korean();
    let result = TranscriptRepeats::fold(vec![line("질문 있나요?", 0.0), line("없습니다.", 5.0), line("질문 있나요?", 10.0)]);
    assert_eq!(result.folded, 0);
}

#[test]
fn empty_input_folds_nothing() {
    korean();
    let result = TranscriptRepeats::fold(Vec::new());
    assert_eq!(result.kept, []);
    assert_eq!(result.folded, 0);
    assert_eq!(TranscriptRepeats::note(0), None);
}
