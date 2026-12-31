use std::collections::HashSet;
use std::rc::Rc;

use jskit::Num;
use jskit::num::round;
use shared_base::{from_iso, last_path_component, local_day_time, minute_second, t, tc};
use shared_protocol::{
    DiarizationStatus, MEETING_TIME_LINK_PREFIX, MeetingChip, MeetingChipRole, MeetingDetail, MeetingFailure, MeetingHeaderRow, MeetingItemRow, MeetingListRow,
    MeetingRetry, MeetingStatus, MeetingSummaryValue, MeetingTranscriptValue, RecordingHealth, RecordingHealthLevel, RecordingPhase, RecordingTrack,
    RecordingTrackState, SpeakerColor, SpeakerEntry, TranscriptLine, TranscriptMissingLine, TranscriptSpokenLine,
};
use soguem_tools::{AppMeeting, AppMeetingDocument, AppMeetingExport, AppMeetingPart, AppMeetingSpeaker, AppMeetingStatus};

use super::recording_health::{RecordingCondition, RecordingHealthState, STALL_SECONDS};
use crate::diarization_setup::DiarizationSetup;
use crate::environment_setup::setup_in_settings;
use crate::meeting::{
    Meeting, TranscriptSegment, can_reprocess, display_name, display_segments, is_seekable, playback_path, reprocesses_summary_only, speaker_labels,
};
use crate::meeting_document::MeetingDocument;
use crate::meeting_list::{MeetingList, MeetingRow, summary_preview};
use crate::transcript_coverage::{coverage_note, gap_label, missing_ratio};

fn status_chip(status: MeetingStatus) -> MeetingChip {
    let (label, role) = match status {
        MeetingStatus::Scheduled => (t!("Scheduled"), MeetingChipRole::Neutral),
        MeetingStatus::Recording => (tc!("meetings", "Recording"), MeetingChipRole::Accent),
        MeetingStatus::Transcribing | MeetingStatus::Summarizing => (t!("Processing"), MeetingChipRole::Blue),
        MeetingStatus::Done => (t!("Done"), MeetingChipRole::Green),
        MeetingStatus::Failed => (t!("Failed"), MeetingChipRole::Red),
    };
    MeetingChip { label, role }
}

const IDENTITY_PALETTE: &[SpeakerColor] = &[SpeakerColor::Blue, SpeakerColor::Green, SpeakerColor::Orange, SpeakerColor::Purple, SpeakerColor::Red];

fn speaker_color(label: &str) -> SpeakerColor {
    let hash = label.chars().fold(0u32, |hash, scalar| (hash * 31 + scalar as u32) & 0xffff);
    IDENTITY_PALETTE[hash as usize % IDENTITY_PALETTE.len()]
}

fn day_time(iso: &str) -> String {
    local_day_time(from_iso(iso).unwrap_or_default())
}

pub fn row_model(meeting: &Meeting, rev: i64) -> MeetingItemRow {
    let mut parts = vec![day_time(&meeting.scheduled_at)];
    parts.extend(MeetingDocument::duration_text(meeting));
    let speakers = meeting.segments.iter().filter_map(|segment| segment.speaker.as_deref()).collect::<HashSet<_>>().len();
    if speakers > 0 {
        parts.push(t!("{speakers, plural, one {# speaker} other {# speakers}}", speakers = speakers));
    }
    MeetingItemRow {
        id: meeting.id.clone(),
        title: meeting.title.clone(),
        status: meeting.status,
        chip: status_chip(meeting.status),
        shows_chip: meeting.status != MeetingStatus::Done,
        meta_text: parts.join(" · "),
        preview: summary_preview(meeting),
        r#match: None,
        loss_label: loss_label(meeting),
        rev,
    }
}

pub const LOSS_LABEL_RATIO: f64 = 0.1;

fn loss_label(meeting: &Meeting) -> Option<String> {
    let ratio = missing_ratio(meeting.coverage.as_ref()?);
    (ratio >= LOSS_LABEL_RATIO).then(|| t!("{ratio}% of transcript missing", ratio = round(ratio * 100.0)))
}

