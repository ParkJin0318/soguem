use std::rc::Rc;

use feature_plugins::{PackSnapshot, scan_packs, scan_user_scopes, user_scope_title};
use indexmap::IndexSet;
use jskit::Result;
use jskit::rt::{self, LocalFuture};
use server_data::sys::homedir;
use server_data::{is_executable_file, user_tool_path};
use server_engine::{agent_user_scopes, which_executable};
use server_session::packs::server_packs_root;
use shared_base::BuiltinModuleID;
use shared_protocol::{SettingsOption, SettingsSuggestArgs, SettingsSuggestValue};

use crate::onboarding::draft::DraftSuggestions;

pub type PackScan = Rc<dyn Fn(&str) -> Result<Vec<PackSnapshot>>>;

#[derive(Clone)]
pub struct SettingsSuggestSeams {
    pub home: String,
    pub which: Rc<dyn Fn(&str) -> Option<String>>,
    pub is_executable: Rc<dyn Fn(&str) -> bool>,
    pub scan_packs: PackScan,
    pub scan_user_scopes: PackScan,
    pub packs_root: String,
}

impl Default for SettingsSuggestSeams {
    fn default() -> Self {
        Self {
            home: homedir(),
            which: Rc::new(|name| which_executable(name, &user_tool_path(None))),
            is_executable: Rc::new(is_executable_file),
            scan_packs: Rc::new(|root| Ok(scan_packs(root))),
            scan_user_scopes: Rc::new(|home| Ok(scan_user_scopes(&agent_user_scopes(home, None)))),
            packs_root: server_packs_root(),
        }
    }
}

#[derive(Default)]
pub struct SettingsSuggester {
    seams: SettingsSuggestSeams,
}

fn collapsed(summary: &str) -> Option<String> {
    let words: Vec<&str> = summary.split(jskit::text::is_space).filter(|word| !word.is_empty()).collect();
    Some(words.join(" ")).filter(|detail| !detail.is_empty())
}

impl SettingsSuggester {
    pub fn new(seams: SettingsSuggestSeams) -> Rc<Self> {
        Rc::new(Self { seams })
    }

    fn skills(&self) -> Vec<SettingsOption> {
        let mut options: Vec<SettingsOption> = Vec::new();
        let mut add = |value: String, summary: Option<&str>, group: String| {
            if !options.iter().any(|option| option.value == value) {
                options.push(SettingsOption { value, detail: summary.and_then(collapsed), group: Some(group), recommended: None });
            }
        };
        for user in (self.seams.scan_user_scopes)(&self.seams.home).unwrap_or_default() {
            for skill in &user.skills {
                add(skill.name.clone(), skill.summary.as_deref(), user.title.clone().unwrap_or_else(user_scope_title));
            }
        }
        for pack in (self.seams.scan_packs)(&self.seams.packs_root).unwrap_or_default() {
            let plugin = pack.manifest.as_ref().map_or(&pack.id, |manifest| &manifest.name);
            for skill in &pack.skills {
                add(format!("{plugin}:{}", skill.name), skill.summary.as_deref(), plugin.clone());
            }
        }
        options
    }

    fn executables(&self, name: &str) -> Vec<SettingsOption> {
        let usual = [format!("{}/.local/bin/{name}", self.seams.home), format!("/opt/homebrew/bin/{name}"), format!("/usr/local/bin/{name}")];
        let found: IndexSet<String> = (self.seams.which)(name).into_iter().chain(usual).filter(|path| (self.seams.is_executable)(path)).collect();
        let option = |(index, value): (usize, String)| SettingsOption { value, recommended: (index == 0).then_some(true), ..Default::default() };
        found.into_iter().enumerate().map(option).collect()
    }

    fn suggested(&self, args: &SettingsSuggestArgs) -> SettingsSuggestValue {
        let enabled = |id: BuiltinModuleID| args.modules.iter().any(|module| module == id.as_str());
        let sessions = enabled(BuiltinModuleID::Sessions);
        let executables = |name: &str| if sessions || enabled(BuiltinModuleID::Meetings) { self.executables(name) } else { Vec::new() };
        SettingsSuggestValue {
            skills: if sessions || enabled(BuiltinModuleID::Wiki) { self.skills() } else { Vec::new() },
            claude_executable: executables("claude"),
            agy_executable: executables("agy"),
        }
    }
}

impl DraftSuggestions for SettingsSuggester {
    fn suggest(&self, args: SettingsSuggestArgs) -> LocalFuture<Result<SettingsSuggestValue>> {
        rt::ready(Ok(self.suggested(&args)))
    }
}
