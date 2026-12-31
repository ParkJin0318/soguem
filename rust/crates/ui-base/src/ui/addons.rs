use dioxus::prelude::*;
use indexmap::IndexMap;

use crate::icons::LucideIcon;

#[derive(Props, Clone, PartialEq)]
pub struct SectionViewProps {
    pub active: bool,
}

#[derive(Clone)]
pub struct AddonSection {
    pub title: String,
    pub icon: LucideIcon,
    pub view: fn(SectionViewProps) -> Element,
}

pub struct ClientAddons<Panel, Link> {
    pub sections: IndexMap<String, AddonSection>,
    pub panels: IndexMap<String, Vec<Panel>>,
    pub links: IndexMap<String, Link>,
}

impl<Panel, Link> Default for ClientAddons<Panel, Link> {
    fn default() -> Self {
        ClientAddons { sections: IndexMap::new(), panels: IndexMap::new(), links: IndexMap::new() }
    }
}
