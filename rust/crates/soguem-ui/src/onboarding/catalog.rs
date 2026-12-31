use std::sync::LazyLock;

use dioxus::prelude::*;
use serde_json::{Value, json};
use shared_base::{FeatureGroup, FeatureNode, ModuleID, error_message, t};
use shared_content::{A2UIComponent, bound_path, read_pointer};
use shared_protocol::models::{ThemeMode, ThemeSettings};
use shared_protocol::onboarding::missing_readiness;
use shared_protocol::protocol::app::{AppStateValue, SettingsFormStateValue, SettingsStateValue};
use shared_protocol::protocol::onboarding::{OnboardingChecklistRow, OnboardingChecklistState};
use ui_base::{use_id, use_topic};
use ui_kit::genui::a2ui::{A2UIRegistry, A2UIRenderContext, BASIC_RENDERERS, text_of};
use ui_kit::icons::PenLine;
use ui_kit::ui::{Banner, BannerStatus, CrossAlign, Field, HStack, List, ListEdge, StackItem, StackItemSize, Text, TextColor, TextType, VStack};
use ui_kit::{Button, ButtonVariant, Collapsible, Size, Spinner, TextField};

use super::form::{FeatureItem, FormStepID, Note, feature_groups, pick_start};
use super::show_theme;
use super::start::{use_shared, use_starter};
use super::summary::{ChecklistRows, ModuleChips};
use crate::settings::pickers::{PathKind, ReadinessRows, ThemePicker, pick_path, toggled, use_readiness};

#[derive(Clone, PartialEq)]
pub struct OnboardingCatalogValue {
    pub app: AppStateValue,
    pub draft: SettingsStateValue,
    pub checklist: Vec<OnboardingChecklistRow>,
    pub on_form: EventHandler<FormStepID>,
}

#[derive(Clone, Copy)]
struct CatalogContext(Signal<OnboardingCatalogValue>);

#[component]
pub fn OnboardingCatalogProvider(value: OnboardingCatalogValue, children: Element) -> Element {
    let held = use_shared(value);
    use_context_provider(|| CatalogContext(held));
    children
}

fn use_catalog() -> OnboardingCatalogValue {
    let context = try_use_context::<CatalogContext>().expect("온보딩 부품은 OnboardingCatalogProvider 안에서 그린다");
    (context.0)()
}

fn current(ctx: &A2UIRenderContext, component: &A2UIComponent, fallback: impl FnOnce() -> Value) -> Value {
    ctx.bound(component).filter(|value| !value.is_null()).cloned().unwrap_or_else(fallback)
}

