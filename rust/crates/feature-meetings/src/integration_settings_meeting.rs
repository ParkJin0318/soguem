use server_engine::agent_executable_setting;
use shared_protocol::{IntegrationSettings, summary_model_ref};

use crate::meeting_settings::MeetingSettings;

pub fn meeting_settings(settings: &IntegrationSettings) -> MeetingSettings {
    let summary = summary_model_ref(settings);
    MeetingSettings {
        summary_agent: summary.agent,
        summary_executable: agent_executable_setting(settings, summary.agent).to_owned(),
        summary_model: summary.model,
        transcription_language: settings.transcription_language.clone(),
        transcription_glossary: settings.transcription_glossary.clone(),
        boost_input_volume: settings.boost_input_volume,
    }
}
