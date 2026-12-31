use std::cell::RefCell;

use indexmap::IndexMap;
use shared_base::t;

use crate::icons::{BookOpen, Calendar, ChartColumn, GitBranch, LucideIcon, Mic, Puzzle, Settings, SquareTerminal};

jskit::string_enum! {
    pub enum BuiltinSectionID {
        Meetings = "meetings", Calendar = "calendar", Plugins = "plugins", Session = "session",
        Wiki = "wiki", Git = "git", Usage = "usage", Settings = "settings",
    }
}

pub type SectionID = String;

#[derive(Clone)]
pub struct SectionInfo {
    pub id: SectionID,
    pub title: String,
    pub icon: LucideIcon,
}

impl PartialEq for SectionInfo {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.title == other.title
    }
}

fn builtin(id: BuiltinSectionID) -> SectionInfo {
    let (title, icon): (String, LucideIcon) = match id {
        BuiltinSectionID::Meetings => (t!("Meetings"), Mic),
        BuiltinSectionID::Calendar => (t!("Calendar"), Calendar),
        BuiltinSectionID::Plugins => (t!("Plugins"), Puzzle),
        BuiltinSectionID::Session => (t!("Sessions"), SquareTerminal),
        BuiltinSectionID::Wiki => ("Wiki".to_owned(), BookOpen),
        BuiltinSectionID::Git => ("Git".to_owned(), GitBranch),
        BuiltinSectionID::Usage => (t!("Usage"), ChartColumn),
        BuiltinSectionID::Settings => (t!("Settings"), Settings),
    };
    SectionInfo { id: id.as_str().to_owned(), title, icon }
}

thread_local! {
    static ADDED: RefCell<IndexMap<SectionID, SectionInfo>> = RefCell::default();
}

pub fn register_sections(sections: &[SectionInfo]) {
    let fresh = sections.iter().filter(|section| BuiltinSectionID::parse(&section.id).is_none());
    ADDED.with_borrow_mut(|added| added.extend(fresh.map(|section| (section.id.clone(), section.clone()))));
}

pub fn is_section_id(id: &str) -> bool {
    BuiltinSectionID::parse(id).is_some() || ADDED.with_borrow(|added| added.contains_key(id))
}

pub fn section_info(id: &str) -> Option<SectionInfo> {
    BuiltinSectionID::parse(id).map(builtin).or_else(|| ADDED.with_borrow(|added| added.get(id).cloned()))
}

pub fn all_sections() -> Vec<SectionInfo> {
    let mut sections: Vec<SectionInfo> = BuiltinSectionID::ALL.iter().copied().map(builtin).collect();
    sections.extend(ADDED.with_borrow(|added| added.values().cloned().collect::<Vec<_>>()));
    sections
}
