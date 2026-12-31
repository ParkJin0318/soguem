use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Map, Result, Value, json, text};
use shared_base::{find_module, resolve_modules, t, tc};
use shared_protocol::{
    IntegrationSettings, IntegrationSettingsPatch, OnboardingCommit, OnboardingDraftValue, OnboardingField, SUGGESTED_MODULES, SettingsOption,
    SettingsSuggestArgs, SettingsSuggestValue, ThemeMode, ThemeSettings, integration_settings_schema, module_ids,
};

use super::checklist::{DirectoryCheck, draft_checklist};

pub trait DraftSuggestions {
    fn suggest(&self, args: SettingsSuggestArgs) -> LocalFuture<Result<SettingsSuggestValue>>;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PrefillKey {
    Claude,
    Agy,
}

const PREFILL_KEYS: [PrefillKey; 2] = [PrefillKey::Claude, PrefillKey::Agy];

impl PrefillKey {
    fn default_name(self) -> &'static str {
        match self {
            PrefillKey::Claude => "claude",
            PrefillKey::Agy => "agy",
        }
    }

    fn current(self, settings: &IntegrationSettings) -> &str {
        match self {
            PrefillKey::Claude => &settings.claude_executable,
            PrefillKey::Agy => &settings.agy_executable,
        }
    }

    fn put(self, settings: &mut IntegrationSettings, value: String) {
        match self {
            PrefillKey::Claude => settings.claude_executable = value,
            PrefillKey::Agy => settings.agy_executable = value,
        }
    }
}

fn recommended(options: &[SettingsOption]) -> Option<String> {
    options.iter().find(|option| option.recommended == Some(true)).map(|option| option.value.clone())
}

fn module_title(id: &str) -> String {
    find_module(id).map_or_else(|| id.to_owned(), |spec| spec.title())
}

fn field_label(field: OnboardingField) -> String {
    match field {
        OnboardingField::Modules => tc!("draft", "Features to turn on"),
        OnboardingField::Theme => t!("Appearance"),
        OnboardingField::ClaudeExecutable => t!("claude path"),
        OnboardingField::AgyExecutable => t!("agy path"),
        OnboardingField::VaultPath => t!("vault folder"),
        OnboardingField::SoguemRepoPath => t!("soguem repo"),
        OnboardingField::CalendarIcsUrl => t!("Calendar ICS URL"),
    }
}

fn or_else(text: String, fallback: impl FnOnce() -> String) -> String {
    if text.is_empty() { fallback() } else { text }
}

pub struct OnboardingDraft {
    this: Weak<OnboardingDraft>,
    value: RefCell<IntegrationSettings>,
    prefilled: RefCell<Vec<PrefillKey>>,
    prefilling: RefCell<Option<Deferred<()>>>,
    prefill_again: Cell<bool>,
    suggestions: Rc<dyn DraftSuggestions>,
    publish: Rc<dyn Fn(OnboardingDraftValue)>,
    exists: Option<DirectoryCheck>,
}

impl OnboardingDraft {
    pub fn new(
        detected: IntegrationSettings,
        suggestions: Rc<dyn DraftSuggestions>,
        publish: impl Fn(OnboardingDraftValue) + 'static,
        exists: Option<DirectoryCheck>,
    ) -> Rc<Self> {
        Rc::new_cyclic(|this| OnboardingDraft {
            this: this.clone(),
            value: RefCell::new(IntegrationSettings { modules: resolve_modules(SUGGESTED_MODULES), ..detected }),
            prefilled: RefCell::default(),
            prefilling: RefCell::default(),
            prefill_again: Cell::new(false),
            suggestions,
            publish: Rc::new(publish),
            exists,
        })
    }

    pub fn draft(&self) -> IntegrationSettings {
        self.value.borrow().clone()
    }

    pub fn topic(&self) -> OnboardingDraftValue {
        let draft = self.draft();
        OnboardingDraftValue { checklist: draft_checklist(&draft, self.exists.as_ref()), draft }
    }

    pub fn start(&self) -> Deferred<()> {
        self.emit();
        self.prefill()
    }

    pub fn patch(&self, patch: IntegrationSettingsPatch) -> Result<()> {
        self.adopt(json::to_value(self.draft().patched(patch)))
    }

    pub fn patch_fields(&self, fields: &Map<String, Value>) -> Result<()> {
        let mut next = json::to_value(self.draft());
        for (name, value) in fields.iter().filter(|(name, _)| *name != "id") {
            next[name] = value.clone();
        }
        self.adopt(next)
    }

