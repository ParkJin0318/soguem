use dioxus::prelude::*;
use serde::Deserialize;
use shared_base::{current_locale, is_locale};

use super::locale_boot::{LOCALE_STORAGE_KEY, stored_locale};
use crate::data::use_topic;
use crate::effect::use_layout;
use crate::element::window;
use crate::storage;

const LOCALE_TOPIC: &str = "locale";

#[derive(Deserialize)]
struct LocaleState {
    #[serde(default)]
    locale: Option<String>,
}

pub fn use_locale_sync() {
    let topic = use_topic::<LocaleState>(LOCALE_TOPIC);
    let locale = topic.read().as_ref().and_then(|state| state.locale.clone());
    use_layout(locale.clone(), move || {
        let Some(locale) = locale.filter(|locale| is_locale(locale) && locale != current_locale().as_str()) else { return };
        if !storage::set(LOCALE_STORAGE_KEY, &locale) {
            return;
        }
        if stored_locale().is_some_and(|stored| stored.as_str() == locale) {
            let _ = window().location().reload();
        }
    });
}
