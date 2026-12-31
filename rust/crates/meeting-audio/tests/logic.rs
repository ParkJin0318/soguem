use std::time::{Duration, UNIX_EPOCH};

use meeting_audio::calls::{WindowInfo, conferencing_window, microphone_app};
use meeting_audio::command::{Order, has_flag, option};
use meeting_audio::gates::{Admission, MicGate, SystemGate};
use meeting_audio::levels::level_stream;
use meeting_audio::restart::{ATTEMPTS, Restarts, gave_up_message, next_attempt};
use meeting_audio::speech::{VoicedTurn, WindowLevels, has_speech, voiced_turns};
use meeting_audio::track::{converted_capacity, mic_start_offset, silence_chunks};
use meeting_audio::transcript::{Line, clips, lines, overlap, phrases};
use tinyasr::Word;

fn arguments(line: &str) -> Vec<String> {
    line.split(' ').map(str::to_owned).collect()
}

fn window(bundle_id: &str, app_name: &str, title: Option<&str>) -> WindowInfo {
    WindowInfo { bundle_id: bundle_id.to_owned(), app_name: app_name.to_owned(), title: title.map(str::to_owned) }
}

fn found(bundle_id: &str, windows: Vec<WindowInfo>) -> Option<(String, String)> {
    conferencing_window(bundle_id, windows, |title, hint| title.contains(hint)).map(|found| (found.app_name, found.title))
}

#[test]
fn options_take_the_value_after_the_first_match() {
    let arguments = arguments("--offset 1.5 --mic a --mic b --system");
    assert_eq!(option("--offset", &arguments), Some("1.5"));
    assert_eq!(option("--mic", &arguments), Some("a"));
    assert_eq!(option("--system", &arguments), None);
    assert!(has_flag("--system", &arguments));
    assert!(!has_flag("--no-boost", &arguments));
}

#[test]
fn orders_ignore_surrounding_blanks_and_unknown_words() {
    assert_eq!(Order::parse(" pause\t"), Some(Order::Pause));
    assert_eq!(Order::parse("resume"), Some(Order::Resume));
    assert_eq!(Order::parse("retry-mic"), Some(Order::RetryMic));
    assert_eq!(Order::parse("stop"), Some(Order::Stop));
    assert_eq!(Order::parse("stop\r"), None);
    assert_eq!(Order::parse("Stop"), None);
    assert_eq!(Order::parse(""), None);
}

#[test]
fn level_stream_keeps_only_the_newest_value() {
    let (sender, receiver) = level_stream(Some(1));
    sender.send(0.1);
    sender.send(0.2);
    sender.finish();
    sender.send(0.3);
    assert_eq!(receiver.collect::<Vec<_>>(), [0.2]);
}

#[test]
fn level_stream_wakes_a_waiting_reader() {
    let (sender, receiver) = level_stream(Some(1));
    let reader = std::thread::spawn(move || receiver.count());
    std::thread::sleep(Duration::from_millis(20));
    drop(sender);
    assert_eq!(reader.join().unwrap(), 0);
}

#[test]
fn silence_is_written_a_second_at_a_time() {
    assert_eq!(silence_chunks(2.5, 48_000.0).collect::<Vec<_>>(), [48_000, 48_000, 24_000]);
    assert_eq!(silence_chunks(0.06, 16_000.0).collect::<Vec<_>>(), [960]);
    assert_eq!(silence_chunks(1.0, 0.0).count(), 0);
}

#[test]
fn converted_buffers_leave_room_for_rounding() {
    assert_eq!(converted_capacity(2400, 2.0), 4801);
    assert_eq!(converted_capacity(4096, 48_000.0 / 44_100.0), 4460);
}

#[test]
fn mic_offset_never_goes_below_zero() {
    let (early, late) = (UNIX_EPOCH + Duration::from_secs(10), UNIX_EPOCH + Duration::from_millis(10_250));
    assert_eq!(mic_start_offset(Some(early), Some(late)), 0.25);
    assert_eq!(mic_start_offset(Some(late), Some(early)), 0.0);
    assert_eq!(mic_start_offset(None, Some(late)), 0.0);
    assert_eq!(mic_start_offset(Some(early), None), 0.0);
}

#[test]
fn gap_is_measured_from_the_previous_buffer_and_forgotten_by_a_pause() {
    let mut gate = MicGate::default();
    assert_eq!(gate.gap_before(0.0, 0.5), None);
    assert_eq!(gate.gap_before(0.5, 0.5), None);
    assert_eq!(gate.gap_before(1.75, 0.25), Some(0.75));
    assert_eq!(gate.gap_before(1.0, 0.25), None);
    gate.set_paused(true);
    assert_eq!(gate.admit(true, true), Admission::Paused);
    gate.set_paused(false);
    assert_eq!(gate.gap_before(60.0, 0.5), None);
}

#[test]
fn system_gate_counts_only_while_running() {
    let mut gate = SystemGate::default();
    gate.set_paused(true);
    assert!(!gate.admit());
    gate.close();
    assert!(gate.admit());
    gate.heard(0.4);
    gate.heard(0.2);
    assert_eq!((gate.received(), gate.take_level(), gate.take_level()), (1, 0.4, 0.0));
}

#[test]
fn stale_replacements_are_dropped() {
    let mut restarts = Restarts::default();
    let first = restarts.begin();
    assert!(restarts.is_current(first));
    let second = restarts.begin();
    assert!(!restarts.is_current(first));
    restarts.stop();
    assert!(!restarts.is_current(second));
    let mut attempts = vec![0];
    while let Some(next) = attempts.last().copied().and_then(next_attempt) {
        attempts.push(next);
    }
    assert_eq!(attempts.len(), ATTEMPTS as usize);
    assert_eq!(gave_up_message(None), "마이크 엔진을 다시 켜지 못해 마이크 녹음을 포기합니다: 입력 형식을 얻지 못했습니다");
    assert_eq!(gave_up_message(Some("x")), "마이크 엔진을 다시 켜지 못해 마이크 녹음을 포기합니다: x");
}

