pub mod dev_fixture;
pub mod feature_fields;
pub mod feature_page;
pub mod general_pages;
pub mod group;
pub mod packs;
pub mod page;
pub mod pickers;
pub mod sidebar_editor;
pub mod update;

use shared_base::{ModuleID, feature_tree};
use shared_protocol::intents::SettingsSave;
use shared_protocol::{AppStateValue, Intent, SettingsFormStateValue, SettingsSaveArgs, Topic, topics};
use ui_base::prelude::*;
use ui_kit::icons::TriangleAlert;
use ui_kit::ui::{
    ControlSize, EntryAnimationPreset, IconGlyph, ItemDensity, List, ListItem, StatusDot, StatusDotVariant, Switch, Text, TextColor, TextType, TextWeight,
    Toolbar, ToolbarSide, use_entry_animation,
};
use ui_kit::{Button, ButtonVariant, DetailColumn, InlineError, ListColumn, ListDetail, PageHeader, RiseScope, Spinner};

use feature_page::{FeaturePage, items_of};
use general_pages::{GeneralPage, general_body, general_pages, is_page};
use group::SettingsPageHead;
use page::{PageContext, PageID, Settings, SettingsPatch};
use pickers::{feature_look, toggled, use_readiness, use_suggestions};

use crate::initial_hash::initial_hash;

fn requested_fixture() -> Option<String> {
    Some(initial_hash()).filter(|hash| hash.starts_with("#/settings/fixture"))
}

#[component]
fn PageEntry(children: Element) -> Element {
    let entry = use_entry_animation(EntryAnimationPreset::SlideUp);
    rsx! {
        div { class: classes!("settings-page", entry), {children} }
    }
}

#[component]
fn SaveNote(class: Option<String>, role: Option<String>, children: Element) -> Element {
    let entry = use_entry_animation(EntryAnimationPreset::FadeIn);
    rsx! {
        span { class: classes!(class, entry), role, {children} }
    }
}

#[component]
fn NavRow(
    id: PageID,
    title: String,
    #[props(into)] icon: IconGlyph,
    trailing: Option<Element>,
    #[props(default = false)] off: bool,
    is_selected: bool,
    on_open: EventHandler<PageID>,
) -> Element {
    let Icon = icon.0;
    rsx! {
        ListItem {
            item_key: id.clone(),
            is_selected,
            on_click: move |_| on_open.call(id.clone()),
            label: rsx! { "{title}" },
            class: "settings-nav-row",
            "data-off": off.then_some(""),
            start_content: rsx! { span { class: "settings-nav-icon", Icon { size: 16.0 } } },
            end_content: trailing.map(|trailing| rsx! { span { class: "settings-nav-end", {trailing} } }),
        }
    }
}

