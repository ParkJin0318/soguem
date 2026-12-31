jskit::string_enum! {
    pub enum MeetingStatus {
        Scheduled = "scheduled", Recording = "recording", Transcribing = "transcribing", Summarizing = "summarizing", Done = "done", Failed = "failed",
    }
}

pub const MEETING_STATUSES: &[MeetingStatus] = MeetingStatus::ALL;
