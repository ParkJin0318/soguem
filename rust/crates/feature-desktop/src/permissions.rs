use agent_drivers::JsonObject;
use jskit::regex::RegexExt;
use jskit::{Value, re};
use shared_protocol::SERVER_APP;

use crate::cli::DesktopEnvelope;

jskit::string_enum! {
    pub enum DesktopPermission { Accessibility = "accessibility", ScreenRecording = "screen_recording", Automation = "automation" }
}

pub fn permission_holder(exec_path: Option<&str>) -> String {
    let path = exec_path.map_or_else(|| std::env::current_exe().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default(), str::to_owned);
    match re!(r"/([^/]+)\.app/Contents/MacOS/[^/]+$").group(&path, 1) {
        None => path,
        Some(app) if format!("{app}.app") == SERVER_APP.bundle => "soguem".to_owned(),
        Some(app) => app,
    }
}

pub fn permission_hint(permission: DesktopPermission, holder: &str) -> String {
    let ask = match permission {
        DesktopPermission::Automation => format!("Ask the user to let {holder} control System Events in System Settings > Privacy & Security > Automation."),
        DesktopPermission::ScreenRecording => format!("Ask the user to turn on {holder} in System Settings > Privacy & Security > Screen Recording."),
        DesktopPermission::Accessibility => format!(
            "Ask the user to turn on {holder} in System Settings > Privacy & Security > Accessibility; the Accessibility permission row in soguem's setup status opens it."
        ),
    };
    format!(
        "agent-desktop runs inside {holder}, so macOS checks {holder}'s permission, not its own. {ask} Do not ask them to add agent-desktop, a terminal or any other app."
    )
}

fn denied_permission(message: &str) -> DesktopPermission {
    if re!(r"(?i)screen recording").test(message) {
        DesktopPermission::ScreenRecording
    } else if re!(r"(?i)automation|apple ?events?").test(message) {
        DesktopPermission::Automation
    } else {
        DesktopPermission::Accessibility
    }
}

fn hint_states(states: &mut JsonObject, holder: &str) {
    for permission in DesktopPermission::ALL {
        let suggestion = states.get_mut(permission.as_str()).and_then(|state| state.as_object_mut()?.get_mut("suggestion"));
        if let Some(suggestion) = suggestion.filter(|suggestion| suggestion.is_string()) {
            *suggestion = Value::from(permission_hint(*permission, holder));
        }
    }
}

pub fn with_permission_hints(envelope: DesktopEnvelope, holder: &str) -> DesktopEnvelope {
    match envelope {
        DesktopEnvelope::Failed { command, mut error } => {
            if error.code() == "PERM_DENIED" {
                let hint = permission_hint(denied_permission(&error.message()), holder);
                error.0.insert("suggestion".to_owned(), Value::from(hint));
            }
            DesktopEnvelope::Failed { command, error }
        }
        DesktopEnvelope::Ok { command, data: Some(Value::Object(mut data)) } => {
            hint_states(&mut data, holder);
            if let Some(Value::Object(nested)) = data.get_mut("permissions") {
                hint_states(nested, holder);
            }
            DesktopEnvelope::Ok { command, data: Some(Value::Object(data)) }
        }
        untouched => untouched,
    }
}
