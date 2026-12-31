use shared_base::{LOCALES, MODULE_IDS};
use shared_protocol::{DEFAULT_LOCAL_MODEL_URL, SettingsOption};
use ui_base::prelude::*;
use ui_kit::icons::{Layers, PanelLeft, Settings2};
use ui_kit::{ComboField, ComboOption, ProblemRow, Select, SelectOption, Size, TextField};

use super::group::{ControlWidth, SettingRow, SettingsGroup};
use super::page::{GENERAL_PAGE_IDS, PageContext, PageID, SettingsPatch, enabled, uses_agents};
use super::pickers::{PathKind, ThemePicker, pick_path, skill_list_help};
use super::sidebar_editor::SidebarEditor;
use super::update::UpdateCard;

#[derive(Clone)]
pub struct GeneralPage {
    pub id: PageID,
    pub title: String,
    pub icon: LucideIcon,
    pub lead: String,
}

pub fn general_pages() -> Vec<GeneralPage> {
    let page = |id: &str, title: String, icon: LucideIcon, lead: String| GeneralPage { id: id.to_owned(), title, icon, lead };
    vec![
        page("general", t!("General"), Settings2, t!("Updates, language and appearance for this install.")),
        page(
            "sidebar",
            t!("Sidebar"),
            PanelLeft,
            t!(
                "Drag groups and tabs to change their order and grouping. Tabs appear at the top of the sidebar in this order. Turn tabs on and off under Features in the settings list."
            ),
        ),
        page("common", t!("Shared"), Layers, t!("Values that several features use together.")),
    ]
}

fn absolute_path_help() -> String {
    t!("A bare name may not be found on the GUI app's PATH. Enter an absolute path.")
}

pub fn is_page(id: &str) -> bool {
    GENERAL_PAGE_IDS.contains(&id) || MODULE_IDS.iter().any(|module| *module == id)
}

fn combo_options(options: &[SettingsOption]) -> Vec<ComboOption> {
    let option = |option: &SettingsOption| ComboOption {
        value: option.value.clone(),
        detail: option.detail.clone(),
        group: option.group.clone(),
        recommended: option.recommended.unwrap_or(false),
    };
    options.iter().map(option).collect()
}

fn absolute(path: &str) -> &str {
    if path.starts_with('/') { path } else { "" }
}

macro_rules! set {
    ($change:expr, $field:ident) => {
        move |value| $change.call(SettingsPatch { $field: Some(value), ..SettingsPatch::default() })
    };
}

pub fn general_body(id: &str, page: &PageContext) -> Option<Element> {
    match id {
        "general" => Some(general(page)),
        "sidebar" => Some(sidebar(page)),
        "common" => Some(common(page)),
        _ => None,
    }
}

fn general(page: &PageContext) -> Element {
    let PageContext { settings, change, form, .. } = page;
    let change = *change;
    let locales: Vec<_> = LOCALES.iter().map(|&locale| SelectOption::new(locale, locale.name())).collect();
    rsx! {
        UpdateCard {}
        SettingsGroup { title: t!("Language"),
            SettingRow {
                title: t!("App language"),
                width: ControlWidth::Field,
                description: t!("Applies to the Mac app and the phone app. The window reloads after you save."),
                control: rsx! {
                    Select {
                        size: Size::Sm,
                        label: t!("App language"),
                        value: settings.locale,
                        options: locales,
                        on_change: set!(change, locale),
                    }
                },
            }
        }
        SettingsGroup { title: t!("Appearance"),
            ThemePicker { value: settings.theme, form: form.clone(), on_change: set!(change, theme) }
        }
    }
}

fn sidebar(page: &PageContext) -> Element {
    let PageContext { settings, change, .. } = page;
    let change = *change;
    rsx! {
        SettingsGroup {
            title: t!("Groups and tabs"),
            description: t!("Sessions are a list in the sidebar, not a tab, and Settings stays in a fixed place. Tabs of features that are off are not listed here either."),
            SidebarEditor { value: settings.sidebar.clone(), modules: settings.modules.clone(), on_change: set!(change, sidebar) }
        }
    }
}

