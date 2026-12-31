#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RecordingPause {
    pub accumulated: f64,
    pub since: Option<i64>,
}

pub fn new_recording_pause() -> RecordingPause {
    RecordingPause::default()
}

pub fn is_paused(pause: &RecordingPause) -> bool {
    pause.since.is_some()
}

pub fn pause_at(pause: &mut RecordingPause, now: i64) {
    pause.since.get_or_insert(now);
}

pub fn resume_at(pause: &mut RecordingPause, now: i64) {
    if let Some(since) = pause.since.take() {
        pause.accumulated += seconds_between(since, now).max(0.0);
    }
}

pub fn pause_total(pause: &RecordingPause, now: i64) -> f64 {
    pause.accumulated + pause.since.map_or(0.0, |since| seconds_between(since, now).max(0.0))
}

pub(crate) fn seconds_between(from: i64, to: i64) -> f64 {
    (to - from) as f64 / 1000.0
}
