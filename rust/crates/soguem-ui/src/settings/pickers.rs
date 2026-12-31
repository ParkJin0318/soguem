use shared_protocol::intents::{SettingsCheck, SettingsSetup, SettingsSuggest, SettingsTerminal};
use shared_protocol::{
    AppModuleValue, Intent, ModuleID, SettingsCheckArgs, SettingsCheckItem, SettingsCheckValue, SettingsFormStateValue, SettingsSetupArgs, SettingsSetupOffer,
    SettingsSetupOfferState, SettingsSetupStateValue, SettingsSuggestArgs, SettingsSuggestValue, SettingsTerminalArgs, ThemeMode, ThemeSettings, Topic, topics,
};
use ui_base::prelude::*;
use ui_kit::icons::{Blocks, Monitor, Moon, Sun};
use ui_kit::ui::{
    ItemAlign, ItemDensity, List, ListEdge, ListItem, SelectableCard, SpacingStep, StatusDot, StatusDotVariant, Text, TextColor, TextType, TextWeight, VStack,
};
use ui_kit::{Button, CopyButton, Size, Spinner, Tooltip};

use super::group::SettingRow;
use super::page::Settings;

pub fn toggled(modules: &[AppModuleValue], selected: &[ModuleID], id: &str, on: bool) -> Vec<ModuleID> {
    fn add(modules: &[AppModuleValue], next: &mut Vec<ModuleID>, target: &str) {
        if next.iter().any(|id| id == target) {
            return;
        }
        next.push(target.to_owned());
        for required in modules.iter().filter(|module| module.id == target).flat_map(|module| &module.requires) {
            add(modules, next, required);
        }
    }
    fn remove(modules: &[AppModuleValue], next: &mut Vec<ModuleID>, target: &str) {
        let Some(at) = next.iter().position(|id| id == target) else { return };
        next.remove(at);
        for module in modules.iter().filter(|module| module.requires.iter().any(|id| id == target)) {
            remove(modules, next, &module.id);
        }
    }
    let mut next = selected.to_vec();
    if on {
        add(modules, &mut next, id);
    } else {
        remove(modules, &mut next, id);
    }
    modules.iter().map(|module| module.id.clone()).filter(|id| next.contains(id)).collect()
}

#[derive(Clone)]
pub struct FeatureLook {
    pub title: String,
    pub icon: LucideIcon,
    pub description: String,
    pub needs: String,
}

impl PartialEq for FeatureLook {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title && self.description == other.description && self.needs == other.needs
    }
}

pub fn feature_look(module_id: &str, section: Option<&str>, modules: &[AppModuleValue]) -> FeatureLook {
    let module = modules.iter().find(|candidate| candidate.id == module_id);
    let tab = section.and_then(section_info);
    let title_of = |id: &str| modules.iter().find(|module| module.id == id).map_or_else(|| id.to_owned(), |module| module.title.clone());
    let needs: Vec<String> = module.map(|module| module.requires.iter().map(|id| title_of(id)).collect()).unwrap_or_default();
    let icon = tab.as_ref().map_or(Blocks as LucideIcon, |tab| tab.icon);
    FeatureLook {
        title: tab.map_or_else(|| title_of(module_id), |tab| tab.title),
        icon,
        description: module.map(|module| module.description.clone()).unwrap_or_default(),
        needs: needs.join(&t!(", ")),
    }
}

#[component]
pub fn ThemeMiniWindow(dark: bool) -> Element {
    rsx! {
        span { class: "theme-mini", "data-skin": if dark { "midnight" } else { "daylight" },
            span { class: "theme-mini-side",
                span { class: "theme-mini-dot" }
                span { class: "theme-mini-line", "data-w": "70" }
                span { class: "theme-mini-line", "data-w": "50", "data-on": "true" }
                span { class: "theme-mini-line", "data-w": "60" }
            }
            span { class: "theme-mini-body",
                span { class: "theme-mini-line", "data-w": "45", "data-strong": "true" }
                span { class: "theme-mini-line", "data-w": "90" }
                span { class: "theme-mini-line", "data-w": "75" }
                span { class: "theme-mini-pill" }
            }
        }
    }
}

#[component]
pub fn ThemePreview(#[props(into)] mode: String) -> Element {
    rsx! {
        span { class: "theme-preview", "aria-hidden": "true",
            ThemeMiniWindow { dark: mode == "dark" }
            if mode == "system" {
                span { class: "theme-preview-half", ThemeMiniWindow { dark: true } }
            }
        }
    }
}

fn mode_icon(mode: &str) -> LucideIcon {
    match mode {
        "light" => Sun,
        "dark" => Moon,
        _ => Monitor,
    }
}

