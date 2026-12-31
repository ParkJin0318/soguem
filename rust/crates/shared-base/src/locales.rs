use crate::i18n::{Catalog, Locale, TranslatedLocale, register_catalog};

jskit::string_enum! {
    pub enum CatalogPart { Shared = "shared", Ui = "ui", Server = "server" }
}

pub const CATALOG_PARTS: &[CatalogPart] = CatalogPart::ALL;

pub type CatalogLoaders = &'static [(TranslatedLocale, &'static [&'static str])];

#[cfg(any(feature = "ui-catalog", feature = "server-catalog"))]
const KO_SHARED: &str = include_str!("locales/ko/shared.json");

#[cfg(feature = "ui-catalog")]
pub const UI_CATALOGS: CatalogLoaders = &[(Locale::Ko, &[agent_protocol::i18n::KO_CATALOG, KO_SHARED, include_str!("locales/ko/ui.json")])];

#[cfg(feature = "server-catalog")]
pub const SERVER_CATALOGS: CatalogLoaders = &[(Locale::Ko, &[agent_protocol::i18n::KO_CATALOG, KO_SHARED, include_str!("locales/ko/server.json")])];

pub fn load_catalogs(locales: &[Locale], loaders: CatalogLoaders) -> jskit::Result<()> {
    for (locale, catalogs) in loaders.iter().filter(|(locale, _)| locales.contains(locale)) {
        for text in *catalogs {
            let catalog: Catalog = serde_json::from_str(text).map_err(jskit::Error::from)?;
            register_catalog(*locale, catalog);
        }
    }
    Ok(())
}