#[component]
pub fn SettingsView(active: bool) -> Element {
    let core = use_core();
    let fixture = use_hook(requested_fixture);
    use_mount({
        let fixture = fixture.clone();
        move || {
            if let Some(hash) = fixture
                && let Some(client) = core.daemon_client()
            {
                dev_fixture::install(&client, &hash);
            }
        }
    });
    let app = use_topic::<AppStateValue>(topics::App::NAME);
    let saved = use_topic::<Settings>(topics::Settings::NAME);
    let form = use_topic::<SettingsFormStateValue>(topics::SettingsForm::NAME);
    let mut state = use_signal(|| None::<Draft<Settings>>);
    let mut just_saved = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let mut page = use_signal(|| fixture.as_deref().and_then(|hash| hash.split('/').nth(3)).filter(|id| is_page(id)).map(str::to_owned));
    let mut reading = use_signal(|| page.peek().is_some());
    let open_page = use_callback(move |id: PageID| {
        page.set(Some(id));
        reading.set(true);
    });
    let save = use_keyed_intent(SettingsSave::NAME, "settings.save");
    let detail = use_element();

    use_layout(saved(), move || {
        if let Some(saved) = saved.peek().clone() {
            let next = adopt_saved(state.peek().as_ref(), saved);
            state.set(Some(next));
        }
    });

    let focus = use_nav_focus("settings");
    use_layout(focus.focus.clone(), move || {
        if focus.focus.is_none() {
            return;
        }
        if let Some(id) = focus.get("pageID").filter(|id| is_page(id)) {
            open_page.call(id.to_owned());
        }
        focus.consume();
    });

    use_layout(page(), move || {
        if let Some(detail) = detail.element() {
            detail.set_scroll_y(0.0);
        }
    });

    let change = use_callback(move |patch: SettingsPatch| {
        just_saved.set(false);
        let next = state.peek().as_ref().map(|state| edit(state, |draft| draft.clone().patched(patch)));
        if next.is_some() {
            state.set(next);
        }
    });

    let current = state();
    let draft = current.as_ref().map(|state| &state.draft);
    let readiness = use_readiness(draft);
    let suggest = use_suggestions(draft);
    let flip = use_callback(move |(id, next): (ModuleID, bool)| {
        let modules = app.peek().as_ref().map(|app| app.modules.clone()).unwrap_or_default();
        let selected = state.peek().as_ref().map(|state| state.draft.modules.clone());
        if let Some(selected) = selected {
            change.call(SettingsPatch { modules: Some(toggled(&modules, &selected, &id, next)), ..SettingsPatch::default() });
        }
    });

    let Some(state_now) = current else {
        return rsx! {
            div { class: "settings-loading", Spinner { size: 18.0 } }
        };
    };
    let dirty = is_dirty(&state_now);
    let sorted = |modules: &[ModuleID]| {
        let mut modules = modules.to_vec();
        modules.sort();
        modules
    };
    let modules_changed = sorted(&state_now.draft.modules) != sorted(&state_now.base.modules);
    let settings = state_now.draft;
    let modules = app.read().as_ref().map(|app| app.modules.clone()).unwrap_or_default();
    let tree = feature_tree(&settings.sidebar);
    let items = readiness.data.map(|data| data.items).unwrap_or_default();
    let generals = general_pages();
    let features = || tree.iter().flat_map(|group| &group.features);
    let shown: Option<PageID> = page().map(|page| features().find(|feature| feature.children.contains(&page)).map_or(page, |feature| feature.module.clone()));
    let is_shown = |id: &str| shown.as_deref() == Some(id);

    let context = PageContext { settings: settings.clone(), change, form: form(), app: app(), suggest, open: open_page };
    let body = shown.as_deref().and_then(|id| match generals.iter().find(|each| each.id == id) {
        Some(GeneralPage { title, lead, .. }) => Some(rsx! {
            SettingsPageHead { title: title.clone(), lead: lead.clone() }
            {general_body(id, &context)}
        }),
        None => features().find(|feature| feature.module == id).map(|feature| {
            rsx! {
                FeaturePage { feature: feature.clone(), context: context.clone(), items: items.clone(), on_flip: flip }
            }
        }),
    });
    let place = shown.clone().map(|shown| (shown, body));

    let groups = tree.iter().enumerate().map(|(index, group)| {
        let heading = if index == 0 && group.title.is_empty() { t!("Features") } else { group.title.clone() };
        let rows = group.features.iter().map(|feature| {
            let look = feature_look(&feature.module, feature.section.as_deref(), &modules);
            let checked = settings.modules.contains(&feature.module);
            let missing = [&feature.module].into_iter().chain(&feature.children).any(|each| items_of(&items, each).iter().any(|item| !item.ok));
            let alert = t!("Something is missing from the setup status.");
            let id = feature.module.clone();
            rsx! {
                NavRow {
                    key: "{feature.module}",
                    id: feature.module.clone(),
                    title: look.title.clone(),
                    icon: look.icon,
                    is_selected: is_shown(&feature.module),
                    on_open: open_page,
                    off: !checked,
                    trailing: rsx! {
                        if missing {
                            span { class: "settings-nav-alert", role: "img", "aria-label": "{alert}", title: "{alert}", TriangleAlert { size: 16.0 } }
                        }
                        Switch {
                            size: ControlSize::Sm,
                            label: t!("Turn on {title}", title = look.title),
                            is_label_hidden: true,
                            value: checked,
                            on_change: move |next| flip.call((id.clone(), next)),
                        }
                    },
                }
            }
        });
        rsx! {
            div { key: "{group.id}", class: "settings-nav-group",
                if index == 0 || !group.title.is_empty() {
                    Text { r#as: "div", r#type: TextType::Supporting, weight: TextWeight::Medium, color: TextColor::Tertiary, class: "settings-nav-title", "{heading}" }
                }
                List { density: ItemDensity::Balanced, {rows} }
            }
        }
    });

    let app_error = app.read().as_ref().and_then(|app| app.error.clone()).filter(|error| !error.is_empty());
    let recording = form.read().as_ref().is_some_and(|form| form.recording);
    let saving = save.pending;
    let saved = settings.clone();
    let on_save = move |_| {
        error.set(None);
        let reply = save.run::<Value>(SettingsSaveArgs { settings: saved.clone() });
        spawn(async move {
            match reply.await {
                Ok(_) => just_saved.set(true),
                Err(reason) => error.set(Some(error_message(reason))),
            }
        });
    };
    rsx! {
        div { class: "settings",
            ListDetail { open: reading() && shown.is_some(), on_back: move |()| reading.set(false), back_label: t!("Settings"),
                ListColumn { label: t!("Settings list"),
                    PageHeader { title: rsx! { {t!("Settings")} }, divider: false }
                    nav { class: "scroll settings-nav", "aria-label": t!("Settings"),
                        div { class: "settings-nav-group",
                            List { density: ItemDensity::Balanced,
                                for each in &generals {
                                    NavRow {
                                        key: "{each.id}",
                                        id: each.id.clone(),
                                        title: each.title.clone(),
                                        icon: each.icon,
                                        is_selected: is_shown(&each.id),
                                        on_open: open_page,
                                    }
                                }
                            }
                        }
                        div { class: "settings-nav-divider", role: "presentation" }
                        {groups}
                    }
                }
                DetailColumn {
                    div { onmounted: detail.mount(), class: "scroll settings-scroll",
                        div { class: "settings-column",
                            if let Some(message) = app_error {
                                InlineError { message }
                            }
                            if let Some((shown, body)) = place {
                                RiseScope { on: shown.clone(),
                                    for (shown, body) in [(shown, body)] {
                                        PageEntry { key: "{shown}", {body} }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Toolbar {
                class: "settings-save",
                label: t!("Save settings"),
                dividers: vec![ToolbarSide::Top],
                gap: 2,
                start_content: rsx! {
                    span { class: "settings-save-notes",
                        if dirty {
                            SaveNote { class: "settings-save-dirty",
                                StatusDot { variant: StatusDotVariant::Warning, label: t!("Unsaved changes") }
                                Text { r#type: TextType::Supporting, {t!("You have unsaved changes.")} }
                            }
                        }
                        if recording {
                            SaveNote {
                                Text { r#type: TextType::Supporting, color: TextColor::Secondary, {t!("While recording, settings take effect on the next save.")} }
                            }
                        }
                        if modules_changed {
                            SaveNote {
                                Text { r#type: TextType::Supporting, color: TextColor::Secondary,
                                    {t!("Enabled features changed. Saving restarts the core and closes open sessions.")}
                                }
                            }
                        }
                        if let Some(message) = error().filter(|message| !message.is_empty()) {
                            SaveNote { class: "selectable settings-save-error", role: "alert", "{message}" }
                        }
                    }
                },
                end_content: rsx! {
                    Button {
                        variant: ButtonVariant::Ghost,
                        disabled: !dirty || saving,
                        title: t!("Discard your edits and go back to the saved values."),
                        on_click: move |_| {
                            error.set(None);
                            let base = state.peek().as_ref().map(|state| state.base.clone());
                            state.set(base.map(|base| Draft { base: base.clone(), draft: base }));
                        },
                        {t!("Revert")}
                    }
                    Button { variant: ButtonVariant::Primary, disabled: !dirty, pending: saving, on_click: on_save,
                        if saving {
                            {t!("Saving…")}
                        } else if just_saved() && !dirty {
                            {t!("Saved")}
                        } else {
                            {t!("Save")}
                        }
                    }
                },
            }
        }
    }
}
