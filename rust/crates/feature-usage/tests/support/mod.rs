#![allow(dead_code)]

use std::sync::Once;

use jskit::time;
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

pub fn local(year: i64, month: i64, day: i64, hour: i64, minute: i64) -> i64 {
    time::from_local(year, month, day, hour, minute, 0).unwrap()
}
