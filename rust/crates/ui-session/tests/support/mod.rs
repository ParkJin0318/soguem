use std::sync::Once;

use shared_base::{Locale, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap());
    set_locale(Locale::Ko);
}