    fn adopt(&self, next: Value) -> Result<()> {
        let modules = self.value.borrow().modules.clone();
        self.replace(next)?;
        if modules != self.value.borrow().modules {
            self.prefill();
        }
        Ok(())
    }

    pub fn commit(&self, commits: &[OnboardingCommit]) -> Result<Vec<String>> {
        let mut patch = IntegrationSettingsPatch::default();
        let mut lines = Vec::new();
        for commit in commits {
            let label = field_label(commit.field);
            let slot = match commit.field {
                OnboardingField::Modules => {
                    let modules = resolve_modules(&module_ids(&commit.value));
                    let titles = modules.iter().map(|id| module_title(id)).collect::<Vec<_>>().join(", ");
                    lines.push(format!("{label}: {}", or_else(titles, || t!("None"))));
                    patch.modules = Some(modules);
                    continue;
                }
                OnboardingField::Theme => {
                    let Some(theme) = self.theme(&commit.value) else { continue };
                    lines.push(format!("{label}: {}", theme.mode));
                    patch.theme = Some(theme);
                    continue;
                }
                OnboardingField::ClaudeExecutable => &mut patch.claude_executable,
                OnboardingField::AgyExecutable => &mut patch.agy_executable,
                OnboardingField::VaultPath => &mut patch.vault_path,
                OnboardingField::SoguemRepoPath => &mut patch.soguem_repo_path,
                OnboardingField::CalendarIcsUrl => &mut patch.calendar_ics_url,
            };
            let Some(value) = commit.value.as_str().map(text::trim) else { continue };
            *slot = Some(value.to_owned());
            let shown = if value.is_empty() {
                t!("Cleared")
            } else if commit.secret {
                t!("Entered (value hidden)")
            } else {
                value.to_owned()
            };
            lines.push(format!("{label}: {shown}"));
        }
        if patch != IntegrationSettingsPatch::default() {
            self.patch(patch)?;
        }
        Ok(lines)
    }

    fn theme(&self, value: &Value) -> Option<ThemeSettings> {
        let mode = value.as_object()?.get("mode").and_then(|mode| serde_json::from_value::<ThemeMode>(mode.clone()).ok());
        Some(ThemeSettings { mode: mode.unwrap_or_else(|| self.value.borrow().theme.mode) })
    }

    fn replace(&self, mut next: Value) -> Result<()> {
        next["modules"] = json::to_value(resolve_modules(&module_ids(&next["modules"])));
        self.value.replace(integration_settings_schema().decode::<IntegrationSettings>(&next)?);
        self.emit();
        Ok(())
    }

    fn emit(&self) {
        (self.publish)(self.topic());
    }

    fn prefill(&self) -> Deferred<()> {
        if let Some(running) = self.prefilling.borrow().as_ref() {
            self.prefill_again.set(true);
            return running.clone();
        }
        let done = Deferred::new();
        self.prefilling.replace(Some(done.clone()));
        let this = self.this.upgrade().expect("a draft lives in its Rc");
        let finished = done.clone();
        rt::spawn(async move {
            loop {
                this.prefill_again.set(false);
                let _ = rt::caught(this.prefill_once()).await;
                if !this.prefill_again.get() {
                    break;
                }
            }
            this.prefilling.take();
            finished.resolve(());
        });
        done
    }

    fn is_prefilled(&self, key: PrefillKey) -> bool {
        self.prefilled.borrow().contains(&key)
    }

    async fn prefill_once(&self) -> Result<()> {
        if PREFILL_KEYS.iter().all(|key| self.is_prefilled(*key)) {
            return Ok(());
        }
        let modules = self.value.borrow().modules.clone();
        let local = self.suggestions.suggest(SettingsSuggestArgs { modules }).await?;
        let candidates = [(PrefillKey::Claude, recommended(&local.claude_executable)), (PrefillKey::Agy, recommended(&local.agy_executable))];
        let mut next = self.draft();
        let mut changed = false;
        for (key, value) in candidates {
            let Some(value) = value.filter(|_| !self.is_prefilled(key)) else { continue };
            self.prefilled.borrow_mut().push(key);
            let current = text::trim(key.current(&next));
            if current.is_empty() || current == key.default_name() {
                key.put(&mut next, value);
                changed = true;
            }
        }
        if changed { self.replace(json::to_value(next)) } else { Ok(()) }
    }
}