#[component]
fn ModeCards(value: ThemeSettings, form: Option<SettingsFormStateValue>, on_change: EventHandler<ThemeSettings>) -> Element {
    rsx! {
        div { class: "theme-modes", role: "radiogroup", "aria-label": t!("Appearance mode"),
            for option in form.map(|form| form.theme_mode_options).unwrap_or_default() {
                ModeCard { key: "{option.value}", selected: value.mode.as_str() == option.value, mode: option.value, label: option.label, on_change }
            }
        }
    }
}

#[component]
fn ModeCard(mode: String, label: String, selected: bool, on_change: EventHandler<ThemeSettings>) -> Element {
    let Icon = mode_icon(&mode);
    let picked = ThemeMode::parse(&mode).filter(|_| !selected);
    rsx! {
        SelectableCard {
            label: label.clone(),
            is_selected: selected,
            padding: SpacingStep::S2,
            on_change: move |_| {
                if let Some(mode) = picked {
                    on_change.call(ThemeSettings { mode });
                }
            },
            VStack { gap: SpacingStep::S15,
                ThemePreview { mode }
                span { class: "theme-mode-name",
                    Icon { size: 12.0, "aria-hidden": "true" }
                    Text {
                        r#type: TextType::Supporting,
                        weight: selected.then_some(TextWeight::Medium),
                        color: selected.then_some(TextColor::Primary),
                        "{label}"
                    }
                }
            }
        }
    }
}

#[component]
pub fn ThemePicker(value: ThemeSettings, form: Option<SettingsFormStateValue>, on_change: EventHandler<ThemeSettings>) -> Element {
    rsx! {
        SettingRow {
            title: t!("Mode"),
            description: t!("System follows the Mac's appearance setting."),
            detail: rsx! { ModeCards { value, form, on_change } },
        }
    }
}

pub type Suggestions = SettingsSuggestValue;

pub fn use_suggestions(settings: Option<&Settings>) -> Suggestions {
    let local = use_query::<Suggestions>(SettingsSuggest::NAME, settings.map(|settings| SettingsSuggestArgs { modules: settings.modules.clone() }));
    let mut last = use_hook(|| CopyValue::new(Suggestions::default()));
    if let Some(data) = local.data() {
        last.set(data);
    }
    last.cloned()
}

