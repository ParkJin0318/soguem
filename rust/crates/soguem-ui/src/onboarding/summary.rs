use dioxus::prelude::*;
use shared_base::{ModuleID, error_message, t, tc};
use shared_protocol::models::ThemeSettings;
use shared_protocol::onboarding::missing_readiness;
use shared_protocol::protocol::app::{AppStateValue, SettingsCheckItem, SettingsFormStateValue, SettingsStateValue};
use shared_protocol::protocol::onboarding::{OnboardingChecklistRow, OnboardingChecklistState};
use ui_base::use_topic;
use ui_kit::icons::{CircleAlert, CircleCheck, CircleDashed};
use ui_kit::ui::{
    Badge, BadgeVariant, CrossAlign, HStack, Heading, ItemAlign, ItemDensity, List, ListEdge, ListItem, StackItem, StackItemSize, StackWrap, Text, TextColor,
    TextJustify, TextType, VStack,
};
use ui_kit::{Button, ButtonVariant, Dialog, InlineError, Size, Spinner};

use super::form::{FormStepID, Note, feature_groups};
use super::start::use_starter;
use crate::settings::pickers::{ReadinessRows, ThemePicker, feature_look, use_readiness};

jskit::string_enum! {
    pub enum MarkState { Filled = "filled", Empty = "empty", Idle = "idle" }
}

fn state_text(state: OnboardingChecklistState) -> String {
    match state {
        OnboardingChecklistState::Filled => t!("Filled"),
        OnboardingChecklistState::Empty => t!("Empty"),
        OnboardingChecklistState::Optional => t!("Left empty"),
        OnboardingChecklistState::Fallback => t!("Default"),
    }
}

fn mark_of(state: OnboardingChecklistState) -> MarkState {
    match state {
        OnboardingChecklistState::Filled => MarkState::Filled,
        OnboardingChecklistState::Empty => MarkState::Empty,
        OnboardingChecklistState::Optional | OnboardingChecklistState::Fallback => MarkState::Idle,
    }
}

fn row_note(row: &OnboardingChecklistRow) -> String {
    match &row.note {
        Some(note) => note.clone(),
        None if row.value.is_none() || row.state != OnboardingChecklistState::Filled => state_text(row.state),
        None => String::new(),
    }
}

fn empty_rows(rows: &[OnboardingChecklistRow]) -> usize {
    rows.iter().filter(|row| row.state == OnboardingChecklistState::Empty).count()
}

fn readiness_text(items: &[SettingsCheckItem]) -> String {
    let machine = items.iter().filter(|item| item.field.is_none()).count();
    let missing = missing_readiness(items).len();
    match (machine, missing) {
        (0, _) => t!("Nothing extra is needed."),
        (_, 0) => t!("Everything is ready ({machineCount, plural, one {# item} other {# items}}).", machineCount = machine),
        _ => t!("{missingCount} of {machineCount} missing.", missingCount = missing, machineCount = machine),
    }
}

fn mode_label(form: Option<&SettingsFormStateValue>, mode: &str) -> String {
    form.and_then(|form| form.theme_mode_options.iter().find(|option| option.value == mode)).map_or_else(|| mode.to_owned(), |option| option.label.clone())
}

#[component]
fn StateMark(state: MarkState) -> Element {
    let class = "ob-state-mark";
    match state {
        MarkState::Filled => rsx! { CircleCheck { size: 16, class, "data-state": "filled", "aria-hidden": "true" } },
        MarkState::Empty => rsx! { CircleAlert { size: 16, class, "data-state": "empty", "aria-hidden": "true" } },
        MarkState::Idle => rsx! { CircleDashed { size: 16, class, "data-state": "idle", "aria-hidden": "true" } },
    }
}

#[component]
pub fn ChecklistRows(rows: Vec<OnboardingChecklistRow>) -> Element {
    rsx! {
        List { density: ItemDensity::Compact, edge: ListEdge::Flush, class: "ob-checklist",
            for row in rows {
                ListItem {
                    key: "{row.field}",
                    align: ItemAlign::FirstLine,
                    start_content: rsx! { StateMark { state: mark_of(row.state) } },
                    label: rsx! {
                        span { class: "truncate", title: (!row.uses.is_empty()).then(|| t!("Used by: {uses}", uses = &row.uses)), "{row.label}" }
                    },
                    description: rsx! {
                        ChecklistValue { row }
                    },
                }
            }
        }
    }
}

