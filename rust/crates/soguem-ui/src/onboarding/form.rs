use dioxus::prelude::*;
use shared_base::{FeatureGroup, FeatureNode, ModuleID, category_sidebar, error_message, feature_tree, t};
use shared_protocol::onboarding::SUGGESTED_MODULES;
use shared_protocol::protocol::app::{AppModuleValue, AppStateValue, SettingsFormStateValue, SettingsOption, SettingsStateValue, SettingsSuggestValue};
use ui_base::{ElementExt, use_element, use_id, use_layout, use_topic};
use ui_kit::icons::{MessagesSquare, Palette};
use ui_kit::ui::{
    Badge, BadgeVariant, ControlSize, CrossAlign, Field, FormLayout, Grid, GridColumns, HStack, Heading, IconGlyph, ItemAlign, Layout, LayoutContent,
    LayoutFooter, LayoutHeader, LayoutHeight, List, ListEdge, ListItem, MainAlign, SelectableCard, StackItem, StackItemSize, StackWrap, Step, Stepper,
    StepperDensity, StepperIndicatorPosition, Switch, Text, TextColor, TextType, TextWeight, VStack,
};
use ui_kit::{Button, ButtonVariant, ComboField, ComboOption, Dialog, InlineError, Spinner, TextField};

use super::draft::{DraftPatch, use_draft};
use super::mark::AppMark;
use super::start::use_starter;
use crate::settings::pickers::{PathKind, ReadinessRows, ThemePicker, feature_look, pick_path, toggled, use_readiness, use_suggestions};

jskit::string_enum! {
    pub enum FormStepID { Features = "features", Values = "values", Check = "check" }
}

const FOOT_ZONE: &str = "flex-basis:0;min-width:0";

struct StepText {
    title: String,
    heading: String,
    lead: String,
}

impl FormStepID {
    fn at(index: i64) -> FormStepID {
        usize::try_from(index).ok().and_then(|index| Self::ALL.get(index).copied()).unwrap_or(FormStepID::Features)
    }

    fn index(self) -> i64 {
        self as i64
    }

    fn text(self) -> StepText {
        match self {
            FormStepID::Features => StepText {
                title: t!("Choose features"),
                heading: t!("Which features do you want to use?"),
                lead: t!("Only the features you turn on get a tab in the sidebar and run in the background. Features you leave off have no tab and don't run."),
            },
            FormStepID::Values => StepText {
                title: t!("Connect"),
                heading: t!("Check the values your chosen features use"),
                lead: t!("Values found on this Mac are already filled in. You can fill in empty fields in Settings after you start."),
            },
            FormStepID::Check => StepText {
                title: t!("Check setup"),
                heading: t!("Checking whether this Mac is ready"),
                lead: t!(
                    "You can start even if something is missing. Once you start, the app installs the knowledge search, transcription, speaker separation and document extraction models in the background."
                ),
            },
        }
    }
}

pub fn feature_groups() -> Vec<FeatureGroup> {
    feature_tree(&category_sidebar())
}

pub fn suggested_modules() -> Vec<ModuleID> {
    SUGGESTED_MODULES.iter().map(|id| (*id).into()).collect()
}

fn is_custom(choice: Option<bool>, modules: Option<&[ModuleID]>) -> bool {
    choice.unwrap_or_else(|| modules.is_some_and(|modules| modules != suggested_modules()))
}

fn step_summary(step: FormStepID, modules: usize, missing: Option<usize>) -> Option<String> {
    match step {
        FormStepID::Features if modules == 0 => Some(t!("None chosen yet")),
        FormStepID::Features => Some(t!("{modulesCount} on", modulesCount = modules)),
        FormStepID::Values => None,
        FormStepID::Check if modules == 0 => None,
        FormStepID::Check => missing.map(|missing| if missing == 0 { t!("All set") } else { t!("{missing} missing", missing = missing) }),
    }
}

fn any_on(modules: &[ModuleID], ids: &[&str]) -> bool {
    ids.iter().any(|id| modules.iter().any(|module| module == id))
}

