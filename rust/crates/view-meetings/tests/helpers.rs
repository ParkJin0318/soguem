use std::borrow::Cow;

use jskit::{json, time};
use serde::{Deserialize, de::DeserializeOwned};
use shared_protocol::protocol::{RecordingClock, TranscriptLine, TranscriptMissingLine, TranscriptSpokenLine};
use view_meetings::{elapsed_seconds, file_url, filter_transcript, jump_index, player_time_text, playing_index, recording_url, spoken_count};

fn spoken(index: i64, start: f64, text: &str, speaker_name: Option<&str>) -> TranscriptLine {
    TranscriptLine::Spoken(TranscriptSpokenLine {
        index,
        start: start.into(),
        seekable: start >= 0.0,
        text: text.to_owned(),
        speaker: speaker_name.map(str::to_owned),
        speaker_name: speaker_name.map(str::to_owned),
        ..Default::default()
    })
}

fn missing(index: i64, start: f64) -> TranscriptLine {
    TranscriptLine::Missing(TranscriptMissingLine { index, start: start.into(), label: "빈 구간".to_owned() })
}

fn lines() -> Vec<TranscriptLine> {
    vec![
        spoken(0, 0.0, "위젯 범위를 정합시다", Some("진행자")),
        missing(-1, 5.0),
        spoken(1, 60.0, "Widget 일정은 다음 주", Some("상대")),
        spoken(2, -1.0, "형식 미상 줄", None),
    ]
}

fn indexes(lines: &[TranscriptLine]) -> Vec<i64> {
    lines
        .iter()
        .map(|line| match line {
            TranscriptLine::Spoken(line) => line.index,
            TranscriptLine::Missing(line) => line.index,
        })
        .collect()
}

fn clock(paused_seconds: f64, paused_since: Option<&str>) -> RecordingClock {
    RecordingClock {
        meeting_id: "m".to_owned(),
        title: "t".to_owned(),
        started_at: "2026-10-01T00:00:00Z".to_owned(),
        paused_seconds: paused_seconds.into(),
        paused_since: paused_since.map(str::to_owned),
    }
}

fn at(iso: &str) -> f64 {
    time::parse(iso).unwrap() as f64
}

#[test]
fn 재생_막대는_반올림한다() {
    assert_eq!(player_time_text(59.6), "01:00");
    assert_eq!(player_time_text(f64::NAN), "00:00");
}

#[test]
fn 끝난_일시_중지_구간을_뺀다() {
    assert_eq!(elapsed_seconds(&clock(30.0, None), at("2026-10-01T00:02:00Z")), 90.0);
}

#[test]
fn 멈춰_있는_동안에는_숫자가_선다() {
    let clock = clock(30.0, Some("2026-10-01T00:02:00.000Z"));
    assert_eq!(elapsed_seconds(&clock, at("2026-10-01T00:02:00Z")), 90.0);
    assert_eq!(elapsed_seconds(&clock, at("2026-10-01T00:05:00Z")), 90.0);
}

#[test]
fn 시계가_어긋나도_음수가_되지_않는다() {
    assert_eq!(elapsed_seconds(&clock(0.0, None), at("2026-09-30T23:59:00Z")), 0.0);
}

#[test]
fn 검색어가_비면_빠진_구간까지_그대로() {
    let lines = lines();
    let Cow::Borrowed(same) = filter_transcript(&lines, "  ") else { panic!("새 목록을 만들었다") };
    assert!(std::ptr::eq(same, lines.as_slice()));
    assert_eq!(spoken_count(&lines), 3);
}

#[test]
fn 본문_화자_이름에서_찾고_빠진_구간은_뺀다_대소문자를_가리지_않는다() {
    let lines = lines();
    assert_eq!(indexes(&filter_transcript(&lines, "위젯")), [0]);
    assert_eq!(indexes(&filter_transcript(&lines, "widget")), [1]);
    assert_eq!(indexes(&filter_transcript(&lines, "상대")), [1]);
    assert!(filter_transcript(&lines, "없는말").is_empty());
}

#[test]
fn 재생_위치의_줄_시각을_모르는_줄은_건너뛴다() {
    let lines = lines();
    assert_eq!(playing_index(&lines, 0.0), Some(0));
    assert_eq!(playing_index(&lines, 59.9), Some(0));
    assert_eq!(playing_index(&lines, 300.0), Some(1));
    assert_eq!(playing_index(&[spoken(0, 10.0, "늦게 시작", None)], 3.0), None);
}

#[test]
fn 타임코드_링크는_0점5초_여유를_둔다() {
    let lines = lines();
    assert_eq!(jump_index(&lines, 59.6), Some(1));
    assert_eq!(jump_index(&lines, 59.4), Some(0));
}

#[test]
fn 공백_한글_샵_을_주소에_맞게_싼다() {
    assert_eq!(file_url("/Users/a/Application Support/녹음 #1.m4a"), "file:///Users/a/Application%20Support/%EB%85%B9%EC%9D%8C%20%231.m4a");
}

#[test]
fn 녹음은_셸이_읽어_주는_주소로_튼다() {
    assert_eq!(recording_url("/Users/a/녹음 #1.m4a"), "recording://localhost/Users/a/%EB%85%B9%EC%9D%8C%20%231.m4a");
}

#[derive(Deserialize)]
struct Script {
    lines: Vec<TranscriptLine>,
    spoken: usize,
    found: Vec<Vec<i64>>,
    playing: Vec<Option<i64>>,
    jump: Vec<Option<i64>>,
}

fn golden<T: DeserializeOwned>(name: &str) -> T {
    T::deserialize(&json::parse(include_str!("golden/logic.json")).unwrap()[name]).unwrap()
}

#[test]
fn 전사에서_찾은_줄과_재생_중인_줄이_원본과_같다() {
    let queries: Vec<String> = golden("queries");
    let times: Vec<f64> = golden("times");
    for script in golden::<Vec<Script>>("transcripts") {
        let lines = &script.lines;
        assert_eq!(spoken_count(lines), script.spoken);
        for (query, found) in queries.iter().zip(&script.found) {
            assert_eq!(&indexes(&filter_transcript(lines, query)), found, "{query:?}");
        }
        assert_eq!(times.iter().map(|time| playing_index(lines, *time)).collect::<Vec<_>>(), script.playing);
        assert_eq!(times.iter().map(|time| jump_index(lines, *time)).collect::<Vec<_>>(), script.jump);
    }
}

#[test]
fn 재생_시각과_지난_시간과_파일_주소가_원본과_같다() {
    for (seconds, text) in golden::<Vec<(f64, String)>>("players") {
        assert_eq!(player_time_text(seconds), text, "{seconds}");
    }
    assert_eq!([f64::NAN, f64::INFINITY, f64::NEG_INFINITY].map(player_time_text).to_vec(), golden::<Vec<String>>("unread"));
    let now: f64 = golden("now");
    for (clock, seconds) in golden::<Vec<(RecordingClock, f64)>>("elapsed") {
        assert_eq!(elapsed_seconds(&clock, now), seconds, "{clock:?}");
    }
    for (path, url) in golden::<Vec<(String, String)>>("files") {
        assert_eq!(file_url(&path), url);
    }
}
