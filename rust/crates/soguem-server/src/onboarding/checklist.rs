use std::rc::Rc;

use server_data::{expand_tilde, sys};
use shared_protocol::{ChecklistPlace, IntegrationSettings, OnboardingChecklistRow, draft_checklist as checklist_of};

pub use shared_protocol::{chat_steps, checklist_count, remaining_lines};

use crate::assembly::vault_directory;

pub type DirectoryCheck = Rc<dyn Fn(&str) -> bool>;

struct Place<'a> {
    exists: Option<&'a DirectoryCheck>,
}

impl ChecklistPlace for Place<'_> {
    fn exists(&self, path: &str) -> bool {
        let path = expand_tilde(path);
        self.exists.map_or_else(|| sys::is_directory(&path), |exists| exists(&path))
    }

    fn vault(&self, settings: &IntegrationSettings) -> String {
        vault_directory(settings)
    }
}

pub fn draft_checklist(settings: &IntegrationSettings, exists: Option<&DirectoryCheck>) -> Vec<OnboardingChecklistRow> {
    checklist_of(settings, &Place { exists })
}
