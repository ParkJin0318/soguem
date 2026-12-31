use dioxus::prelude::Callback;
use indexmap::IndexMap;
use shared_base::ModuleID;
use ui_session::{InAppLink, InAppLinkOpener};

use crate::addons::addons;

pub type LinkTable = IndexMap<ModuleID, InAppLinkOpener>;

pub fn session_links(modules: &[(ModuleID, bool)]) -> Option<InAppLinkOpener> {
    session_links_from(modules, &addons().links)
}

pub fn session_links_from(modules: &[(ModuleID, bool)], table: &LinkTable) -> Option<InAppLinkOpener> {
    let openers: Vec<InAppLinkOpener> = modules.iter().filter(|(_, enabled)| *enabled).filter_map(|(id, _)| table.get(id).copied()).collect();
    if openers.is_empty() {
        return None;
    }
    Some(Callback::new(move |link: InAppLink| openers.iter().any(|open| open.call(link.clone()))))
}
