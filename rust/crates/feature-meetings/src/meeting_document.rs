use jskit::re;
use jskit::regex::RegexExt;
use shared_base::{from_iso, local_day_stamp, local_minute_stamp, nfc, strict_int, t};

use crate::meeting::{Meeting, TranscriptMerger, display_name, display_segments, speaker_labels};
use crate::transcript_coverage::{coverage_note, gap_label};

pub struct MeetingDocument;

impl MeetingDocument {
    pub const TIME_LINK_SCHEME: &'static str = "meeting-time";

    pub fn transcript_text(meeting: &Meeting) -> String {
        TranscriptMerger::plain_text(&display_segments(meeting), &meeting.speaker_names, &[])
    }

    pub fn markdown(meeting: &Meeting) -> String {
        let mut lines = vec![format!("# {}", meeting.title), String::new()];
        lines.push(t!("- Date: {meeting}", meeting = local_minute_stamp(Self::start_of(meeting))));
        if let Some(duration) = Self::duration_text(meeting) {
            lines.push(t!("- Length: {duration}", duration = duration));
        }
        let speakers: Vec<String> = speaker_labels(meeting).iter().map(|label| display_name(meeting, label)).collect();
        if !speakers.is_empty() {
            lines.push(t!("- Speakers: {speakers}", speakers = speakers.join(", ")));
        }
        if let Some(note) = &meeting.diarization_note {
            lines.push(t!("- Speaker diarization: {diarizationNote}", diarizationNote = note));
        }
        if let Some(coverage) = &meeting.coverage
            && let Some(note) = coverage_note(coverage)
        {
            lines.push(t!("- Missing transcript: {note}", note = note));
            lines.extend(coverage.gaps.iter().map(|gap| format!("  - {}", gap_label(gap))));
        }
        lines.push(String::new());

        if !meeting.summary.is_empty() {
            lines.extend([t!("## Summary"), String::new(), meeting.summary.clone(), String::new()]);
        }
        let transcript = Self::transcript_text(meeting);
        if !transcript.is_empty() {
            lines.extend([t!("## Transcript"), String::new(), transcript, String::new()]);
        }
        lines.join("\n")
    }

    pub fn slug(meeting: &Meeting) -> String {
        let date = local_day_stamp(Self::start_of(meeting));
        let title = nfc(&meeting.title);
        let words = re!(r"[^\p{L}\p{M}\p{N}\p{Zs}\t]").replace_all(&title, " ");
        let words: Vec<&str> = words.split(' ').filter(|part| !part.is_empty()).collect();
        if words.is_empty() { date } else { format!("{date}-{}", words.join("-")) }
    }

    pub fn file_name(meeting: &Meeting) -> String {
        format!("{}.md", Self::slug(meeting))
    }

    pub fn link_timecodes(text: &str) -> String {
        re!(r"\[((?:[0-9]{1,2}:)?[0-9]{1,2}:[0-9]{2})\](?!\()").replace_with(text, |found| {
            let label = &found[1];
            match parse_timecode(label) {
                Some(seconds) => format!("[{label}]({}:{seconds})", Self::TIME_LINK_SCHEME),
                None => found[0].to_owned(),
            }
        })
    }

    pub fn duration_seconds(meeting: &Meeting) -> Option<i64> {
        let started = from_iso(meeting.started_at.as_deref()?)?;
        let ended = from_iso(meeting.ended_at.as_deref()?)?;
        let elapsed = (ended - started) as f64 / 1000.0;
        Some((elapsed - meeting.paused_seconds).max(0.0).trunc() as i64)
    }

    pub fn duration_text(meeting: &Meeting) -> Option<String> {
        let minutes = Self::duration_seconds(meeting)? / 60;
        Some(if minutes >= 60 {
            t!("{minutes} hr {minutes2} min", minutes = minutes / 60, minutes2 = minutes % 60)
        } else {
            t!("{minutes} min", minutes = minutes)
        })
    }

    pub fn start_of(meeting: &Meeting) -> i64 {
        from_iso(meeting.started_at.as_ref().unwrap_or(&meeting.scheduled_at)).unwrap_or(0)
    }
}

fn parse_timecode(text: &str) -> Option<i64> {
    let numbers: Vec<i64> = text.split(':').filter(|part| !part.is_empty()).map(strict_int).collect::<Option<_>>()?;
    match numbers[..] {
        [minutes, seconds] => Some(minutes * 60 + seconds),
        [hours, minutes, seconds] => Some(hours * 3600 + minutes * 60 + seconds),
        _ => None,
    }
}
