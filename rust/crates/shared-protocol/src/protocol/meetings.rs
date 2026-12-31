use jskit::Num;
use serde::{Deserialize, Serialize};

use super::knowledge::KnowledgeTextPart;
pub use crate::models::MeetingStatus;

pub const MEETING_TIME_LINK_PREFIX: &str = "#meeting-time:";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MeetingListRow {
    Header(MeetingHeaderRow),
    Meeting(MeetingItemRow),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TranscriptLine {
    Spoken(TranscriptSpokenLine),
    Missing(TranscriptMissingLine),
}

jskit::string_enum! {
    pub enum MeetingChipRole { Neutral = "neutral", Accent = "accent", Blue = "blue", Green = "green", Red = "red" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeetingChip {
    pub label: String,
    pub role: MeetingChipRole,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingHeaderRow {
    pub id: String,
    pub title: String,
    pub is_first: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingItemRow {
    pub id: String,
    pub title: String,
    pub status: MeetingStatus,
    pub chip: MeetingChip,
    pub shows_chip: bool,
    pub meta_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#match: Option<Vec<KnowledgeTextPart>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loss_label: Option<String>,
    pub rev: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingsListValue {
    pub rows: Vec<MeetingListRow>,
    pub count: i64,
}

jskit::string_enum! {
    pub enum RecordingPhase { Idle = "idle", Starting = "starting", Recording = "recording", Paused = "paused", Finishing = "finishing" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingClock {
    #[serde(rename = "meetingID")]
    pub meeting_id: String,
    pub title: String,
    pub started_at: String,
    pub paused_seconds: Num,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused_since: Option<String>,
}

jskit::string_enum! {
    pub enum MeetingPromptKind { Scheduled = "scheduled", Call = "call" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingPrompt {
    pub kind: MeetingPromptKind,
    pub title: String,
    pub dismiss_label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiarizationStatus {
    pub is_ready: bool,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    pub help: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingsSessionValue {
    pub phase: RecordingPhase,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<RecordingClock>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<MeetingPrompt>,
    pub model_ready: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diarization: Option<DiarizationStatus>,
    pub notices: Vec<String>,
}

jskit::string_enum! {
    pub enum RecordingTrackState { Active = "active", Quiet = "quiet", Lost = "lost" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RecordingTrack {
    pub name: String,
    pub state: RecordingTrackState,
    pub label: String,
}

jskit::string_enum! {
    pub enum RecordingHealthLevel { Ok = "ok", Error = "error" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordingHealth {
    pub level: RecordingHealthLevel,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_mic: Option<bool>,
    pub tracks: Vec<RecordingTrack>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingsHealthValue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<RecordingHealth>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingLevelEvent {
    pub level: Num,
}

jskit::string_enum! {
    pub enum SpeakerColor { Blue = "blue", Green = "green", Orange = "orange", Purple = "purple", Red = "red" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TranscriptSpokenLine {
    pub index: i64,
    pub time: String,
    pub start: Num,
    pub seekable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<SpeakerColor>,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TranscriptMissingLine {
    pub index: i64,
    pub start: Num,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeakerEntry {
    pub label: String,
    pub color: SpeakerColor,
    pub name: String,
    pub placeholder: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingRetry {
    pub label: String,
    pub help: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingFailure {
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<MeetingRetry>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingSummaryValue {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingTranscriptValue {
    pub lines: Vec<TranscriptLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diarization_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage_note: Option<String>,
    pub speakers: Vec<SpeakerEntry>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingDetail {
    pub id: String,
    pub title: String,
    pub status: MeetingStatus,
    pub chip: MeetingChip,
    pub meta_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guidance: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<MeetingFailure>,
    pub has_content: bool,
    pub can_reprocess: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_retry: Option<MeetingRetry>,
    pub has_summary: bool,
    pub has_transcript: bool,
    pub summary: MeetingSummaryValue,
    pub transcript: MeetingTranscriptValue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_path: Option<String>,
}

jskit::string_enum! {
    pub enum MeetingDocumentKind { Summary = "summary", Transcript = "transcript", Markdown = "markdown" }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingDocumentReply {
    pub text: String,
    pub file_name: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingStartArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_prompt: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingStartReply {
    #[serde(default, rename = "meetingID", skip_serializing_if = "Option::is_none")]
    pub meeting_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingStopReply {
    #[serde(default, rename = "meetingID", skip_serializing_if = "Option::is_none")]
    pub meeting_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingReprocessReply {
    pub started: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingImportReply {
    #[serde(rename = "meetingID")]
    pub meeting_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingDeleteReply {
    pub deleted: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingsSearchArgs {
    pub query: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rerank: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MeetingsDocumentArgs {
    pub id: String,
    pub kind: MeetingDocumentKind,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingsReprocessArgs {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_only: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingsImportArgs {
    pub path: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingsRenameArgs {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MeetingsRenameSpeakerArgs {
    pub id: String,
    pub label: String,
    pub name: String,
}
