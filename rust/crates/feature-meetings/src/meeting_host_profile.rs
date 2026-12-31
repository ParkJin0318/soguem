#[derive(Clone, Debug, PartialEq)]
pub struct MeetingPaths {
    pub support_directory: String,
    pub recordings: String,
    pub models: String,
    pub diarization: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeetingHostProfile {
    pub app_support_name: String,
    pub display_name: String,
    pub paths: MeetingPaths,
}
