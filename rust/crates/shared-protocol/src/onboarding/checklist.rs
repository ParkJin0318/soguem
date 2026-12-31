use indexmap::IndexSet;
use jskit::text;
use shared_base::{find_module, t};
use shared_content::genui::a2ui::A2UISurface;

use super::catalog::OnboardingField;
use crate::models::IntegrationSettings;
use crate::protocol::app::SettingsCheckItem;
use crate::protocol::onboarding::{
    OnboardingChatItem, OnboardingChecklistRow, OnboardingChecklistState, OnboardingStep, OnboardingStepID, OnboardingStepState,
};

pub trait ChecklistPlace {
    fn exists(&self, path: &str) -> bool;
    fn vault(&self, settings: &IntegrationSettings) -> String;
}

struct Checklist<'a> {
    settings: &'a IntegrationSettings,
    rows: Vec<OnboardingChecklistRow>,
}

struct Row<'a> {
    field: OnboardingField,
    label: String,
    users: &'a [&'a str],
    value: String,
    state: OnboardingChecklistState,
    note: Option<String>,
}

impl Checklist<'_> {
    fn has(&self, id: &str) -> bool {
        self.settings.modules.iter().any(|module| module == id)
    }

    fn uses(&self, candidates: &[&str]) -> String {
        let titles: Vec<String> =
            candidates.iter().filter(|id| self.has(id)).map(|id| find_module(id).map_or_else(|| (*id).to_owned(), |spec| spec.title())).collect();
        titles.join("·")
    }

    fn push(&mut self, row: Row<'_>) {
        let uses = self.uses(row.users);
        self.rows.push(OnboardingChecklistRow {
            field: row.field,
            label: row.label,
            uses,
            value: Some(row.value).filter(|value| !value.is_empty()),
            state: row.state,
            note: row.note,
        });
    }

    fn agents(&mut self) {
        const USERS: &[&str] = &["sessions", "meetings"];
        if !USERS.iter().any(|id| self.has(id)) {
            return;
        }
        let claude = text::trim(&self.settings.claude_executable).to_owned();
        let agy = text::trim(&self.settings.agy_executable).to_owned();
        let absolute = |path: &str| path.starts_with('/') || path.starts_with('~');
        let any = absolute(&claude) || absolute(&agy);
        let row = |field, label: String, value: &str, state, note| Row { field, label, users: USERS, value: value.to_owned(), state, note };
        if any {
            for (field, label, value) in
                [(OnboardingField::ClaudeExecutable, t!("claude path"), &claude), (OnboardingField::AgyExecutable, t!("agy path"), &agy)]
            {
                if absolute(value) {
                    self.push(row(field, label, value, OnboardingChecklistState::Filled, None));
                }
            }
            return;
        }
        let bare = (!claude.is_empty()).then(|| t!("With only a name, the app may not find it"));
        self.push(row(OnboardingField::ClaudeExecutable, t!("claude path"), &claude, OnboardingChecklistState::Empty, bare));
        let instead = t!("You can fill in just this field instead of {field}", field = t!("claude path"));
        self.push(row(OnboardingField::AgyExecutable, t!("agy path"), &agy, OnboardingChecklistState::Optional, Some(instead)));
    }

    fn repo(&mut self, place: &dyn ChecklistPlace) {
        if !self.has("sessions") {
            return;
        }
        let repo = text::trim(&self.settings.soguem_repo_path).to_owned();
        let (state, note) = if repo.is_empty() {
            let note = t!("If empty, the new session menu lists folders under ~/Documents/GitHub (or your home folder if that doesn't exist)");
            (OnboardingChecklistState::Optional, Some(note))
        } else if place.exists(&repo) {
            (OnboardingChecklistState::Filled, None)
        } else {
            (OnboardingChecklistState::Optional, Some(t!("This folder doesn't exist")))
        };
        self.push(Row { field: OnboardingField::SoguemRepoPath, label: t!("soguem repo"), users: &["sessions"], value: repo, state, note });
    }

    fn vault(&mut self, place: &dyn ChecklistPlace) {
        if !self.has("wiki") {
            return;
        }
        let written = text::trim(&self.settings.vault_path).to_owned();
        let folder = place.vault(self.settings);
        let present = place.exists(&folder);
        let (value, state, note) = match (written.is_empty(), present) {
            (true, true) => (folder, OnboardingChecklistState::Fallback, None),
            (true, false) => (folder, OnboardingChecklistState::Empty, Some(t!("There's no folder at the default location"))),
            (false, true) => (written, OnboardingChecklistState::Filled, None),
            (false, false) => (written, OnboardingChecklistState::Empty, Some(t!("This folder doesn't exist"))),
        };
        self.push(Row { field: OnboardingField::VaultPath, label: t!("vault folder"), users: &["wiki"], value, state, note });
    }

    fn calendar(&mut self) {
        if !self.has("calendar") {
            return;
        }
        let empty = text::trim(&self.settings.calendar_ics_url).is_empty();
        let (value, state) = if empty { (String::new(), OnboardingChecklistState::Empty) } else { (t!("Entered"), OnboardingChecklistState::Filled) };
        self.push(Row { field: OnboardingField::CalendarIcsUrl, label: t!("Calendar ICS URL"), users: &["calendar"], value, state, note: None });
    }
}

