use std::time::SystemTime;

pub fn system_track(meeting_id: &str) -> String {
    format!("{meeting_id}-system")
}

pub fn mic_track(meeting_id: &str) -> String {
    format!("{meeting_id}-mic")
}

pub fn compressed_name(track: &str) -> String {
    format!("{track}.m4a")
}

pub fn raw_name(track: &str) -> String {
    format!("{track}.caf")
}

pub fn silence_chunks(gap_seconds: f64, sample_rate: f64) -> impl Iterator<Item = u32> {
    let chunk = sample_rate as u32;
    let mut remaining = (gap_seconds * sample_rate) as u32;
    std::iter::from_fn(move || {
        let count = remaining.min(chunk);
        remaining -= count;
        (count > 0).then_some(count)
    })
}

pub fn converted_capacity(frames: u32, ratio: f64) -> u32 {
    ((f64::from(frames) * ratio).ceil() as u32).saturating_add(1)
}

pub fn mic_start_offset(system: Option<SystemTime>, mic: Option<SystemTime>) -> f64 {
    let (Some(system), Some(mic)) = (system, mic) else { return 0.0 };
    mic.duration_since(system).map_or(0.0, |offset| offset.as_secs_f64())
}
