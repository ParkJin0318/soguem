use shared_base::{t, trim_whitespaces_and_newlines};
use shared_session::{AgentKind, LEGACY_AGENT_KIND};

use crate::agent_summarizer::AgentSummarizer;

#[derive(Clone, Debug, PartialEq)]
pub struct MeetingSettings {
    pub summary_agent: AgentKind,
    pub summary_executable: String,
    pub summary_model: String,
    pub transcription_language: String,
    pub transcription_glossary: String,
    pub boost_input_volume: bool,
}

impl Default for MeetingSettings {
    fn default() -> Self {
        MeetingSettings {
            summary_agent: LEGACY_AGENT_KIND,
            summary_executable: LEGACY_AGENT_KIND.as_str().to_owned(),
            summary_model: AgentSummarizer::PINNED_MODEL.to_owned(),
            transcription_language: "ko".to_owned(),
            transcription_glossary: String::new(),
            boost_input_volume: true,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TranscriptionLanguageOption {
    pub value: &'static str,
    pub label: fn() -> String,
}

pub const TRANSCRIPTION_LANGUAGE_OPTIONS: &[TranscriptionLanguageOption] = &[
    TranscriptionLanguageOption { value: "ko", label: || t!("Korean") },
    TranscriptionLanguageOption { value: "en", label: || t!("English") },
    TranscriptionLanguageOption { value: "ja", label: || t!("Japanese") },
];

pub fn summarizes(settings: &MeetingSettings) -> bool {
    !trim_whitespaces_and_newlines(&settings.summary_executable).is_empty()
}