#[component]
fn ChecklistValue(row: OnboardingChecklistRow) -> Element {
    let note = row_note(&row);
    rsx! {
        span { class: "ob-check-value", "data-state": row.state.as_str(),
            if let Some(value) = &row.value {
                span { class: "mono selectable ob-check-text", "{value}" }
            }
            if !note.is_empty() {
                span { class: "ob-check-note", "{note}" }
            }
        }
    }
}

#[component]
pub fn ModuleChips(app: AppStateValue, modules: Vec<ModuleID>) -> Element {
    let groups = feature_groups();
    rsx! {
        HStack { gap: 1, wrap: StackWrap::Wrap, class: "ob-chips",
            for id in modules {
                {
                    let section = groups.iter().flat_map(|group| &group.features).find(|feature| feature.module == id).and_then(|feature| feature.section.as_deref());
                    let look = feature_look(&id, section, &app.modules);
                    let Icon = look.icon;
                    rsx! {
                        Badge { key: "{id}", variant: BadgeVariant::Neutral, icon: rsx! { Icon { size: 12 } }, label: look.title }
                    }
                }
            }
        }
    }
}

#[component]
fn Part(title: String, trailing: Option<Element>, children: Element) -> Element {
    rsx! {
        VStack { r#as: "section", gap: 2,
            HStack { gap: 2, v_align: CrossAlign::Center, class: "ob-part-head",
                StackItem { size: StackItemSize::Fill,
                    Heading { level: 4, accessibility_level: 3, "{title}" }
                }
                {trailing}
            }
            {children}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum SummaryDialog {
    Readiness,
    Theme,
}

#[component]
pub fn SetupSummary(
    app: AppStateValue,
    draft: SettingsStateValue,
    checklist: Vec<OnboardingChecklistRow>,
    on_form: EventHandler<FormStepID>,
    on_theme: EventHandler<ThemeSettings>,
) -> Element {
    let readiness = use_readiness(Some(&draft));
    let form = use_topic::<SettingsFormStateValue>("settings.form");
    let starter = use_starter();
    let mut failure = use_signal(|| None::<String>);
    let mut dialog = use_signal(|| None::<SummaryDialog>);
    let close = use_callback(move |()| dialog.set(None));
    let items = readiness.data.as_ref().map(|check| check.items.clone()).unwrap_or_default();
    let requirements = readiness.data.as_ref().map(|check| readiness_text(&check.items));
    let empty = empty_rows(&checklist);
    let mode = mode_label(form.read().as_ref(), draft.theme.mode.as_str());
    let count = draft.modules.len();
    let none = count == 0;
    let busy = starter.pending || starter.starting;
    let stopped = none || starter.starting;
    let begin = use_callback(move |()| {
        failure.set(None);
        let answer = starter.start();
        spawn(async move {
            if let Err(error) = answer.await {
                failure.set(Some(error_message(error)));
            }
        });
    });
    let view = (!items.is_empty()).then(|| {
        rsx! {
            Button { variant: ButtonVariant::Link, size: Size::Sm, on_click: move |_| dialog.set(Some(SummaryDialog::Readiness)), {t!("View")} }
        }
    });
    rsx! {
        VStack { r#as: "aside", height: "100%", class: "ob-summary", "aria-label": t!("Setup summary"),
            StackItem { size: StackItemSize::Fill, class: "ob-summary-scroll",
                VStack { gap: 6, padding: 4,
                    VStack { gap: 0.5,
                        Heading { level: 3, accessibility_level: 2, {t!("Setup summary")} }
                        Note { {t!("What you choose in the conversation collects here")} }
                    }
                    Part {
                        title: t!("Features to turn on ({modulesCount})", modulesCount = count),
                        trailing: rsx! {
                            Button { variant: ButtonVariant::Link, size: Size::Sm, on_click: move |_| on_form.call(FormStepID::Features), {tc!("onboarding", "Edit")} }
                        },
                        if none {
                            Note { {t!("No features turned on yet.")} }
                        } else {
                            ModuleChips { app, modules: draft.modules.clone() }
                        }
                    }
                    if !checklist.is_empty() {
                        Part {
                            title: t!("Connections"),
                            trailing: rsx! {
                                Button { variant: ButtonVariant::Link, size: Size::Sm, on_click: move |_| on_form.call(FormStepID::Values), {t!("Edit in form")} }
                            },
                            ChecklistRows { rows: checklist }
                            if empty > 0 {
                                Note {
                                    {t!("You can fill in the {empty, plural, one {# empty field} other {# empty fields}} in Settings after you start.", empty = empty)}
                                }
                            }
                        }
                    }
                    Part { title: t!("Requirements"), trailing: view,
                        if let Some(text) = requirements {
                            Note { "{text}" }
                        } else {
                            Spinner { size: 12 }
                        }
                    }
                    Part {
                        title: t!("Appearance"),
                        trailing: rsx! {
                            Button { variant: ButtonVariant::Link, size: Size::Sm, on_click: move |_| dialog.set(Some(SummaryDialog::Theme)), {t!("Change")} }
                        },
                        Note { "{mode}" }
                    }
                }
            }
            VStack { gap: 2, padding: 4, class: "ob-summary-foot",
                if let Some(message) = failure() {
                    InlineError { message }
                }
                Button { variant: ButtonVariant::Primary, disabled: stopped, pending: busy, on_click: move |_| begin.call(()), {t!("Start with these settings")} }
                Text { r#type: TextType::Supporting, color: TextColor::Secondary, r#as: "div", justify: TextJustify::Center,
                    {t!("You can change everything you choose later in Settings.")}
                }
            }
            Dialog {
                open: dialog() == Some(SummaryDialog::Readiness),
                on_close: close,
                title: t!("Requirements"),
                width: 640,
                actions: rsx! {
                    Button { variant: ButtonVariant::Primary, on_click: move |_| close.call(()), {t!("Close")} }
                },
                div { class: "dialog-form",
                    Note {
                        {t!("You can start even if something is missing. Once you start, the app installs the knowledge search, transcription, speaker separation and document extraction models in the background. Fill in the rest right there with the button at the end of each row.")}
                    }
                    ReadinessRows { items, settings: draft.clone() }
                }
            }
            Dialog {
                open: dialog() == Some(SummaryDialog::Theme),
                on_close: close,
                title: t!("Appearance"),
                width: 480,
                actions: rsx! {
                    Button { variant: ButtonVariant::Primary, on_click: move |_| close.call(()), {t!("Close")} }
                },
                div { class: "dialog-form",
                    ThemePicker { value: draft.theme, form: form(), on_change: on_theme }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn row(state: &str, value: Option<&str>, note: Option<&str>) -> OnboardingChecklistRow {
        let mut row = json!({ "field": "vaultPath", "label": "위키 vault", "uses": "", "state": state });
        for (name, text) in [("value", value), ("note", note)] {
            if let Some(text) = text {
                row[name] = json!(text);
            }
        }
        serde_json::from_value(row).unwrap()
    }

    fn check(ok: bool, field: Option<&str>) -> SettingsCheckItem {
        SettingsCheckItem { ok, field: field.map(str::to_owned), ..SettingsCheckItem::default() }
    }

    #[test]
    fn 줄의_덧말은_적힌_것이_먼저고_채운_값에는_붙지_않는다() {
        assert_eq!(row_note(&row("filled", Some("/vault"), None)), "");
        assert_eq!(row_note(&row("filled", Some("/vault"), Some("폴더가 없습니다"))), "폴더가 없습니다");
        assert_eq!(row_note(&row("filled", None, None)), "Filled");
        assert_eq!(row_note(&row("empty", None, None)), "Empty");
        assert_eq!(row_note(&row("optional", None, None)), "Left empty");
        assert_eq!(row_note(&row("fallback", Some("/default"), None)), "Default");
    }

    #[test]
    fn 줄의_표시는_채움과_빔만_가르고_나머지는_쉼이다() {
        let marks = ["filled", "empty", "optional", "fallback"].map(|state| mark_of(row(state, None, None).state).as_str());
        assert_eq!(marks, ["filled", "empty", "idle", "idle"]);
    }

    #[test]
    fn 준비물_글은_입력칸에_달린_항목을_세지_않는다() {
        assert_eq!(readiness_text(&[]), "Nothing extra is needed.");
        assert_eq!(readiness_text(&[check(false, Some("vaultPath"))]), "Nothing extra is needed.");
        assert_eq!(readiness_text(&[check(true, None)]), "Everything is ready (1 item).");
        assert_eq!(readiness_text(&[check(true, None), check(true, None)]), "Everything is ready (2 items).");
        assert_eq!(readiness_text(&[check(true, None), check(false, None), check(false, Some("vaultPath"))]), "1 of 2 missing.");
    }

    #[test]
    fn 모습의_이름은_선택지에서_찾고_없으면_값_그대로다() {
        let form: SettingsFormStateValue = SettingsFormStateValue {
            theme_mode_options: vec![shared_protocol::protocol::app::SettingsFormOption { value: "dark".to_owned(), label: "어두움".to_owned() }],
            ..SettingsFormStateValue::default()
        };
        assert_eq!(mode_label(Some(&form), "dark"), "어두움");
        assert_eq!(mode_label(Some(&form), "light"), "light");
        assert_eq!(mode_label(None, "system"), "system");
    }
}