fn normalize_retry() -> MeetingRetry {
    MeetingRetry {
        label: t!("Even out volume and transcribe again"),
        help: t!("Transcribes again from a copy with the volume evened out, to bring up quiet voices. Playback and storage keep the original."),
    }
}

pub fn list_rows(meetings: &[Rc<Meeting>], model: impl Fn(&Rc<Meeting>) -> MeetingItemRow, now: Option<i64>) -> Vec<MeetingListRow> {
    let mut saw_header = false;
    MeetingList::rows(meetings, now)
        .into_iter()
        .map(|row| match &row {
            MeetingRow::Header { title } => {
                let is_first = !std::mem::replace(&mut saw_header, true);
                MeetingListRow::Header(MeetingHeaderRow { id: MeetingList::row_id(&row), title: title.clone(), is_first })
            }
            MeetingRow::Meeting { meeting } => MeetingListRow::Meeting(model(meeting)),
        })
        .collect()
}

fn has_content(meeting: &Meeting) -> bool {
    !meeting.summary.is_empty() || !meeting.transcript.is_empty() || !meeting.segments.is_empty()
}

fn status_guidance(meeting: &Meeting) -> Option<String> {
    match meeting.status {
        MeetingStatus::Scheduled => Some(t!("This meeting was never recorded. If you don't need it, remove it with the Delete button above.")),
        MeetingStatus::Transcribing if has_content(meeting) => {
            Some(t!("This is the previous transcript. A new transcript is being made and will replace it when done."))
        }
        MeetingStatus::Transcribing => Some(t!("Transcribing. The summary and transcript appear when it's done.")),
        MeetingStatus::Summarizing => Some(t!("Writing the summary.")),
        MeetingStatus::Recording | MeetingStatus::Done | MeetingStatus::Failed => None,
    }
}

fn time_text(segment: &TranscriptSegment) -> String {
    if is_seekable(segment) { minute_second(segment.start) } else { "--:--".to_owned() }
}

fn transcript_lines(meeting: &Meeting) -> Vec<TranscriptLine> {
    let gaps = meeting.coverage.as_ref().map(|coverage| coverage.gaps.as_slice()).unwrap_or_default();
    let mut missing = gaps
        .iter()
        .enumerate()
        .map(|(offset, gap)| (gap.start, TranscriptMissingLine { index: -(offset as i64 + 1), start: gap.start.into(), label: gap_label(gap) }))
        .peekable();
    let mut lines = Vec::new();
    for (index, segment) in display_segments(meeting).iter().enumerate() {
        while let Some((_, line)) = missing.next_if(|(start, _)| *start <= segment.start) {
            lines.push(TranscriptLine::Missing(line));
        }
        let speaker = segment.speaker.as_ref();
        lines.push(TranscriptLine::Spoken(TranscriptSpokenLine {
            index: index as i64,
            time: time_text(segment),
            start: segment.start.into(),
            seekable: is_seekable(segment),
            speaker: speaker.cloned(),
            speaker_name: speaker.map(|label| display_name(meeting, label)),
            color: speaker.map(|label| speaker_color(label)),
            text: segment.text.clone(),
        }));
    }
    lines.extend(missing.map(|(_, line)| TranscriptLine::Missing(line)));
    lines
}

fn speaker_entries(meeting: &Meeting, labels: &[String]) -> Vec<SpeakerEntry> {
    labels
        .iter()
        .map(|label| SpeakerEntry {
            label: label.clone(),
            color: speaker_color(label),
            name: meeting.speaker_names.get(label).cloned().unwrap_or_default(),
            placeholder: t!("Attendee name"),
        })
        .collect()
}

fn summary_document(meeting: &Meeting) -> MeetingSummaryValue {
    MeetingSummaryValue { markdown: (!meeting.summary.is_empty()).then(|| link_timecodes(&meeting.summary)) }
}

fn link_timecodes(markdown: &str) -> String {
    let own = format!("]({}:", MeetingDocument::TIME_LINK_SCHEME);
    MeetingDocument::link_timecodes(markdown).replace(&own, &format!("]({MEETING_TIME_LINK_PREFIX}"))
}