fn strings(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

#[derive(Debug, PartialEq)]
struct Picks {
    chosen: Vec<FeatureNode>,
    groups: Vec<FeatureGroup>,
    rest: usize,
    rest_on: usize,
}

fn touches(feature: &FeatureNode, modules: &[ModuleID]) -> bool {
    modules.contains(&feature.module) || feature.children.iter().any(|child| modules.contains(child))
}

fn picks(groups: Vec<FeatureGroup>, featured: &[ModuleID], value: &[ModuleID]) -> Picks {
    let mut chosen = Vec::new();
    let mut others = Vec::new();
    for mut group in groups {
        let (shown, hidden): (Vec<_>, Vec<_>) = group.features.into_iter().partition(|feature| touches(feature, featured));
        chosen.extend(shown);
        if !hidden.is_empty() {
            group.features = hidden;
            others.push(group);
        }
    }
    let rest = others.iter().map(|group| group.features.len()).sum();
    let rest_on = others.iter().flat_map(|group| &group.features).filter(|feature| touches(feature, value)).count();
    Picks { chosen, groups: others, rest, rest_on }
}

fn rest_title(rest: usize, rest_on: usize) -> String {
    if rest_on > 0 {
        t!("{rest, plural, one {# other feature} other {# other features}} · {restOn} on", rest = rest, restOn = rest_on)
    } else {
        t!("{rest, plural, one {# other feature} other {# other features}}", rest = rest)
    }
}

fn featured(component: &A2UIComponent, data_model: &Value, value: &[ModuleID]) -> Vec<ModuleID> {
    match bound_path(component).and_then(|path| read_pointer(data_model, path)) {
        Some(initial) => strings(initial),
        None => value.to_vec(),
    }
}

fn reason_of(component: &A2UIComponent, module: &str) -> Option<String> {
    component.prop("reasons")?.as_object()?.get(module)?.as_str().map(str::to_owned)
}

#[component]
fn ModulePicker(component: A2UIComponent, ctx: A2UIRenderContext) -> Element {
    let OnboardingCatalogValue { app, draft, .. } = use_catalog();
    let value: Vec<ModuleID> = strings(&current(&ctx, &component, || json!(draft.modules)));
    let Picks { chosen, groups, rest, rest_on } = picks(feature_groups(), &featured(&component, &ctx.surface.data_model, &value), &value);
    let locked = ctx.locked;
    let modules = app.modules;
    let flip = {
        let (modules, value, component) = (modules.clone(), value.clone(), component.clone());
        use_callback(move |(id, on): (ModuleID, bool)| ctx.bind(&component, json!(toggled(&modules, &value, &id, on))))
    };
    rsx! {
        VStack { gap: 3,
            if chosen.is_empty() {
                Note { {t!("No features turned on yet.")} }
            } else {
                List { edge: ListEdge::Flush,
                    for feature in chosen {
                        FeatureItem {
                            key: "{feature.module}",
                            note: reason_of(&component, &feature.module),
                            feature,
                            modules: modules.clone(),
                            value: value.clone(),
                            disabled: locked,
                            on_flip: flip,
                        }
                    }
                }
            }
            if !locked && rest > 0 {
                Collapsible { title: rsx! { {rest_title(rest, rest_on)} },
                    VStack { gap: 4, padding_block_start: 2,
                        for group in groups {
                            VStack { key: "{group.id}", gap: 1,
                                Text { r#type: TextType::Label, color: TextColor::Secondary, "{group.title}" }
                                List { edge: ListEdge::Flush,
                                    for feature in group.features {
                                        FeatureItem { key: "{feature.module}", feature, modules: modules.clone(), value: value.clone(), on_flip: flip }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

struct PathLook {
    label: String,
    hint: String,
    kind: PathKind,
}

fn path_look(field: &str) -> PathLook {
    match field {
        "claudeExecutable" => {
            PathLook { label: t!("claude path"), hint: t!("Sessions and meeting summaries use this executable. Enter an absolute path."), kind: PathKind::File }
        }
        "agyExecutable" => {
            PathLook { label: t!("agy path"), hint: t!("Choosing an Antigravity model uses this executable. Enter an absolute path."), kind: PathKind::File }
        }
        "vaultPath" => PathLook {
            label: t!("vault folder"),
            hint: t!("The folder the wiki tab reads. Leave empty to use llm-wiki in the soguem repo."),
            kind: PathKind::Directory,
        },
        "soguemRepoPath" => PathLook {
            label: t!("soguem repo"),
            hint: t!("The new session menu offers the folders next to this repo. You can leave it empty."),
            kind: PathKind::Directory,
        },
        _ => PathLook { label: field.to_owned(), hint: String::new(), kind: PathKind::Directory },
    }
}

fn field_name(component: &A2UIComponent) -> &str {
    component.prop("field").and_then(Value::as_str).unwrap_or_default()
}

fn draft_text(draft: &SettingsStateValue, field: &str) -> String {
    json!(draft).get(field).and_then(Value::as_str).unwrap_or_default().to_owned()
}

fn field_text(ctx: &A2UIRenderContext, component: &A2UIComponent, draft: &SettingsStateValue) -> String {
    let value = current(ctx, component, || draft_text(draft, field_name(component)).into());
    value.as_str().unwrap_or_default().to_owned()
}

#[component]
fn FieldShell(component: A2UIComponent, ctx: A2UIRenderContext, input_id: String, label: String, hint: String, children: Element) -> Element {
    let own = text_of(&ctx, component.prop("label"));
    let description = (!hint.is_empty()).then(|| rsx! { "{hint}" });
    rsx! {
        Field { label: if own.is_empty() { label } else { own }, input_id, description,
            HStack { gap: 2, v_align: CrossAlign::Center, class: "ob-entry", {children} }
        }
    }
}

#[component]
fn PathField(component: A2UIComponent, ctx: A2UIRenderContext) -> Element {
    let id = use_id();
    let OnboardingCatalogValue { draft, .. } = use_catalog();
    let PathLook { label, hint, kind } = path_look(field_name(&component));
    let text = field_text(&ctx, &component, &draft);
    let locked = ctx.locked;
    let change = {
        let (component, ctx) = (component.clone(), ctx.clone());
        use_callback(move |next: String| ctx.bind(&component, Value::from(next)))
    };
    let start = pick_start(PathKind::File, &text);
    let picker = if locked { None } else { pick_path(kind, &start, move |path| change.call(path)) };
    rsx! {
        FieldShell { component, ctx, input_id: "{id}", label: label.clone(), hint,
            TextField { id: "{id}", aria_label: label, value: text, disabled: locked, on_change: change }
            {picker}
        }
    }
}

#[component]
fn SecretField(component: A2UIComponent, ctx: A2UIRenderContext) -> Element {
    let id = use_id();
    let OnboardingCatalogValue { draft, .. } = use_catalog();
    let text = field_text(&ctx, &component, &draft);
    let locked = ctx.locked;
    let change = {
        let (component, ctx) = (component.clone(), ctx.clone());
        use_callback(move |next: String| ctx.bind(&component, Value::from(next)))
    };
    rsx! {
        FieldShell {
            component,
            ctx,
            input_id: "{id}",
            label: t!("Calendar ICS URL"),
            hint: t!("The calendar tab reads this feed. What you enter isn't sent to the conversation."),
            TextField {
                id: "{id}",
                aria_label: t!("Calendar ICS URL"),
                r#type: "password",
                auto_complete: "off",
                value: text,
                disabled: locked,
                on_change: change,
            }
        }
    }
}

#[component]
fn ReadinessList() -> Element {
    let OnboardingCatalogValue { draft, .. } = use_catalog();
    let readiness = use_readiness(Some(&draft));
    let error = readiness.error();
    let Some(items) = readiness.data.map(|check| check.items) else {
        return match error {
            Some(error) => rsx! { Note { "{error}" } },
            None => rsx! { Spinner { size: 14 } },
        };
    };
    if items.is_empty() {
        return rsx! { Note { {t!("The features you chose need nothing extra.")} } };
    }
    let missing = items.iter().filter(|item| !item.ok).count();
    let text = if missing == 0 {
        t!("Everything is ready ({itemsCount, plural, one {# item} other {# items}}).", itemsCount = items.len())
    } else {
        t!("{missing} of {itemsCount} missing. You can start even if something is missing.", missing = missing, itemsCount = items.len())
    };
    rsx! {
        VStack { gap: 2,
            Note { "{text}" }
            ReadinessRows { items, settings: draft }
        }
    }
}

fn theme_value(raw: &Value, fallback: ThemeSettings) -> ThemeSettings {
    let mode = raw.as_object().and_then(|object| object.get("mode")).and_then(Value::as_str).and_then(ThemeMode::parse);
    ThemeSettings { mode: mode.unwrap_or(fallback.mode) }
}

#[component]
fn ThemeField(component: A2UIComponent, ctx: A2UIRenderContext) -> Element {
    let OnboardingCatalogValue { draft, .. } = use_catalog();
    let form = use_topic::<SettingsFormStateValue>("settings.form");
    let value = theme_value(&current(&ctx, &component, || json!({ "mode": draft.theme.mode })), draft.theme);
    let locked = ctx.locked;
    rsx! {
        div { class: "dialog-form ob-theme", "aria-disabled": locked.then_some("true"),
            ThemePicker {
                value,
                form: form(),
                on_change: move |next: ThemeSettings| {
                    if !locked {
                        show_theme(next.mode);
                        ctx.bind(&component, json!({ "mode": next.mode }));
                    }
                },
            }
        }
    }
}

fn gaps_text(empty: usize, missing: usize) -> Option<String> {
    let empty = (empty > 0).then(|| t!("{empty, plural, one {# empty field} other {# empty fields}}", empty = empty));
    let missing = (missing > 0).then(|| t!("{missing, plural, one {# missing requirement} other {# missing requirements}}", missing = missing));
    let gaps: Vec<String> = empty.into_iter().chain(missing).collect();
    (!gaps.is_empty()).then(|| gaps.join(" · "))
}

#[component]
fn StartCard(locked: bool) -> Element {
    let OnboardingCatalogValue { app, draft, checklist, on_form } = use_catalog();
    let readiness = use_readiness(Some(&draft));
    let starter = use_starter();
    let mut failure = use_signal(|| None::<String>);
    let missing = readiness.data.as_ref().map_or(0, |check| missing_readiness(&check.items).len());
    let empty = checklist.iter().filter(|row| row.state == OnboardingChecklistState::Empty).count();
    let count = draft.modules.len();
    let busy = starter.pending || starter.starting;
    let stopped = count == 0 || locked || starter.starting;
    let fill = (!locked).then(|| {
        rsx! {
            Button { size: Size::Sm, on_click: move |_| on_form.call(if empty > 0 { FormStepID::Values } else { FormStepID::Check }),
                PenLine { size: 12 }
                {t!("Fill in form")}
            }
        }
    });
    let start = use_callback(move |()| {
        failure.set(None);
        let answer = starter.start();
        spawn(async move {
            if let Err(error) = answer.await {
                failure.set(Some(error_message(error)));
            }
        });
    });
    rsx! {
        VStack { gap: 4,
            VStack { gap: 2,
                Text { r#type: TextType::Label, color: TextColor::Secondary, {t!("Features to turn on ({modulesCount})", modulesCount = count)} }
                ModuleChips { app, modules: draft.modules }
            }
            if !checklist.is_empty() {
                VStack { gap: 1,
                    Text { r#type: TextType::Label, color: TextColor::Secondary, {t!("Connections")} }
                    ChecklistRows { rows: checklist }
                }
            }
            if let Some(gaps) = gaps_text(empty, missing) {
                Banner {
                    status: BannerStatus::Warning,
                    title: rsx! { "{gaps}" },
                    description: rsx! { {t!("Fill them in now, or in Settings after you start.")} },
                    end_content: fill,
                }
            }
            if let Some(failure) = failure() {
                Text { r#type: TextType::Supporting, r#as: "div", class: "a2ui-failure selectable", "{failure}" }
            }
            HStack { gap: 3, v_align: CrossAlign::Center,
                StackItem { size: StackItemSize::Fill,
                    Note { {t!("You can change everything you choose later in Settings.")} }
                }
                Button { variant: ButtonVariant::Primary, disabled: stopped, pending: busy, on_click: move |_| start.call(()),
                    if busy { {t!("Starting…")} } else { {t!("Start")} }
                }
            }
        }
    }
}

fn module_picker(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    rsx! { ModulePicker { component: component.clone(), ctx: ctx.clone() } }
}

fn path_field(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    rsx! { PathField { component: component.clone(), ctx: ctx.clone() } }
}

fn secret_field(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    rsx! { SecretField { component: component.clone(), ctx: ctx.clone() } }
}

fn readiness_list(_: &A2UIComponent, _: &A2UIRenderContext) -> Element {
    rsx! { ReadinessList {} }
}

fn theme_field(component: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    rsx! { ThemeField { component: component.clone(), ctx: ctx.clone() } }
}

fn start_card(_: &A2UIComponent, ctx: &A2UIRenderContext) -> Element {
    rsx! { StartCard { locked: ctx.locked } }
}

pub static ONBOARDING_RENDERERS: LazyLock<A2UIRegistry> = LazyLock::new(|| {
    let mut renderers = BASIC_RENDERERS.clone();
    renderers.insert("ModulePicker", module_picker);
    renderers.insert("PathField", path_field);
    renderers.insert("SecretField", secret_field);
    renderers.insert("ReadinessList", readiness_list);
    renderers.insert("ThemePicker", theme_field);
    renderers.insert("StartCard", start_card);
    renderers
});

#[cfg(test)]
mod tests {
    use super::*;
    use shared_protocol::models::{IntegrationSettingsPatch, new_integration_settings};
    use shared_protocol::onboarding::onboarding_catalog;

    fn node(module: &str, children: &[&str]) -> FeatureNode {
        FeatureNode { module: module.into(), section: None, children: children.iter().map(|id| (*id).into()).collect() }
    }

    fn group(id: &str, features: Vec<FeatureNode>) -> FeatureGroup {
        FeatureGroup { id: id.into(), title: id.to_owned(), features }
    }

    fn component(props: Value) -> A2UIComponent {
        serde_json::from_value(props).unwrap()
    }

    #[test]
    fn 고른_기능은_위에_모으고_나머지는_묶음에_남긴다() {
        let groups = vec![group("일", vec![node("sessions", &[]), node("git", &["review"])]), group("앎", vec![node("wiki", &[])])];
        let value = ["sessions".to_owned(), "review".to_owned()];
        let both = picks(groups.clone(), &value, &value);
        assert_eq!(both.chosen, [node("sessions", &[]), node("git", &["review"])]);
        assert_eq!(both.groups, [group("앎", vec![node("wiki", &[])])]);
        assert_eq!((both.rest, both.rest_on), (1, 0));
        let first = picks(groups, &["sessions".to_owned()], &value);
        assert_eq!(first.chosen, [node("sessions", &[])]);
        assert_eq!((first.rest, first.rest_on), (2, 1));
    }

    #[test]
    fn 위에_모을_기능은_화면이_처음_받은_값이_정한다() {
        let value = ["wiki".to_owned()];
        let bound = component(json!({ "id": "picker", "component": "ModulePicker", "value": { "path": "/modules" } }));
        assert_eq!(featured(&bound, &json!({ "modules": ["sessions", 3, "git"] }), &value), ["sessions", "git"]);
        assert_eq!(featured(&bound, &json!({}), &value), value);
        let plain = component(json!({ "id": "picker", "component": "ModulePicker" }));
        assert_eq!(featured(&plain, &json!({ "modules": ["sessions"] }), &value), value);
    }

    #[test]
    fn 까닭은_글일_때만_붙는다() {
        let picker = component(json!({ "id": "picker", "component": "ModulePicker", "reasons": { "wiki": "문서를 자주 봅니다", "git": 1 } }));
        assert_eq!(reason_of(&picker, "wiki").as_deref(), Some("문서를 자주 봅니다"));
        assert_eq!(reason_of(&picker, "git"), None);
        assert_eq!(reason_of(&component(json!({ "id": "picker", "component": "ModulePicker", "reasons": [] })), "wiki"), None);
    }

    #[test]
    fn 남은_기능_글은_켠_것이_있을_때만_수를_더한다() {
        assert_eq!(rest_title(1, 0), "1 other feature");
        assert_eq!(rest_title(4, 2), "4 other features · 2 on");
    }

    #[test]
    fn 빈_곳_글은_있는_것만_가운뎃점으로_잇는다() {
        assert_eq!(gaps_text(0, 0), None);
        assert_eq!(gaps_text(1, 0).as_deref(), Some("1 empty field"));
        assert_eq!(gaps_text(0, 2).as_deref(), Some("2 missing requirements"));
        assert_eq!(gaps_text(2, 1).as_deref(), Some("2 empty fields · 1 missing requirement"));
    }

    #[test]
    fn 테마_값은_아는_모습만_받는다() {
        let fallback = ThemeSettings { mode: ThemeMode::Dark };
        assert_eq!(theme_value(&json!({ "mode": "light" }), fallback).mode, ThemeMode::Light);
        for raw in [json!({ "mode": "sepia" }), json!({}), json!([]), json!("light")] {
            assert_eq!(theme_value(&raw, fallback).mode, ThemeMode::Dark);
        }
    }

    #[test]
    fn 칸의_첫_값은_초안에서_이름으로_찾는다() {
        let draft = new_integration_settings(IntegrationSettingsPatch {
            vault_path: Some("/vault".to_owned()),
            calendar_ics_url: Some("https://example.com/a.ics".to_owned()),
            ..IntegrationSettingsPatch::default()
        });
        assert_eq!(draft_text(&draft, "vaultPath"), "/vault");
        assert_eq!(draft_text(&draft, "calendarICSURL"), "https://example.com/a.ics");
        assert_eq!(draft_text(&draft, "modules"), "");
        assert_eq!(draft_text(&draft, "없는칸"), "");
    }

    #[test]
    fn 카탈로그의_모든_부품에_그리는_함수가_있다() {
        for name in onboarding_catalog().components.keys() {
            assert!(ONBOARDING_RENDERERS.contains_key(name.as_str()), "{name}");
        }
    }
}
