use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Once, PoisonError, RwLock};

pub use agent_protocol::i18n::{Catalog, Param, Params, Translator, date_formatter, format, intl_locale, message_key};

jskit::string_enum! {
    pub enum Locale { En = "en", Ko = "ko" }
}

pub type TranslatedLocale = Locale;

pub const LOCALES: &[Locale] = Locale::ALL;
pub const SOURCE_LOCALE: Locale = Locale::En;
pub const TRANSLATED_LOCALES: &[TranslatedLocale] = &[Locale::Ko];
pub const DEFAULT_LOCALE: Locale = Locale::En;

impl Locale {
    pub const fn name(self) -> &'static str {
        match self {
            Locale::En => "English",
            Locale::Ko => "한국어",
        }
    }

    pub const fn intl_tag(self) -> &'static str {
        match self {
            Locale::En => "en-US",
            Locale::Ko => "ko-KR",
        }
    }
}

pub fn is_locale(value: &str) -> bool {
    Locale::parse(value).is_some()
}

static CURRENT: AtomicU8 = AtomicU8::new(DEFAULT_LOCALE as u8);
static CATALOGS: RwLock<Option<HashMap<Locale, Catalog>>> = RwLock::new(None);
static INSTALLED: Once = Once::new();

thread_local! {
    static SCOPED: Cell<Option<Locale>> = const { Cell::new(None) };
}

struct Catalogs;

impl Translator for Catalogs {
    fn translate(&self, context: Option<&str>, message: &str, params: Params<'_>) -> String {
        let locale = current_locale();
        let catalogs = CATALOGS.read().unwrap_or_else(PoisonError::into_inner);
        let text = catalogs.as_ref().and_then(|all| all.get(&locale)).and_then(|catalog| catalog.get(message_key(context, message).as_ref()));
        let text = text.map_or(message, String::as_str);
        if params.is_empty() { text.to_owned() } else { format(text, params, locale.intl_tag()) }
    }

    fn intl_locale(&self) -> String {
        current_locale().intl_tag().to_owned()
    }
}

fn install() {
    INSTALLED.call_once(|| agent_protocol::set_translator(Arc::new(Catalogs)));
}

pub fn set_locale(locale: Locale) {
    install();
    CURRENT.store(locale as u8, Ordering::Relaxed);
}

pub fn current_locale() -> Locale {
    SCOPED.get().unwrap_or_else(|| if CURRENT.load(Ordering::Relaxed) == Locale::Ko as u8 { Locale::Ko } else { Locale::En })
}

#[must_use]
pub struct LocaleScope(Option<Locale>);

pub fn scoped_locale(locale: Locale) -> LocaleScope {
    install();
    LocaleScope(SCOPED.replace(Some(locale)))
}

impl Drop for LocaleScope {
    fn drop(&mut self) {
        SCOPED.set(self.0);
    }
}

pub fn register_catalog(locale: Locale, catalog: Catalog) {
    install();
    CATALOGS.write().unwrap_or_else(PoisonError::into_inner).get_or_insert_default().entry(locale).or_default().extend(catalog);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Message<'a> {
    pub message: &'a str,
    pub context: Option<&'a str>,
}

impl<'a> From<&'a str> for Message<'a> {
    fn from(message: &'a str) -> Self {
        Message { message, context: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum MessagePart<T> {
    Text(String),
    Slot(T),
}

pub fn t_parts<'a, T: Clone>(message: impl Into<Message<'a>>, slots: &[(&str, T)]) -> Vec<MessagePart<T>> {
    let Message { message, context } = message.into();
    let text = agent_protocol::i18n::translate(context, message, &[]);
    let mut parts = Vec::new();
    let mut at = 0;
    for found in jskit::re!(r"\{([A-Za-z_$][A-Za-z0-9_$]*)\}").captures_iter(&text).map_while(Result::ok) {
        let (Some(whole), Some(name)) = (found.get(0), found.get(1)) else { continue };
        let Some((_, slot)) = slots.iter().find(|(own, _)| *own == name.as_str()) else { continue };
        if whole.start() > at {
            parts.push(MessagePart::Text(text[at..whole.start()].to_owned()));
        }
        parts.push(MessagePart::Slot(slot.clone()));
        at = whole.end();
    }
    if at < text.len() {
        parts.push(MessagePart::Text(text[at..].to_owned()));
    }
    parts
}