fn failure_retry(meeting: &Meeting) -> Option<MeetingRetry> {
    if !can_reprocess(meeting) {
        return None;
    }
    let (label, help) = if reprocesses_summary_only(meeting) {
        (t!("Summarize again"), t!("Keeps the transcript and writes only the summary again."))
    } else {
        (t!("Process again"), t!("Processes again from transcription, using the remaining recording files."))
    };
    Some(MeetingRetry { label, help })
}

pub fn meeting_detail(meeting: &Meeting) -> MeetingDetail {
    let mut parts = vec![day_time(meeting.started_at.as_ref().unwrap_or(&meeting.scheduled_at))];
    parts.extend(MeetingDocument::duration_text(meeting));
    let labels = speaker_labels(meeting);
    if !labels.is_empty() {
        parts.push(labels.iter().map(|label| display_name(meeting, label)).collect::<Vec<_>>().join(", "));
    }
    if let Some(imported_from) = &meeting.imported_from {
        parts.push(t!("Imported from {importedFrom}", importedFrom = last_path_component(imported_from)));
    }

    let reprocessable = can_reprocess(meeting);
    MeetingDetail {
        id: meeting.id.clone(),
        title: meeting.title.clone(),
        status: meeting.status,
        chip: status_chip(meeting.status),
        meta_text: parts.join(" · "),
        guidance: status_guidance(meeting),
        failure: meeting.failure_reason.clone().map(|reason| MeetingFailure { reason, retry: failure_retry(meeting) }),
        has_content: has_content(meeting),
        can_reprocess: reprocessable,
        normalize_retry: reprocessable.then(normalize_retry),
        has_summary: !meeting.summary.is_empty(),
        has_transcript: !MeetingDocument::transcript_text(meeting).is_empty(),
        summary: summary_document(meeting),
        transcript: MeetingTranscriptValue {
            lines: transcript_lines(meeting),
            diarization_note: meeting.diarization_note.as_ref().map(|note| t!("Speaker diarization skipped: {diarizationNote}", diarizationNote = note)),
            coverage_note: meeting.coverage.as_ref().and_then(coverage_note),
            speakers: speaker_entries(meeting, &labels),
        },
        audio_path: playback_path(meeting, None),
    }
}

pub fn diarization_status(setup: &DiarizationSetup) -> DiarizationStatus {
    DiarizationStatus {
        is_ready: setup.is_ready,
        status: if setup.is_ready { tc!("meetings", "Ready") } else { t!("Not installed") },
        detail: (!setup.is_ready).then(setup_in_settings),
        help: t!(
            "When installed, multiple people on the other side are told apart, and in-person meetings are split by speaker too. Without it, everyone on the other side of an online call is treated as one person and in-person meetings aren't split by speaker."
        ),
    }
}

fn track(name: String, state: RecordingTrackState) -> RecordingTrack {
    let label = match state {
        RecordingTrackState::Active => t!("Sound coming in"),
        RecordingTrackState::Quiet => t!("Quiet"),
        RecordingTrackState::Lost => t!("Lost"),
    };
    RecordingTrack { name, state, label }
}

fn heard(active: bool) -> RecordingTrackState {
    if active { RecordingTrackState::Active } else { RecordingTrackState::Quiet }
}

fn fine(label: String, brief: Option<String>, tracks: Vec<RecordingTrack>) -> RecordingHealth {
    RecordingHealth { level: RecordingHealthLevel::Ok, label, brief, detail: None, retry_mic: None, tracks }
}

fn broken(label: String, detail: String, retry_mic: Option<bool>, tracks: Vec<RecordingTrack>) -> RecordingHealth {
    RecordingHealth { level: RecordingHealthLevel::Error, label, brief: None, detail: Some(detail), retry_mic, tracks }
}

