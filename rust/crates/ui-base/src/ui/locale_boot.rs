use shared_base::locales::{UI_CATALOGS, load_catalogs};
use shared_base::{Locale, SOURCE_LOCALE, current_locale, set_locale};

use crate::data::log_failure;
use crate::element::document_element;
use crate::storage;

pub const LOCALE_STORAGE_KEY: &str = "soguem.locale";

pub fn stored_locale() -> Option<Locale> {
    Locale::parse(&storage::get(LOCALE_STORAGE_KEY)?)
}

pub fn boot_locale() {
    if let Some(locale) = stored_locale() {
        set_locale(locale);
    }
    if let Err(error) = load_catalogs(&[current_locale()], UI_CATALOGS) {
        log_failure("locale", &error);
        set_locale(SOURCE_LOCALE);
    }
    let _ = document_element().set_attribute("lang", current_locale().as_str());
}