pub fn draft_checklist(settings: &IntegrationSettings, place: &dyn ChecklistPlace) -> Vec<OnboardingChecklistRow> {
    let mut list = Checklist { settings, rows: Vec::new() };
    list.agents();
    list.repo(place);
    list.vault(place);
    list.calendar();
    list.rows
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChecklistCount {
    pub filled: i64,
    pub fields: i64,
}

pub fn checklist_count(rows: &[OnboardingChecklistRow]) -> ChecklistCount {
    let count = |state: OnboardingChecklistState| rows.iter().filter(|row| row.state == state).count() as i64;
    let filled = count(OnboardingChecklistState::Filled);
    ChecklistCount { filled, fields: filled + count(OnboardingChecklistState::Empty) }
}

pub fn missing_readiness(readiness: &[SettingsCheckItem]) -> Vec<SettingsCheckItem> {
    readiness.iter().filter(|item| !item.ok && item.field.is_none()).cloned().collect()
}

pub fn remaining_lines(rows: &[OnboardingChecklistRow], readiness: &[SettingsCheckItem]) -> Vec<String> {
    let mut lines = Vec::new();
    for row in rows {
        let noted = |fallback: &str| row.value.as_ref().map(|value| format!("{value} — {}", row.note.as_deref().unwrap_or(fallback)));
        let state = match row.state {
            OnboardingChecklistState::Filled => continue,
            OnboardingChecklistState::Optional => noted("비워도 됩니다").unwrap_or_else(|| "비어 있음 — 비워도 됩니다".to_owned()),
            OnboardingChecklistState::Fallback => format!("비워 두면 {} 를 씁니다", row.value.as_deref().unwrap_or("undefined")),
            OnboardingChecklistState::Empty => noted("다시 적어야 합니다").unwrap_or_else(|| "비어 있음".to_owned()),
        };
        let component = if row.field == OnboardingField::CalendarIcsUrl { "SecretField" } else { "PathField" };
        lines.push(format!("칸 {}({} · 쓰는 기능 {} · {component}): {state}", row.field, row.label, row.uses));
    }
    let missing = missing_readiness(readiness);
    if !missing.is_empty() {
        let labels: Vec<&str> = missing.iter().map(|item| item.label.as_str()).collect();
        lines.push(format!("준비물(ReadinessList): {}개 빠짐 — {}", missing.len(), labels.join(", ")));
    }
    lines
}

fn step_title(id: OnboardingStepID) -> String {
    match id {
        OnboardingStepID::Work => t!("Your work"),
        OnboardingStepID::Modules => t!("Features"),
        OnboardingStepID::Values => t!("Connections"),
        OnboardingStepID::Ready => t!("Setup"),
        OnboardingStepID::Start => t!("Start"),
    }
}

fn surface_steps(surface: &A2UISurface, previous: OnboardingStepID) -> Vec<OnboardingStepID> {
    let shows = |names: &[&str]| surface.components.values().any(|component| names.contains(&component.component.as_str()));
    let shown = [
        (OnboardingStepID::Modules, shows(&["ModulePicker"])),
        (OnboardingStepID::Values, shows(&["PathField", "SecretField", "ThemePicker"])),
        (OnboardingStepID::Ready, shows(&["ReadinessList"])),
        (OnboardingStepID::Start, shows(&["StartCard"])),
    ];
    let steps: Vec<OnboardingStepID> = shown.into_iter().filter(|(_, shown)| *shown).map(|(step, _)| step).collect();
    if steps.is_empty() { vec![previous] } else { steps }
}

pub fn chat_steps(items: &[OnboardingChatItem]) -> Vec<OnboardingStep> {
    let mut visited = IndexSet::new();
    let mut now = OnboardingStepID::Work;
    for item in items {
        let OnboardingChatItem::Surface { surface, .. } = item else { continue };
        let steps = surface_steps(surface, now);
        now = steps.last().copied().unwrap_or(now);
        visited.extend(steps);
    }
    let state = |id: OnboardingStepID| match id {
        id if id == now => OnboardingStepState::Current,
        id if id > now => OnboardingStepState::Todo,
        id if visited.contains(&id) => OnboardingStepState::Done,
        _ => OnboardingStepState::Skipped,
    };
    OnboardingStepID::ALL.iter().map(|&id| OnboardingStep { id, title: step_title(id), state: state(id) }).collect()
}
