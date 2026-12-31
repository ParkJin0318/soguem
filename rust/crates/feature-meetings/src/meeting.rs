use std::borrow::Cow;
use std::cmp::Ordering;
use std::sync::LazyLock;

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};
use server_data::sys;
use shared_base::{
    ISODate, characters, iso_date, minute_second, new_id, now, rounded, split_lines, strict_double, swift_compare, trim_whitespaces,
    trim_whitespaces_and_newlines,
};
use shared_protocol::{MEETING_STATUSES, MeetingStatus};
use zodlite::{Schema, array, enumeration, number, object, record, shape, string};

use crate::ports::RecordedAudio;
use crate::transcript_coverage::{TranscriptCoverage, TranscriptGap, gap_duration, transcript_coverage_schema};
use crate::url_paths::{appending_path_extension, deleting_path_extension};

const LEGACY_SUMMARY_FAILURE_PREFIX: &str = "요약 실패";

pub fn meeting_origin_schema() -> Schema {
    object(shape! {"appName": string(), "bundleID": string(), "windowTitle": string()})
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingOrigin {
    pub app_name: String,
    #[serde(rename = "bundleID")]
    pub bundle_id: String,
    pub window_title: String,
}

pub fn transcript_segment_schema() -> Schema {
    object(shape! {"speaker": string().optional(), "start": number(), "end": number(), "text": string()})
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSegment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    pub start: f64,
    pub end: f64,
    pub text: String,
}

jskit::string_enum! {
    pub enum MeetingFailedStep { Summary = "summary" }
}

pub fn meeting_schema() -> Schema {
    static SCHEMA: LazyLock<Schema> = LazyLock::new(|| {
        object(shape! {
            "id": string(),
            "title": string(),
            "scheduledAt": iso_date(),
            "startedAt": iso_date().optional(),
            "endedAt": iso_date().optional(),
            "pausedSeconds": number().default(0),
            "status": enumeration(MEETING_STATUSES),
            "systemAudioPath": string().optional(),
            "micAudioPath": string().optional(),
            "mixedAudioPath": string().optional(),
            "segments": array(transcript_segment_schema()).default(serde_json::json!([])),
            "speakerNames": record(string()).default(serde_json::json!({})),
            "diarizationNote": string().optional(),
            "coverage": transcript_coverage_schema().optional(),
            "origin": meeting_origin_schema().optional(),
            "transcript": string().default(""),
            "summary": string().default(""),
            "failureReason": string().optional(),
            "failedStep": enumeration(MeetingFailedStep::ALL).optional(),
            "importedFrom": string().optional(),
        })
    });
    SCHEMA.clone()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meeting {
    pub id: String,
    pub title: String,
    pub scheduled_at: ISODate,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<ISODate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<ISODate>,
    #[serde(default)]
    pub paused_seconds: f64,
    pub status: MeetingStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_audio_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mic_audio_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixed_audio_path: Option<String>,
    #[serde(default)]
    pub segments: Vec<TranscriptSegment>,
    #[serde(default)]
    pub speaker_names: IndexMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diarization_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<TranscriptCoverage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<MeetingOrigin>,
    #[serde(default)]
    pub transcript: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed_step: Option<MeetingFailedStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imported_from: Option<String>,
}

pub fn new_meeting(title: impl Into<String>) -> Meeting {
    Meeting {
        id: new_id(),
        title: title.into(),
        scheduled_at: now(),
        started_at: None,
        ended_at: None,
        paused_seconds: 0.0,
        status: MeetingStatus::Scheduled,
        system_audio_path: None,
        mic_audio_path: None,
        mixed_audio_path: None,
        segments: Vec::new(),
        speaker_names: IndexMap::new(),
        diarization_note: None,
        coverage: None,
        origin: None,
        transcript: String::new(),
        summary: String::new(),
        failure_reason: None,
        failed_step: None,
        imported_from: None,
    }
}

pub fn mixed_path_beside(system_audio_path: &str) -> String {
    appending_path_extension(&deleting_path_extension(system_audio_path), "mixed.m4a")
}

pub fn playback_path(meeting: &Meeting, existing_file: Option<&dyn Fn(&str) -> bool>) -> Option<String> {
    let beside = meeting.system_audio_path.as_deref().map(mixed_path_beside);
    [meeting.mixed_audio_path.as_deref(), beside.as_deref(), meeting.mic_audio_path.as_deref(), meeting.system_audio_path.as_deref()]
        .into_iter()
        .flatten()
        .find(|path| existing_file.map_or_else(|| sys::exists(path), |exists| exists(path)))
        .map(str::to_owned)
}

pub fn can_reprocess(meeting: &Meeting) -> bool {
    matches!(meeting.status, MeetingStatus::Failed | MeetingStatus::Done)
        && [&meeting.system_audio_path, &meeting.mic_audio_path].into_iter().flatten().any(|path| sys::exists(path))
}

pub fn reprocesses_summary_only(meeting: &Meeting) -> bool {
    meeting.status == MeetingStatus::Done
        || meeting.failed_step == Some(MeetingFailedStep::Summary)
        || meeting.failure_reason.as_ref().is_some_and(|reason| reason.starts_with(LEGACY_SUMMARY_FAILURE_PREFIX))
}

pub fn display_name(meeting: &Meeting, label: &str) -> String {
    TranscriptMerger::resolve(label, &meeting.speaker_names)
}

pub fn display_segments(meeting: &Meeting) -> Cow<'_, [TranscriptSegment]> {
    if meeting.segments.is_empty() { Cow::Owned(parse_legacy(&meeting.transcript)) } else { Cow::Borrowed(&meeting.segments) }
}

pub fn speaker_labels(meeting: &Meeting) -> Vec<String> {
    let segments = display_segments(meeting);
    let labels: IndexSet<&String> = segments.iter().filter_map(|segment| segment.speaker.as_ref()).collect();
    labels.into_iter().cloned().collect()
}

pub fn transcription_hint(meeting: &Meeting) -> String {
    let mut parts = Vec::new();
    let title = trim_whitespaces_and_newlines(&meeting.title);
    if !title.is_empty() {
        parts.push(title.to_owned());
    }
    let mut names: Vec<&str> = meeting.speaker_names.values().map(|name| trim_whitespaces_and_newlines(name)).filter(|name| !name.is_empty()).collect();
    names.sort_by(|left, right| swift_compare(left, right));
    parts.extend(names.into_iter().map(str::to_owned));
    parts.join(", ")
}

pub fn recorded_audio(audio: RecordedAudio) -> RecordedAudio {
    RecordedAudio { mic_start_offset: audio.mic_start_offset.max(0.0), ..audio }
}

pub struct SegmentLabel;

impl SegmentLabel {
    pub const ME: &'static str = "나";
    pub const OTHER_SINGLE: &'static str = "상대";
    const UNKNOWN: &'static str = "화자";

    pub fn other(index: i64) -> String {
        format!("{}{index}", Self::OTHER_SINGLE)
    }

    pub fn unknown(index: i64) -> String {
        format!("{}{index}", Self::UNKNOWN)
    }
}

fn is_numbered_speaker(label: &str) -> bool {
    [SegmentLabel::OTHER_SINGLE, SegmentLabel::UNKNOWN]
        .iter()
        .filter_map(|prefix| label.strip_prefix(prefix))
        .any(|digits| !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()))
}

