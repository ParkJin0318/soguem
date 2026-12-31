use shared_base::{FeatureNode, ModuleID};
use shared_protocol::SettingsCheckItem;
use ui_base::prelude::*;
use ui_kit::ui::{Card, SpacingStep, Switch};
use ui_kit::{Button, Empty, ToggleRow};

use super::feature_fields::{feature_field, lasting_field};
use super::group::{SettingsGroup, SettingsPageHead};
use super::page::PageContext;
use super::pickers::{ReadinessRows, feature_look};

pub fn items_of(items: &[SettingsCheckItem], module: &str) -> Vec<SettingsCheckItem> {
    items.iter().filter(|item| item.modules.iter().any(|id| id == module)).cloned().collect()
}

#[component]
pub fn FeaturePage(feature: FeatureNode, context: PageContext, items: Vec<SettingsCheckItem>, on_flip: EventHandler<(ModuleID, bool)>) -> Element {
    let modules = context.app.as_ref().map(|app| app.modules.as_slice()).unwrap_or_default();
    let look = feature_look(&feature.module, feature.section.as_deref(), modules);
    let settings = &context.settings;
    let is_on = |id: &str| settings.modules.iter().any(|module| module == id);
    let checked = is_on(&feature.module);
    let own = checked.then(|| feature_field(&feature.module, &context)).flatten();
    let lasting = lasting_field(&feature.module, &context);
    let listed = if checked { items_of(&items, &feature.module) } else { Vec::new() };
    let missing = listed.iter().filter(|item| !item.ok).count();
    let needs = if look.needs.is_empty() { String::new() } else { t!(" Also turns on {needs}.", needs = look.needs) };
    let bare = checked && own.is_none() && lasting.is_none() && listed.is_empty() && feature.children.is_empty();
    let children = feature.children.iter().map(|id| {
        let child = feature_look(id, None, modules);
        let on = is_on(id);
        let body = on.then(|| feature_field(id, &context)).flatten();
        let child_items = if on { items_of(&items, id) } else { Vec::new() };
        let key = id.clone();
        let id = id.clone();
        rsx! {
            div { key: "{key}", class: "settings-child",
                ToggleRow { label: child.title, hint: child.description, checked: on, on_change: move |next| on_flip.call((id.clone(), next)) }
                if body.is_some() || !child_items.is_empty() {
                    div { class: "settings-child-body",
                        {body}
                        if !child_items.is_empty() {
                            ReadinessRows { items: child_items, settings: settings.clone() }
                        }
                    }
                }
            }
        }
    });
    let flip = {
        let id = feature.module.clone();
        use_callback(move |next: bool| on_flip.call((id.clone(), next)))
    };
    rsx! {
        SettingsPageHead {
            title: look.title.clone(),
            lead: format!("{}{needs}", look.description),
            trailing: rsx! {
                Switch { label: t!("Turn on {title}", title = look.title.clone()), is_label_hidden: true, value: checked, on_change: flip }
            },
        }
        if !checked {
            Card { padding: SpacingStep::S4, class: "settings-off",
                span { class: "settings-off-text",
                    span { class: "text-item text-ink", {tc!("settings", "Off")} }
                    span { class: "text-body text-ink-secondary",
                        if feature.section.is_none() {
                            {t!("Turn it on to see this feature's settings and setup status here.")}
                        } else {
                            {t!("Turn it on to add a {title} tab to the sidebar and see this feature's settings and setup status here.", title = look.title.clone())}
                        }
                    }
                }
                Button { on_click: move |_| flip.call(true), {t!("Turn on")} }
            }
        }
        {own}
        {lasting}
        if !feature.children.is_empty() {
            SettingsGroup { title: t!("Sub-features"), description: t!("Turned on and off separately from the parent feature."), {children} }
        }
        if !listed.is_empty() {
            SettingsGroup {
                title: t!("Setup status"),
                summary: if missing == 0 {
                    t!("All set")
                } else {
                    t!("{missing} of {itemsCount} missing", missing = missing, itemsCount = listed.len())
                },
                ReadinessRows { items: listed.clone(), settings: settings.clone() }
            }
        }
        if bare {
            Empty { title: t!("Nothing to configure.") }
        }
    }
}