#[test]
fn speech_needs_three_seconds_of_turns() {
    let mut levels = vec![0.02; 11];
    assert_eq!(voiced_turns(&levels), [VoicedTurn { start: 0.0, end: 2.75 }]);
    assert!(!has_speech(&levels));
    levels.extend([0.0, 0.0, 0.012]);
    assert_eq!(voiced_turns(&levels), [VoicedTurn { start: 0.0, end: 3.5 }]);
    assert!(has_speech(&levels));
}

#[test]
fn windows_hold_four_thousand_samples() {
    let mut windows = WindowLevels::default();
    (0..4000).for_each(|_| windows.push(0.5));
    (0..10).for_each(|_| windows.push(-0.25));
    assert_eq!(windows.finish(), [0.5, 0.25]);
}

#[test]
fn microphone_app_skips_idle_unknown_and_own_processes() {
    let processes = [
        (false, Some("us.zoom.xos")),
        (true, None),
        (true, Some("com.apple.Music")),
        (true, Some("com.google.Chrome.helper")),
        (true, Some("com.tinyspeck.slackmacgap")),
    ];
    let app = |own: &str| microphone_app(&processes, own, |process| process.0, |process| process.1.map(str::to_owned));
    assert_eq!(app(""), Some("com.google.Chrome"));
    assert_eq!(app("com.google.Chrome"), Some("com.tinyspeck.slackmacgap"));
    assert_eq!(app("com.google.Chrom"), Some("com.google.Chrome"));
}

#[test]
fn window_title_prefers_a_hint_then_a_sounding_tab() {
    let chrome = |title| window("com.google.Chrome", "Google Chrome", title);
    let pair = |title: &str| Some(("Google Chrome".to_owned(), title.to_owned()));
    let key = "com.google.Chrome";
    assert_eq!(found(key, vec![window("us.zoom.xos", "Zoom", Some("Zoom Meeting"))]), None);
    assert_eq!(found(key, vec![chrome(None), chrome(Some(""))]), pair(""));
    assert_eq!(found(key, vec![chrome(Some("메일 - Google Chrome"))]), pair(""));
    assert_eq!(found(key, vec![chrome(Some("노래 🔊 - Google Chrome")), chrome(Some("영상 🔊 - Google Chrome"))]), pair("노래"));
    assert_eq!(found(key, vec![chrome(Some("노래 🔊 - Google Chrome")), chrome(Some("Meet - 주간 🔊 - Google Chrome"))]), pair("Meet - 주간"));
}

fn word(text: &str, start: f32, end: f32) -> Word {
    let (text, join) = text.strip_prefix('+').map_or((text, false), |text| (text, true));
    Word { text: text.to_owned(), start, end, join }
}

fn said(words: &[Word]) -> Vec<(f64, f64, String)> {
    lines(words).into_iter().map(|Line { start, end, text }| (start, end, text)).collect()
}

#[test]
fn joined_words_are_written_without_a_space() {
    let words = [word("고유", 0.32, 0.6), word("+벡터", 0.6, 1.0), word("계산", 1.2, 1.6)];
    assert_eq!(said(&words), [(0.32, 1.6, "고유벡터 계산".to_owned())]);
    assert_eq!(said(&[]), []);
    assert_eq!(said(&[word(" ", 0.0, 0.1)]), []);
}

#[test]
fn a_line_ends_with_the_sentence_or_a_long_pause() {
    let words = [word("네.", 0.0, 0.4), word("3.", 0.5, 0.7), word("+5", 0.7, 0.9), word("배입니다", 1.0, 1.5), word("다음", 2.5, 2.9)];
    assert_eq!(lines(&words).iter().map(|line| line.text.as_str()).collect::<Vec<_>>(), ["네.", "3.5 배입니다", "다음"]);

    let japanese = [word("はい。", 0.0, 0.5), word("+そう", 0.6, 0.9), word("+です", 0.9, 1.2)];
    assert_eq!(said(&japanese), [(0.0, 0.5, "はい。".to_owned()), (0.6, 1.2, "そうです".to_owned())]);
}

#[test]
fn hints_are_cut_into_phrases() {
    assert_eq!(phrases("주간회의, 이영희,\nPico W,, v1.2"), ["주간회의", "이영희", "Pico W", "v1.2"]);
    assert_eq!(phrases("선형대수 강의. 고유값."), ["선형대수 강의", "고유값"]);
    assert!(phrases(" , \n").is_empty());
}

#[test]
fn clips_are_pairs_of_seconds() {
    assert_eq!(clips("30:61.5,70:80"), Some(vec![30.0..61.5, 70.0..80.0]));
    for refused in ["", "30", "5:3", "3:3", "-1:2", "a:b", "1:NaN"] {
        assert_eq!(clips(refused), None, "{refused}");
    }
}

#[test]
fn a_clip_takes_only_its_own_samples() {
    let clip = 1.0..2.0;
    assert_eq!(overlap(&clip, 10.0, 0, 8), 8..8);
    assert_eq!(overlap(&clip, 10.0, 8, 8), 2..8);
    assert_eq!(overlap(&clip, 10.0, 16, 8), 0..4);
    assert_eq!(overlap(&clip, 10.0, 24, 8), 0..0);
    assert_eq!(overlap(&(0.0..f64::INFINITY), 10.0, 16, 8), 0..8);
}