pub(super) fn combo_options(options: &[SettingsOption]) -> Vec<ComboOption> {
    options
        .iter()
        .map(|option| ComboOption {
            value: option.value.clone(),
            detail: option.detail.clone(),
            group: option.group.clone(),
            recommended: option.recommended.unwrap_or_default(),
        })
        .collect()
}

pub(super) fn pick_start(kind: PathKind, value: &str) -> String {
    if kind == PathKind::File && !value.starts_with('/') { String::new() } else { value.to_owned() }
}

#[component]
pub fn OnboardingForm(app: AppStateValue, on_chat: Option<EventHandler<()>>, chat_note: Option<String>, initial_step: Option<FormStepID>) -> Element {
    let form = use_topic::<SettingsFormStateValue>("settings.form");
    let drafted = use_draft();
    let mut step = use_signal(|| initial_step.map_or(0, FormStepID::index));
    let mut forward = use_signal(|| true);
    let mut custom_choice = use_signal(|| None::<bool>);
    let mut error = use_signal(|| None::<String>);
    let mut theme_open = use_signal(|| false);
    let starter = use_starter();
    let starting = starter.starting;
    let suggest = use_suggestions(drafted.draft.as_ref());
    let readiness = use_readiness(drafted.draft.as_ref());
    let scroll = use_element();
    use_layout(step(), move || {
        if let Some(node) = scroll.get() {
            node.set_scroll_y(0.0);
        }
    });

    let none = drafted.draft.as_ref().is_some_and(|draft| draft.modules.is_empty());
    let go = use_callback(move |next: i64| {
        if next > 0 && none {
            return;
        }
        forward.set(next > *step.peek());
        step.set(next);
    });
    let busy = starter.pending || starting;
    let start = use_callback(move |()| {
        error.set(None);
        let answer = starter.start();
        spawn(async move {
            if let Err(reason) = answer.await {
                error.set(Some(error_message(reason)));
            }
        });
    });
    let change = drafted.change;
    let close_theme = use_callback(move |()| theme_open.set(false));
    let Some(draft) = drafted.draft else {
        return rsx! {
            div { class: "ob-page ob-loading", Spinner {} }
        };
    };

    let custom = is_custom(custom_choice(), Some(&draft.modules));
    let current = FormStepID::at(step());
    let last = current == FormStepID::Check;
    let check_error = readiness.error();
    let items = readiness.data.map(|check| check.items);
    let missing = items.as_ref().map(|items| items.iter().filter(|item| !item.ok).count());
    let count = draft.modules.len();
    let problem = error().or(drafted.error);
    let StepText { heading, lead, .. } = current.text();
    let body = match current {
        FormStepID::Features => rsx! {
            FeaturesStep {
                modules: app.modules.clone(),
                value: draft.modules.clone(),
                custom,
                on_custom: move |next: bool| {
                    custom_choice.set(Some(next));
                    if !next {
                        change.call(DraftPatch { modules: Some(suggested_modules()), ..DraftPatch::default() });
                    }
                },
                on_change: move |modules| change.call(DraftPatch { modules: Some(modules), ..DraftPatch::default() }),
            }
        },
        FormStepID::Values => rsx! { ValuesStep { draft: draft.clone(), suggest, change } },
        FormStepID::Check => rsx! {
            Group { title: t!("Setup status"),
                match (items, check_error) {
                    (None, Some(error)) => rsx! { Note { "{error}" } },
                    (None, None) => rsx! { Spinner { size: 14 } },
                    (Some(items), _) if items.is_empty() => rsx! { Note { {t!("The features you chose need nothing extra.")} } },
                    (Some(items), _) => rsx! {
                        Note {
                            match missing {
                                Some(0) | None => t!("Everything is ready ({itemsCount, plural, one {# item} other {# items}}).", itemsCount = items.len()),
                                Some(missing) => t!("{missing} of {itemsCount} missing. Use the button at the end of a row to fill it in right there.", missing = missing, itemsCount = items.len()),
                            }
                        }
                        ReadinessRows { items, settings: draft.clone() }
                    },
                }
            }
        },
    };
    let next_title = none.then(|| t!("Turn on at least one feature."));

    rsx! {
        Layout {
            height: LayoutHeight::Fill,
            content_width: 720,
            padding: 5,
            default_has_dividers: true,
            class: "ob-page",
            header: rsx! {
                LayoutHeader { has_divider: false, class: "ob-head",
                    VStack { gap: 4,
                        HStack { gap: 3, v_align: CrossAlign::Center,
                            AppMark { size: 28 }
                            StackItem { size: StackItemSize::Fill,
                                VStack { gap: 0.5,
                                    Heading { level: 1, {t!("First-time setup")} }
                                    if let Some(note) = chat_note {
                                        Note { "{note}" }
                                    }
                                }
                            }
                            Button { variant: ButtonVariant::Ghost, on_click: move |_| theme_open.set(true),
                                Palette { size: 16 }
                                {t!("Appearance")}
                            }
                            if let Some(on_chat) = on_chat {
                                Button { on_click: move |_| on_chat.call(()),
                                    MessagesSquare { size: 16 }
                                    {t!("Set up by chat")}
                                }
                            }
                        }
                        Stepper {
                            active_step: step(),
                            on_step_click: go,
                            label: t!("Setup steps"),
                            density: StepperDensity::Balanced,
                            indicator_position: StepperIndicatorPosition::OnTrack,
                            for each in FormStepID::ALL.iter().copied() {
                                Step {
                                    key: "{each}",
                                    step: each.index(),
                                    label: each.text().title,
                                    description: step_summary(each, count, missing),
                                    is_disabled: each != FormStepID::Features && none,
                                }
                            }
                        }
                    }
                }
            },
            content: rsx! {
                LayoutContent { reference: scroll,
                    VStack { gap: 4,
                        if let Some(message) = app.error.filter(|message| !message.is_empty()) {
                            InlineError { message }
                        }
                        for (id, body) in [(current, body)] {
                            div { key: "{id}", class: "ob-step", "data-direction": if forward() { "forward" } else { "back" },
                                VStack { gap: 6,
                                    VStack { gap: 1,
                                        Heading { level: 2, class: "ob-keep", "{heading}" }
                                        Note { "{lead}" }
                                    }
                                    {body}
                                }
                            }
                        }
                    }
                }
            },
            footer: rsx! {
                LayoutFooter {
                    HStack { gap: 3, v_align: CrossAlign::Center,
                        StackItem { size: StackItemSize::Fill, style: FOOT_ZONE,
                            if let Some(problem) = problem {
                                Text { r#type: TextType::Supporting, r#as: "div", class: "selectable ob-problem", "{problem}" }
                            } else {
                                Note {
                                    if last {
                                        {t!("Change the remaining values, such as skills, instructions and transcription language, in Settings after you start.")}
                                    } else {
                                        {t!("You can change everything you choose later in Settings.")}
                                    }
                                }
                            }
                        }
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true,
                            {(step() + 1).to_string()}
                            " / "
                            {FormStepID::ALL.len().to_string()}
                        }
                        StackItem { size: StackItemSize::Fill, style: FOOT_ZONE,
                            HStack { gap: 2, h_align: MainAlign::End,
                                if step() > 0 {
                                    Button { disabled: starting, on_click: move |_| go.call(step() - 1), {t!("Back")} }
                                }
                                if last {
                                    Button { variant: ButtonVariant::Primary, disabled: none || starting, pending: busy, on_click: move |_| start.call(()),
                                        if busy { {t!("Starting…")} } else { {t!("Start")} }
                                    }
                                } else {
                                    Button { variant: ButtonVariant::Primary, disabled: none, title: next_title, on_click: move |_| go.call(step() + 1), {t!("Next")} }
                                }
                            }
                        }
                    }
                }
            },
        }
        Dialog {
            open: theme_open(),
            on_close: close_theme,
            title: t!("Appearance"),
            width: 480,
            actions: rsx! {
                Button { variant: ButtonVariant::Primary, on_click: move |_| close_theme.call(()), {t!("Close")} }
            },
            div { class: "dialog-form",
                ThemePicker {
                    value: draft.theme,
                    form: form(),
                    on_change: move |theme| change.call(DraftPatch { theme: Some(theme), ..DraftPatch::default() }),
                }
            }
        }
    }
}