pub fn skill_list_help() -> String {
    t!(
        "Suggestions are global skills (~/.claude/skills, ~/.agents/skills) and skills from the packs bundled with the app. For a skill not in the list (such as one in a repo's .claude), enter the name the session calls it by."
    )
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PathKind {
    Directory,
    File,
}

pub fn pick_path(kind: PathKind, current: &str, apply: impl FnMut(String) + Clone + 'static) -> Option<Element> {
    let bridge = shell::bridge()?;
    let current = current.to_owned();
    let choose = move |_| {
        let (bridge, current, mut apply) = (bridge.clone(), current.clone(), apply.clone());
        spawn(async move {
            let initial = Some(current.as_str()).filter(|path| !path.is_empty());
            let picked = match kind {
                PathKind::Directory => bridge.choose_directory(initial).await,
                PathKind::File => bridge.choose_file(initial).await,
            };
            match picked {
                Ok(Some(path)) if !path.is_empty() => apply(path),
                Ok(_) => {}
                Err(error) => web_sys::console::error_1(&error.message().into()),
            }
        });
    };
    Some(rsx! { Button { on_click: choose, {t!("Choose…")} } })
}

#[derive(Clone, PartialEq)]
pub struct Readiness {
    pub data: Option<SettingsCheckValue>,
    query: Query<SettingsCheckValue>,
}

impl Readiness {
    pub fn error(&self) -> Option<String> {
        self.query.error()
    }

    pub fn loading(&self) -> bool {
        self.query.loading()
    }

    pub fn refetch(&self) {
        self.query.refetch();
    }
}

pub fn use_readiness(settings: Option<&Settings>) -> Readiness {
    let setup = use_topic::<SettingsSetupStateValue>(topics::SettingsSetup::NAME);
    let query = use_query_with::<SettingsCheckValue>(
        SettingsCheck::NAME,
        settings.map(|settings| SettingsCheckArgs { settings: settings.clone() }),
        setup.read().clone(),
    );
    use_listener(Target::Window, "focus", false, move |_| query.refetch());
    let mut last = use_hook(|| CopyValue::new(None::<SettingsCheckValue>));
    if settings.is_none() {
        last.set(None);
    } else if let Some(data) = query.data() {
        last.set(Some(data));
    }
    Readiness { data: last.cloned(), query }
}

#[component]
pub fn ReadinessRows(items: Vec<SettingsCheckItem>, settings: Settings) -> Element {
    rsx! {
        List { density: ItemDensity::Balanced, edge: ListEdge::Flush, class: "readiness-list",
            for item in items {
                ReadinessRow { key: "{item.label}:{item.modules.join(\",\")}", item, settings: settings.clone() }
            }
        }
    }
}

#[component]
fn ReadinessRow(item: SettingsCheckItem, settings: Settings) -> Element {
    let state = item.setup.as_ref().and_then(|setup| setup.state);
    let (variant, label) = match state {
        _ if item.ok => (StatusDotVariant::Success, t!("Ready")),
        Some(SettingsSetupOfferState::Failed) => (StatusDotVariant::Error, t!("Install failed")),
        _ => (StatusDotVariant::Warning, t!("Missing")),
    };
    let actions = (item.setup.is_some() || item.command.is_some()).then(|| {
        rsx! {
            span { class: "readiness-actions",
                if let Some(offer) = item.setup.clone() {
                    SetupButton { offer }
                }
                if let Some(command) = item.command.clone() {
                    TerminalButton { settings, command }
                }
            }
        }
    });
    rsx! {
        ListItem {
            align: ItemAlign::FirstLine,
            class: "readiness-row",
            "data-ok": item.ok.to_string(),
            start_content: rsx! {
                span { class: "readiness-mark",
                    if state == Some(SettingsSetupOfferState::Running) {
                        Spinner { size: 12.0 }
                    } else {
                        StatusDot { variant, label }
                    }
                }
            },
            label: rsx! { "{item.label}" },
            description: rsx! {
                span { class: "readiness-body",
                    span { class: "selectable readiness-detail", "{item.detail}" }
                    if let Some(command) = &item.command {
                        span { class: "readiness-command",
                            code { class: "selectable", "{command}" }
                            CopyButton { text: command }
                        }
                    }
                }
            },
            end_content: actions,
        }
    }
}

#[component]
fn TerminalButton(settings: Settings, command: String) -> Element {
    let start = use_keyed_intent(SettingsTerminal::NAME, format!("settings.terminal:{command}"));
    let mut failure = use_signal(|| None::<String>);
    let label = failure().unwrap_or_else(|| t!("Opens a Terminal window to run this command. When you come back to this window, it checks again."));
    rsx! {
        Tooltip { label: rsx! { "{label}" },
            Button {
                size: Size::Sm,
                pending: start.pending,
                on_click: move |_| {
                    failure.set(None);
                    let reply = start.run::<Value>(SettingsTerminalArgs { settings: settings.clone(), command: command.clone() });
                    spawn(async move {
                        if let Err(error) = reply.await {
                            failure.set(Some(error_message(&error)));
                        }
                    });
                },
                {t!("Run in Terminal")}
            }
        }
    }
}

#[component]
fn SetupButton(offer: SettingsSetupOffer) -> Element {
    let start = use_keyed_intent(SettingsSetup::NAME, format!("settings.setup:{}", offer.id));
    let running = offer.state == Some(SettingsSetupOfferState::Running);
    rsx! {
        Tooltip { label: rsx! { "{offer.note}" },
            Button {
                size: Size::Sm,
                pending: start.pending || running,
                on_click: move |_| start.send(SettingsSetupArgs { id: offer.id }),
                {match offer.state {
                    Some(SettingsSetupOfferState::Running) => t!("Installing"),
                    Some(SettingsSetupOfferState::Failed) => t!("Try again"),
                    None => t!("Install"),
                }}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(id: &str, requires: &[&str]) -> AppModuleValue {
        AppModuleValue {
            id: id.to_owned(),
            title: id.to_uppercase(),
            requires: requires.iter().map(|id| (*id).to_owned()).collect(),
            ..AppModuleValue::default()
        }
    }

    #[test]
    fn 켜면_필요한_기능도_켜고_끄면_기대는_기능도_끈다() {
        let modules = [module("a", &[]), module("b", &["a"]), module("c", &["b"])];
        let owned = |ids: &[&str]| -> Vec<ModuleID> { ids.iter().map(|id| (*id).to_owned()).collect() };
        assert_eq!(toggled(&modules, &[], "c", true), ["a", "b", "c"]);
        assert_eq!(toggled(&modules, &owned(&["c", "a", "b"]), "a", false), Vec::<String>::new());
        assert_eq!(toggled(&modules, &owned(&["c", "a", "b"]), "c", false), ["a", "b"]);
        assert_eq!(toggled(&modules, &owned(&["a", "gone"]), "b", true), ["a", "b"]);
    }

    #[test]
    fn 기능의_이름은_탭이_먼저고_필요한_기능은_제목으로_적는다() {
        let modules = [module("a", &[]), module("b", &["a", "x"])];
        let look = feature_look("b", None, &modules);
        assert_eq!((look.title.as_str(), look.needs.as_str()), ("B", "A, x"));
        assert_eq!(feature_look("gone", None, &modules).title, "gone");
    }
}