pub fn names_surviving_retranscription(names: &IndexMap<String, String>) -> IndexMap<String, String> {
    names.iter().filter(|(label, _)| !is_numbered_speaker(label)).map(|(label, name)| (label.clone(), name.clone())).collect()
}

pub fn parse_legacy(plain_text: &str) -> Vec<TranscriptSegment> {
    split_lines(plain_text, false).into_iter().filter(|line| !trim_whitespaces(line).is_empty()).map(parse_legacy_line).collect()
}

fn parse_legacy_line(line: &str) -> TranscriptSegment {
    let unparsed = || TranscriptSegment { speaker: None, start: -1.0, end: -1.0, text: line.to_owned() };
    let Some((stamp, rest)) = line.strip_prefix('[').and_then(|rest| rest.split_once(']')) else { return unparsed() };
    let numbers: Option<Vec<f64>> = stamp.split(':').filter(|part| !part.is_empty()).map(strict_double).collect();
    let Some(numbers) = numbers.filter(|numbers| !numbers.is_empty()) else { return unparsed() };
    let start = numbers.into_iter().fold(0.0, |total, value| total * 60.0 + value);
    let body = trim_whitespaces(rest);
    if let Some((candidate, said)) = body.split_once(':') {
        let candidate = trim_whitespaces(candidate);
        if !candidate.is_empty() && characters(candidate).len() <= 24 && !candidate.contains(' ') {
            return TranscriptSegment { speaker: Some(candidate.to_owned()), start, end: start, text: trim_whitespaces(said).to_owned() };
        }
    }
    TranscriptSegment { speaker: None, start, end: start, text: body.to_owned() }
}

pub fn is_seekable(segment: &TranscriptSegment) -> bool {
    segment.start >= 0.0
}

pub struct TranscriptMerger;

impl TranscriptMerger {
    pub fn merge(transcript: &[TranscriptSegment], diarization: &[TranscriptSegment]) -> Vec<TranscriptSegment> {
        transcript
            .iter()
            .map(|segment| {
                let mut merged = segment.clone();
                let mut best_overlap = 0.0;
                for turn in diarization {
                    let overlap = segment.end.min(turn.end) - segment.start.max(turn.start);
                    if overlap > best_overlap && turn.speaker.is_some() {
                        best_overlap = overlap;
                        merged.speaker.clone_from(&turn.speaker);
                    }
                }
                merged
            })
            .collect()
    }

    pub fn plain_text(segments: &[TranscriptSegment], names: &IndexMap<String, String>, gaps: &[TranscriptGap]) -> String {
        let spoken = segments.iter().map(|segment| (segment.start, 0, line(segment, names)));
        let missing = gaps.iter().map(|gap| (gap.start, 1, format!("[{}] ⟨전사 없음 · {}초⟩", minute_second(gap.start), rounded(gap_duration(gap)).trunc())));
        let mut rows: Vec<(f64, u8, String)> = spoken.chain(missing).collect();
        rows.sort_by(|left, right| left.0.partial_cmp(&right.0).unwrap_or(Ordering::Equal).then(left.1.cmp(&right.1)));
        rows.into_iter().map(|row| row.2).collect::<Vec<_>>().join("\n")
    }

    pub fn resolve(label: &str, names: &IndexMap<String, String>) -> String {
        names.get(label).map(|name| trim_whitespaces_and_newlines(name)).filter(|name| !name.is_empty()).unwrap_or(label).to_owned()
    }
}

fn line(segment: &TranscriptSegment, names: &IndexMap<String, String>) -> String {
    let time = minute_second(segment.start);
    match &segment.speaker {
        None => format!("[{time}] {}", segment.text),
        Some(speaker) => format!("[{time}] {}: {}", TranscriptMerger::resolve(speaker, names), segment.text),
    }
}
