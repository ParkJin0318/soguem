use std::sync::LazyLock;

use agent_protocol::t;

use crate::addons::ADDON_MODULES;

jskit::string_enum! {
    pub enum BuiltinModuleID {
        Sessions = "sessions", Meetings = "meetings", Wiki = "wiki", Calendar = "calendar", Plugins = "plugins", Git = "git",
        Usage = "usage", Genui = "genui", Devices = "devices", Desktop = "desktop", Browser = "browser", Remote = "remote",
    }
    pub enum SectionGroup { Tools = "tools", Dev = "dev" }
}

pub const BUILTIN_MODULE_IDS: &[BuiltinModuleID] = BuiltinModuleID::ALL;

pub type ModuleID = String;

pub type Text = fn() -> String;

#[derive(Clone, Copy, Debug)]
pub struct SectionGroupSpec {
    pub id: SectionGroup,
    pub title: Text,
}

impl SectionGroupSpec {
    pub fn title(&self) -> String {
        (self.title)()
    }
}

pub const SECTION_GROUPS: &[SectionGroupSpec] =
    &[SectionGroupSpec { id: SectionGroup::Dev, title: || t!("Development") }, SectionGroupSpec { id: SectionGroup::Tools, title: || t!("Tools") }];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModuleSection {
    pub id: String,
    pub group: SectionGroup,
}

#[derive(Clone, Debug)]
pub struct ModuleSpec {
    pub id: ModuleID,
    pub title: Text,
    pub description: Text,
    pub requires: Vec<ModuleID>,
    pub sections: Vec<ModuleSection>,
    pub parent: Option<ModuleID>,
}

impl ModuleSpec {
    pub fn title(&self) -> String {
        (self.title)()
    }

    pub fn description(&self) -> String {
        (self.description)()
    }
}

fn builtin(id: BuiltinModuleID, title: Text, description: Text) -> ModuleSpec {
    ModuleSpec { id: id.to_string(), title, description, requires: Vec::new(), sections: Vec::new(), parent: None }
}

fn in_section(id: BuiltinModuleID, section: &str, group: SectionGroup, title: Text, description: Text) -> ModuleSpec {
    ModuleSpec { sections: vec![ModuleSection { id: section.to_owned(), group }], ..builtin(id, title, description) }
}

fn in_sessions(id: BuiltinModuleID, title: Text, description: Text) -> ModuleSpec {
    ModuleSpec { parent: Some(BuiltinModuleID::Sessions.to_string()), ..builtin(id, title, description) }
}

fn builtin_catalog() -> Vec<ModuleSpec> {
    use BuiltinModuleID::*;
    use SectionGroup::{Dev, Tools};
    vec![
        in_section(
            Sessions,
            "session",
            Dev,
            || t!("Sessions"),
            || t!("The Sessions tab. Open Claude Code sessions inside the app and take over other sessions on this Mac."),
        ),
        in_section(Meetings, "meetings", Tools, || t!("Meetings"), || t!("Records calls, transcribes them and writes summary notes.")),
        in_section(Wiki, "wiki", Tools, || t!("Wiki"), || t!("Read and search vault documents and browse them as a link graph.")),
        in_section(Calendar, "calendar", Tools, || t!("Calendar"), || t!("Shows events from an ICS feed by week and reminds you when meetings start.")),
        in_section(Plugins, "plugins", Dev, || t!("Plugins"), || t!("Read the agent and skill docs from packs and your global setup (~/.claude).")),
        in_section(
            Git,
            "git",
            Dev,
            || "Git".to_owned(),
            || {
                t!(
                    "Pick changes line by line to commit, and manage branches, history, fetch and push for local repositories. Modeled on GitHub Desktop's flow."
                )
            },
        ),
        in_section(Usage, "usage", Dev, || t!("Usage"), || t!("See your agents' plan limits and daily token counts from this Mac's history in one tab.")),
        in_sessions(
            Genui,
            || t!("Generated UI"),
            || t!("Sessions draw answers in the conversation as UI pieces such as diagrams, charts, calculators and tables."),
        ),
        in_sessions(
            Devices,
            || t!("Device screens"),
            || {
                t!(
                    "Show Android emulators, physical devices and iOS simulators next to a session to view and control them. Sessions can also take screenshots and tap to check the app."
                )
            },
        ),
        in_sessions(
            Desktop,
            || t!("Desktop control"),
            || {
                t!(
                    "Sessions read and click this Mac's app windows through accessibility info to check them. They only handle apps attached to the session and ask before each action in apps they didn't build."
                )
            },
        ),
        in_sessions(
            Browser,
            || t!("Built-in browser"),
            || {
                t!(
                    "Opens a browser next to the session so you and the session see and use the same tabs. Dev server previews open as tabs in this browser too, and actions on outside sites ask first."
                )
            },
        ),
        ModuleSpec {
            requires: vec![Sessions.to_string()],
            ..in_sessions(
                Remote,
                || t!("Phone remote"),
                || t!("Open, take over and approve this Mac's sessions from the PWA on iPhone and iPad. Only reachable inside your tailnet (tailscale serve)."),
            )
        },
    ]
}

pub static MODULE_CATALOG: LazyLock<Vec<ModuleSpec>> = LazyLock::new(|| {
    let mut catalog = builtin_catalog();
    catalog.extend(ADDON_MODULES.iter().filter(|spec| BuiltinModuleID::parse(&spec.id).is_none()).cloned());
    catalog
});

pub static MODULE_IDS: LazyLock<Vec<ModuleID>> = LazyLock::new(|| MODULE_CATALOG.iter().map(|spec| spec.id.clone()).collect());

pub fn find_module(id: &str) -> Option<&'static ModuleSpec> {
    MODULE_CATALOG.iter().rev().find(|spec| spec.id == id)
}

pub fn is_module_id(id: &str) -> bool {
    find_module(id).is_some()
}

pub fn module_spec(id: &str) -> &'static ModuleSpec {
    find_module(id).unwrap_or_else(|| panic!("unknown module: {id}"))
}

pub fn resolve_modules<S: AsRef<str>>(selected: &[S]) -> Vec<ModuleID> {
    fn add(enabled: &mut Vec<&'static str>, spec: &'static ModuleSpec) {
        if enabled.contains(&spec.id.as_str()) {
            return;
        }
        enabled.push(&spec.id);
        for required in &spec.requires {
            add(enabled, module_spec(required));
        }
    }
    let mut enabled = Vec::new();
    for spec in selected.iter().filter_map(|id| find_module(id.as_ref())) {
        add(&mut enabled, spec);
    }
    MODULE_IDS.iter().filter(|id| enabled.contains(&id.as_str())).cloned().collect()
}