#[component]
pub(super) fn Note(children: Element) -> Element {
    rsx! {
        Text { r#type: TextType::Supporting, color: TextColor::Secondary, r#as: "div", class: "ob-keep", {children} }
    }
}

#[component]
fn Group(title: String, children: Element) -> Element {
    rsx! {
        VStack { r#as: "section", gap: 2,
            Text { r#as: "h3", r#type: TextType::Supporting, weight: TextWeight::Medium, color: TextColor::Tertiary, class: "m-0", "{title}" }
            {children}
        }
    }
}

#[component]
fn FeaturesStep(
    modules: Vec<AppModuleValue>,
    value: Vec<ModuleID>,
    custom: bool,
    on_custom: EventHandler<bool>,
    on_change: EventHandler<Vec<ModuleID>>,
) -> Element {
    let groups = feature_groups();
    let suggested: Vec<_> = SUGGESTED_MODULES
        .iter()
        .map(|id| {
            let section = groups.iter().flat_map(|group| &group.features).find(|feature| feature.module == *id).and_then(|feature| feature.section.as_deref());
            (*id, feature_look(id, section, &modules))
        })
        .collect();
    let count = modules.len();
    let flip = {
        let (modules, value) = (modules.clone(), value.clone());
        use_callback(move |(id, next): (ModuleID, bool)| on_change.call(toggled(&modules, &value, &id, next)))
    };
    rsx! {
        Grid { columns: GridColumns::min_width(260.0), gap: 3, role: "group", "aria-label": t!("How to choose features"),
            SelectableCard { label: t!("Recommended set"), is_selected: !custom, padding: 4, on_change: move |_| on_custom.call(false),
                VStack { gap: 2,
                    VStack { gap: 0.5,
                        Text { r#type: TextType::Label, {t!("Recommended set")} }
                        Note { {t!("Turns on only the features that work right away without outside accounts.")} }
                    }
                    HStack { gap: 1, wrap: StackWrap::Wrap,
                        for (id, look) in &suggested {
                            {
                                let Icon = look.icon;
                                rsx! {
                                    Badge { key: "{id}", variant: BadgeVariant::Neutral, icon: rsx! { Icon { size: 12 } }, label: look.title.clone() }
                                }
                            }
                        }
                    }
                }
            }
            SelectableCard { label: t!("Pick your own"), is_selected: custom, padding: 4, on_change: move |_| on_custom.call(true),
                VStack { gap: 0.5,
                    Text { r#type: TextType::Label, {t!("Pick your own")} }
                    Note { {t!("Choose from {modulesCount} features, from sessions, meetings and wiki to developer tools.", modulesCount = count)} }
                }
            }
        }
        if custom {
            for group in groups {
                Group { key: "{group.id}", title: group.title,
                    List { edge: ListEdge::Flush,
                        for feature in group.features {
                            FeatureItem { key: "{feature.module}", feature, modules: modules.clone(), value: value.clone(), on_flip: flip }
                        }
                    }
                }
            }
        } else {
            Group { title: t!("Features to turn on"),
                List { edge: ListEdge::Flush,
                    for (id, look) in suggested {
                        FeatureRow { key: "{id}", icon: IconGlyph(look.icon), title: look.title, description: rsx! { "{look.description}" } }
                    }
                }
            }
        }
    }
}

#[component]
fn FeatureRow(
    icon: Option<IconGlyph>,
    title: String,
    description: Element,
    #[props(default = true)] checked: bool,
    #[props(default = false)] disabled: bool,
    on_flip: Option<EventHandler<bool>>,
) -> Element {
    let switch_id = use_id();
    let label = if on_flip.is_some() {
        rsx! {
            label { r#for: "{switch_id}", class: "ob-feature-label", "{title}" }
        }
    } else {
        rsx! { "{title}" }
    };
    let end = on_flip.map(|on_flip| {
        rsx! {
            Switch { id: "{switch_id}", size: ControlSize::Sm, label: title, is_label_hidden: true, value: checked, is_disabled: disabled, on_change: on_flip }
        }
    });
    rsx! {
        ListItem {
            class: "ob-feature",
            "data-on": if checked { "true" } else { "false" },
            align: ItemAlign::FirstLine,
            start_content: rsx! {
                span { class: "ob-feature-icon",
                    if let Some(IconGlyph(Icon)) = icon {
                        Icon { size: 16, "aria-hidden": "true" }
                    }
                }
            },
            label,
            description: rsx! {
                span { class: "ob-keep", {description} }
            },
            end_content: end,
        }
    }
}

#[component]
pub fn FeatureItem(
    feature: FeatureNode,
    modules: Vec<AppModuleValue>,
    value: Vec<ModuleID>,
    on_flip: EventHandler<(ModuleID, bool)>,
    note: Option<String>,
    #[props(default = false)] disabled: bool,
) -> Element {
    let look = feature_look(&feature.module, feature.section.as_deref(), &modules);
    let checked = value.contains(&feature.module);
    let module = feature.module;
    rsx! {
        FeatureRow {
            icon: IconGlyph(look.icon),
            title: look.title,
            checked,
            disabled,
            description: rsx! {
                "{look.description}"
                if !look.needs.is_empty() {
                    {t!(" Also turns on {needs}.", needs = look.needs)}
                }
                if let Some(note) = note {
                    span { class: "ob-feature-note", "{note}" }
                }
            },
            on_flip: move |next| on_flip.call((module.clone(), next)),
        }
        for id in feature.children {
            {
                let child = feature_look(&id, None, &modules);
                rsx! {
                    FeatureRow {
                        key: "{id}",
                        title: child.title,
                        description: rsx! { "{child.description}" },
                        checked: value.contains(&id),
                        disabled,
                        on_flip: move |next| on_flip.call((id.clone(), next)),
                    }
                }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
enum EntryInput {
    Combo { placeholder: &'static str, options: Vec<ComboOption> },
    Text,
    Secret,
}

#[component]
fn Entry(
    label: String,
    hint: String,
    help: Option<String>,
    input: EntryInput,
    value: String,
    pick: Option<PathKind>,
    on_change: EventHandler<String>,
) -> Element {
    let id = use_id();
    let picker = pick.and_then(|kind| pick_path(kind, &pick_start(kind, &value), move |path| on_change.call(path)));
    rsx! {
        Field { label: label.clone(), input_id: "{id}", description: rsx! { "{hint}" }, label_tooltip: help,
            HStack { gap: 2, v_align: CrossAlign::Center, class: "ob-entry",
                match input {
                    EntryInput::Combo { placeholder, options } => rsx! { ComboField { id: "{id}", placeholder, value, options, on_change } },
                    EntryInput::Text => rsx! { TextField { id: "{id}", aria_label: label, value, on_change } },
                    EntryInput::Secret => rsx! { TextField { id: "{id}", aria_label: label, r#type: "password", auto_complete: "off", value, on_change } },
                }
                {picker}
            }
        }
    }
}

#[component]
fn ValuesStep(draft: SettingsStateValue, suggest: SettingsSuggestValue, change: Callback<DraftPatch>) -> Element {
    let on = |ids: &[&str]| any_on(&draft.modules, ids);
    let agents = on(&["sessions", "meetings"]);
    let vault = on(&["wiki"]);
    let repo = on(&["sessions"]);
    let calendar = on(&["calendar"]);
    rsx! {
        if !(agents || vault || repo || calendar) {
            Note { {t!("The features you chose need no values. Go on to the next step.")} }
        }
        if agents {
            Group { title: t!("Agents"),
                FormLayout {
                    Entry {
                        label: t!("claude path"),
                        hint: t!("Sessions and meeting summaries use this executable."),
                        help: t!("A bare name may not be found on the GUI app's PATH. Enter an absolute path. You only need one of Claude Code and Antigravity."),
                        input: EntryInput::Combo { placeholder: "claude", options: combo_options(&suggest.claude_executable) },
                        value: draft.claude_executable,
                        pick: PathKind::File,
                        on_change: move |path| change.call(DraftPatch { claude_executable: Some(path), ..DraftPatch::default() }),
                    }
                    Entry {
                        label: t!("agy path"),
                        hint: t!("Choosing an Antigravity model uses this executable. Leave empty if you don't have it."),
                        help: t!("A bare name may not be found on the GUI app's PATH. Enter an absolute path."),
                        input: EntryInput::Combo { placeholder: "agy", options: combo_options(&suggest.agy_executable) },
                        value: draft.agy_executable,
                        pick: PathKind::File,
                        on_change: move |path| change.call(DraftPatch { agy_executable: Some(path), ..DraftPatch::default() }),
                    }
                }
            }
        }
        if vault || repo {
            Group { title: t!("Folders"),
                FormLayout {
                    if vault {
                        Entry {
                            label: t!("vault folder"),
                            hint: t!("The folder the wiki tab reads."),
                            help: t!("Leave empty to use llm-wiki in the soguem repo."),
                            input: EntryInput::Text,
                            value: draft.vault_path,
                            pick: PathKind::Directory,
                            on_change: move |path| change.call(DraftPatch { vault_path: Some(path), ..DraftPatch::default() }),
                        }
                    }
                    if repo {
                        Entry {
                            label: t!("soguem repo"),
                            hint: t!("The new session menu offers the folders next to this repo. You can leave it empty."),
                            input: EntryInput::Text,
                            value: draft.soguem_repo_path,
                            pick: PathKind::Directory,
                            on_change: move |path| change.call(DraftPatch { soguem_repo_path: Some(path), ..DraftPatch::default() }),
                        }
                    }
                }
            }
        }
        if calendar {
            Group { title: t!("Calendar"),
                FormLayout {
                    Entry {
                        label: t!("Calendar ICS URL"),
                        hint: t!("The calendar tab reads this feed."),
                        input: EntryInput::Secret,
                        value: draft.calendar_ics_url,
                        on_change: move |url| change.call(DraftPatch { calendar_ics_url: Some(url), ..DraftPatch::default() }),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(names: &[&str]) -> Vec<ModuleID> {
        names.iter().map(|name| (*name).into()).collect()
    }

    #[test]
    fn 단계는_번호와_이름이_서로_맞는다() {
        for (index, step) in FormStepID::ALL.iter().enumerate() {
            assert_eq!(step.index(), index as i64);
            assert_eq!(FormStepID::at(index as i64), *step);
        }
        assert_eq!(FormStepID::at(-1), FormStepID::Features);
    }

    #[test]
    fn 고른_적이_없으면_추천과_다른_묶음만_직접_고르기로_본다() {
        assert!(!is_custom(None, None));
        assert!(!is_custom(None, Some(&suggested_modules())));
        assert!(is_custom(None, Some(&ids(&["sessions"]))));
        assert!(is_custom(None, Some(&ids(&["wiki", "meetings", "sessions"]))));
        assert!(is_custom(Some(true), Some(&suggested_modules())));
        assert!(!is_custom(Some(false), Some(&ids(&["sessions"]))));
    }

    #[test]
    fn 단계_요약은_켠_수와_빠진_수를_말한다() {
        assert_eq!(step_summary(FormStepID::Features, 0, None).as_deref(), Some("None chosen yet"));
        assert_eq!(step_summary(FormStepID::Features, 3, None).as_deref(), Some("3 on"));
        assert_eq!(step_summary(FormStepID::Values, 3, Some(1)), None);
        assert_eq!(step_summary(FormStepID::Check, 3, None), None);
        assert_eq!(step_summary(FormStepID::Check, 0, Some(0)), None);
        assert_eq!(step_summary(FormStepID::Check, 3, Some(0)).as_deref(), Some("All set"));
        assert_eq!(step_summary(FormStepID::Check, 3, Some(2)).as_deref(), Some("2 missing"));
    }

    #[test]
    fn 파일_고르기는_절대_경로에서만_이어_연다() {
        assert_eq!(pick_start(PathKind::File, "claude"), "");
        assert_eq!(pick_start(PathKind::File, "/bin/claude"), "/bin/claude");
        assert_eq!(pick_start(PathKind::Directory, "~/vault"), "~/vault");
    }

    #[test]
    fn 값을_묻는_기능이_하나라도_켜졌는지_본다() {
        assert!(any_on(&ids(&["wiki", "git"]), &["sessions", "wiki"]));
        assert!(!any_on(&ids(&["git"]), &["sessions", "meetings"]));
        assert!(!any_on(&[], &["sessions"]));
    }
}
