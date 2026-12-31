jskit::string_enum! {
    pub enum ClaudeModel { Opus = "opus", Sonnet = "sonnet", Haiku = "haiku", Fable = "fable" }
}

pub const CLAUDE_MODELS: &[ClaudeModel] = ClaudeModel::ALL;

pub const DEFAULT_CLAUDE_MODEL: ClaudeModel = ClaudeModel::Opus;

pub fn claude_model_display_name(model: ClaudeModel) -> &'static str {
    match model {
        ClaudeModel::Opus => "Opus",
        ClaudeModel::Sonnet => "Sonnet",
        ClaudeModel::Haiku => "Haiku",
        ClaudeModel::Fable => "Fable",
    }
}
