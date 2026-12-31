use jskit::{Num, string_enum};
use serde::{Deserialize, Serialize};

string_enum! {
    pub enum AppMeetingPart {
        Summary = "summary",
        Transcript = "transcript",
        All = "all",
    }

    pub enum AppMeetingStatus {
        Scheduled = "scheduled",
        Recording = "recording",
        Transcribing = "transcribing",
        Summarizing = "summarizing",
        Done = "done",
        Failed = "failed",
    }
}

pub const APP_MEETING_PARTS: &[AppMeetingPart] = AppMeetingPart::ALL;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppMeetingSpeaker {
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppMeeting {
    pub id: String,
    pub title: String,
    pub status: AppMeetingStatus,
    pub scheduled_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<Num>,
    pub has_summary: bool,
    pub has_transcript: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingListArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<Num>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingShowArgs {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<AppMeetingPart>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppMeetingDocument {
    pub meeting: AppMeeting,
    pub speakers: Vec<AppMeetingSpeaker>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppMeetingExport {
    pub meeting: AppMeeting,
    pub file_name: String,
    pub markdown: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingRenameArgs {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingRenameSpeakerArgs {
    pub id: String,
    pub label: String,
    pub name: String,
}
