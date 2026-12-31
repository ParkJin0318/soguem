use shared_protocol::{SESSION_TEXT_SIZE, Topic, topics};
use ui_base::prelude::*;

pub fn use_session_text_size() -> i64 {
    let settings = use_topic::<<topics::Settings as Topic>::Value>(topics::Settings::NAME);
    let size = settings.read().as_ref().map(|settings| settings.session_text_size);
    size.unwrap_or(SESSION_TEXT_SIZE.default)
}

pub fn use_session_text_size_sync() {
    let size = use_session_text_size();
    use_layout(size, move || document_element().set_style("--session-text-size", &size.to_string()));
}
