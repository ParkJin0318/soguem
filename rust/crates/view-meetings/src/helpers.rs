use std::borrow::Cow;

use jskit::{num, time};
use shared_base::timer_text;
use shared_protocol::protocol::{RecordingClock, TranscriptLine};
use ui_base::encode_uri_component;
use unicode_normalization::UnicodeNormalization;
use unicode_normalization::char::is_combining_mark;

pub fn player_time_text(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "00:00".to_owned();
    }
    timer_text(num::round(seconds))
}

fn moment(text: &str) -> f64 {
    time::parse(text).map_or(f64::NAN, |ms| ms as f64)
}

pub fn elapsed_seconds(clock: &RecordingClock, now_ms: f64) -> f64 {
    let wall = (now_ms - moment(&clock.started_at)) / 1000.0;
    let pausing = clock.paused_since.as_deref().map_or(0.0, |since| ((now_ms - moment(since)) / 1000.0).max(0.0));
    (wall - clock.paused_seconds.0 - pausing).max(0.0)
}

fn folded(text: &str) -> String {
    text.nfd().filter(|letter| !is_combining_mark(*letter)).collect::<String>().to_lowercase()
}

pub fn filter_transcript<'a>(lines: &'a [TranscriptLine], query: &str) -> Cow<'a, [TranscriptLine]> {
    let trimmed = query.trim_matches([' ', '\t']);
    if trimmed.is_empty() {
        return Cow::Borrowed(lines);
    }
    let needle = folded(trimmed);
    let holds = |text: &str| folded(text).contains(&needle);
    let kept = lines.iter().filter(|line| match line {
        TranscriptLine::Spoken(line) => holds(&line.text) || line.speaker_name.as_deref().is_some_and(holds),
        TranscriptLine::Missing(_) => false,
    });
    Cow::Owned(kept.cloned().collect())
}

pub fn spoken_count(lines: &[TranscriptLine]) -> usize {
    lines.iter().filter(|line| matches!(line, TranscriptLine::Spoken(_))).count()
}

pub fn playing_index(lines: &[TranscriptLine], time: f64) -> Option<i64> {
    lines
        .iter()
        .filter_map(|line| match line {
            TranscriptLine::Spoken(line) if line.seekable && line.start.0 <= time => Some(line.index),
            _ => None,
        })
        .next_back()
}

pub fn jump_index(lines: &[TranscriptLine], seconds: f64) -> Option<i64> {
    playing_index(lines, seconds + 0.5)
}

pub fn file_url(path: &str) -> String {
    let parts: Vec<String> = path.split('/').map(encode_uri_component).collect();
    format!("file://{}", parts.join("/"))
}

pub fn recording_url(path: &str) -> String {
    file_url(path).replacen("file://", "recording://localhost", 1)
}
