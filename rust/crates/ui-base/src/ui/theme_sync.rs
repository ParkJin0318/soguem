use dioxus::prelude::*;
use serde::Deserialize;

use crate::data::use_topic;
use crate::effect::use_layout;
use crate::theme::{Theme, apply_theme, remember_theme};

const SETTINGS_TOPIC: &str = "settings";

#[derive(Deserialize)]
struct ThemeState {
    #[serde(default)]
    theme: Option<Theme>,
}

pub fn use_theme_sync() {
    let topic = use_topic::<ThemeState>(SETTINGS_TOPIC);
    let theme = topic.read().as_ref().and_then(|settings| settings.theme);
    use_layout(theme, move || {
        if let Some(theme) = theme {
            apply_theme(theme);
            remember_theme(theme);
        }
    });
}