pub fn recording_health(phase: RecordingPhase, state: Option<RecordingHealthState>) -> Option<RecordingHealth> {
    match phase {
        RecordingPhase::Idle => return None,
        RecordingPhase::Starting => return Some(fine(t!("Getting ready to record"), Some(t!("Preparing")), Vec::new())),
        RecordingPhase::Finishing => return Some(fine(t!("Finishing the recording"), Some(t!("Finishing")), Vec::new())),
        RecordingPhase::Paused | RecordingPhase::Recording => {}
    }
    let tracks = |mic: RecordingTrackState| {
        let system = state.and_then(|state| state.system_active).map(|active| track(t!("Other side"), heard(active)));
        std::iter::once(track(t!("Mic"), mic)).chain(system).collect()
    };
    Some(match state.map(|state| state.condition) {
        Some(RecordingCondition::Interrupted) => broken(
            t!("Recording stopped"),
            t!("The recorder quit unexpectedly. Click [Stop recording] to close this meeting, then start again."),
            None,
            Vec::new(),
        ),
        Some(RecordingCondition::MicLost) => broken(
            t!("Mic input lost"),
            t!(
                "Nothing has come from the mic for over {STALL_SECONDS} seconds. The input device may have changed or disconnected. The app may be trying to turn the mic back on. If this continues, stop the recording and start again.",
                STALL_SECONDS = STALL_SECONDS
            ),
            None,
            tracks(RecordingTrackState::Lost),
        ),
        Some(RecordingCondition::MicGaveUp) => broken(
            t!("Gave up on mic recording"),
            t!(
                "The mic wouldn't turn back on after several tries, so mic audio isn't being recorded. Check your input device, then click [Try again] on the meeting screen."
            ),
            Some(true),
            tracks(RecordingTrackState::Lost),
        ),
        _ if phase == RecordingPhase::Paused => fine(t!("Paused"), Some(tc!("meetings", "Paused")), Vec::new()),
        None => fine(tc!("meetings-2", "Recording"), None, Vec::new()),
        Some(RecordingCondition::Ok) => fine(t!("Recording normally"), None, tracks(heard(state.is_some_and(|state| state.mic_active)))),
    })
}

fn app_status(status: MeetingStatus) -> AppMeetingStatus {
    match status {
        MeetingStatus::Scheduled => AppMeetingStatus::Scheduled,
        MeetingStatus::Recording => AppMeetingStatus::Recording,
        MeetingStatus::Transcribing => AppMeetingStatus::Transcribing,
        MeetingStatus::Summarizing => AppMeetingStatus::Summarizing,
        MeetingStatus::Done => AppMeetingStatus::Done,
        MeetingStatus::Failed => AppMeetingStatus::Failed,
    }
}

pub fn app_meeting(meeting: &Meeting) -> AppMeeting {
    AppMeeting {
        id: meeting.id.clone(),
        title: meeting.title.clone(),
        status: app_status(meeting.status),
        scheduled_at: meeting.scheduled_at.clone(),
        started_at: meeting.started_at.clone(),
        ended_at: meeting.ended_at.clone(),
        duration_seconds: MeetingDocument::duration_seconds(meeting).map(Num::from),
        has_summary: !meeting.summary.is_empty(),
        has_transcript: !meeting.segments.is_empty() || !meeting.transcript.is_empty(),
    }
}

pub fn app_meeting_document(meeting: &Meeting, part: AppMeetingPart) -> AppMeetingDocument {
    let text = match part {
        AppMeetingPart::Summary => meeting.summary.clone(),
        AppMeetingPart::Transcript => MeetingDocument::transcript_text(meeting),
        AppMeetingPart::All => {
            let sections = [("요약", meeting.summary.clone()), ("전사", MeetingDocument::transcript_text(meeting))];
            let written = sections.iter().filter(|(_, body)| !body.is_empty()).map(|(heading, body)| format!("## {heading}\n\n{body}"));
            written.collect::<Vec<_>>().join("\n\n")
        }
    };
    let named = |label: String| {
        let name = meeting.speaker_names.get(&label).filter(|name| !name.is_empty()).cloned();
        AppMeetingSpeaker { label, name }
    };
    AppMeetingDocument { meeting: app_meeting(meeting), speakers: speaker_labels(meeting).into_iter().map(named).collect(), text }
}

pub fn app_meeting_export(meeting: &Meeting) -> AppMeetingExport {
    AppMeetingExport { meeting: app_meeting(meeting), file_name: MeetingDocument::file_name(meeting), markdown: MeetingDocument::markdown(meeting) }
}