fn common(page: &PageContext) -> Element {
    let PageContext { settings, change, app, suggest, .. } = page;
    let change = *change;
    let vault_field = enabled(settings, &["wiki"]);
    let notice = app.as_ref().and_then(|app| app.vault_notice.clone()).filter(|notice| !notice.is_empty());
    let notice = notice.map(|notice| rsx! { ProblemRow { label: "vault", "{notice}" } });
    let (repo_notice, vault_notice) = if vault_field { (None, notice) } else { (notice, None) };
    rsx! {
        SettingsGroup { title: t!("Folders"),
            SettingRow {
                title: t!("soguem repo"),
                description: t!("The new session menu offers the folders next to this repo. Skill packs come from the app bundle."),
                help: t!("Without a separate vault folder, this repo's llm-wiki is used."),
                detail: rsx! {
                    TextField { value: settings.soguem_repo_path.clone(), on_change: set!(change, soguem_repo_path) }
                    {pick_path(PathKind::Directory, &settings.soguem_repo_path, set!(change, soguem_repo_path))}
                },
                notice: repo_notice,
            }
            if vault_field {
                SettingRow {
                    title: t!("vault folder"),
                    description: t!("The folder the wiki reads. Leave empty to use llm-wiki in the soguem repo."),
                    help: t!("On a machine without the soguem repo, enter it here."),
                    detail: rsx! {
                        TextField { placeholder: t!("llm-wiki in the soguem repo"), value: settings.vault_path.clone(), on_change: set!(change, vault_path) }
                        {pick_path(PathKind::Directory, &settings.vault_path, set!(change, vault_path))}
                    },
                    notice: vault_notice,
                }
            }
        }
        if uses_agents(settings) {
            SettingsGroup { title: "Claude",
                SettingRow {
                    title: t!("claude path"),
                    description: t!("Sessions and meeting summaries that use a Claude model run this executable."),
                    help: absolute_path_help(),
                    detail: rsx! {
                        ComboField {
                            placeholder: "claude",
                            value: settings.claude_executable.clone(),
                            options: combo_options(&suggest.claude_executable),
                            on_change: set!(change, claude_executable),
                        }
                        {pick_path(PathKind::File, absolute(&settings.claude_executable), set!(change, claude_executable))}
                    },
                }
                SettingRow {
                    title: t!("Voice skill"),
                    description: t!("Leave empty to skip the voice step."),
                    width: ControlWidth::Field,
                    help: format!("{} {}", t!("The skill that defines your writing voice. Writing wiki pages calls this skill."), skill_list_help()),
                    control: rsx! {
                        ComboField {
                            size: Size::Sm,
                            placeholder: t!("Skill name"),
                            value: settings.voice_skill.clone(),
                            options: combo_options(&suggest.skills),
                            on_change: set!(change, voice_skill),
                        }
                    },
                }
            }
            SettingsGroup { title: "Antigravity",
                SettingRow {
                    title: t!("agy path"),
                    description: t!("Sessions and meeting summaries that use an Antigravity model run this executable. Leave empty if you don't have it."),
                    help: absolute_path_help(),
                    detail: rsx! {
                        ComboField {
                            placeholder: "agy",
                            value: settings.agy_executable.clone(),
                            options: combo_options(&suggest.agy_executable),
                            on_change: set!(change, agy_executable),
                        }
                        {pick_path(PathKind::File, absolute(&settings.agy_executable), set!(change, agy_executable))}
                    },
                }
            }
            SettingsGroup { title: t!("Local model"),
                SettingRow {
                    title: t!("Model server address"),
                    description: t!("The address of an OpenAI-compatible server such as llama-server, Ollama or LM Studio. Sessions that use a local model talk to it."),
                    detail: rsx! {
                        TextField { placeholder: DEFAULT_LOCAL_MODEL_URL, value: settings.local_model_url.clone(), on_change: set!(change, local_model_url) }
                    },
                }
                SettingRow {
                    title: t!("Launch command"),
                    description: t!(
                        "The executable that starts the model server. soguem runs it when the address doesn't answer, and stops a server it started after 10 idle minutes. Leave empty to turn local models off."
                    ),
                    help: absolute_path_help(),
                    detail: rsx! {
                        TextField { placeholder: t!("Executable path"), value: settings.local_executable.clone(), on_change: set!(change, local_executable) }
                        {pick_path(PathKind::File, absolute(&settings.local_executable), set!(change, local_executable))}
                    },
                }
            }
        }
    }
}
