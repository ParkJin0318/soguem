use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use shared_base::{ModuleID, SidebarGroup, default_sidebar};
use shared_protocol::{AppStateValue, Topic, topics};
use ui_base::{SectionID, is_section_id, read_stored, use_topic, write_stored};

const STORAGE_KEY: &str = "soguem.layout";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct StoredLayout {
    sections: Vec<SectionID>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sidebar: Option<Vec<SidebarGroup>>,
    modules: Vec<ModuleID>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LayoutGroup {
    pub id: String,
    pub title: String,
    pub sections: Vec<SectionID>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub groups: Vec<LayoutGroup>,
    pub home: SectionID,
    sections: Option<Vec<SectionID>>,
    modules: Option<Vec<ModuleID>>,
}

impl Layout {
    pub fn shows(&self, id: &str) -> bool {
        id == "settings" || self.sections.as_ref().is_none_or(|sections| sections.iter().any(|section| section == id))
    }

    pub fn enabled(&self, id: &str) -> bool {
        self.modules.as_ref().is_none_or(|modules| modules.iter().any(|module| module == id))
    }
}

fn build(stored: Option<StoredLayout>) -> Layout {
    let (sections, sidebar, modules) = match stored {
        Some(stored) => (Some(stored.sections), stored.sidebar, Some(stored.modules)),
        None => (None, None, None),
    };
    let mut layout = Layout { groups: Vec::new(), home: String::new(), sections, modules };
    for group in sidebar.unwrap_or_else(default_sidebar) {
        let sections: Vec<SectionID> = group.sections.into_iter().filter(|id| is_section_id(id) && layout.shows(id)).collect();
        if !sections.is_empty() {
            layout.groups.push(LayoutGroup { id: group.id, title: group.title, sections });
        }
    }
    let first = layout.groups.first().map(|group| group.sections[0].clone());
    layout.home = if layout.shows("session") { "session".to_owned() } else { first.unwrap_or_else(|| "settings".to_owned()) };
    layout
}

fn stored_of(app: &AppStateValue) -> StoredLayout {
    StoredLayout {
        sections: app.sections.iter().map(|section| section.id.clone()).collect(),
        sidebar: Some(app.sidebar.clone()),
        modules: app.modules.iter().filter(|module| module.enabled).map(|module| module.id.clone()).collect(),
    }
}

pub fn use_layout() -> Memo<Layout> {
    let app = use_topic::<AppStateValue>(topics::App::NAME);
    let stored = use_memo(move || match app.read().as_ref() {
        Some(app) => Some(stored_of(app)),
        None => read_stored(STORAGE_KEY).and_then(|value| serde_json::from_value(value).ok()),
    });
    use_effect(move || {
        if app.read().is_some()
            && let Some(stored) = stored.read().as_ref()
        {
            write_stored(STORAGE_KEY, stored);
        }
    });
    use_memo(move || build(stored()))
}
