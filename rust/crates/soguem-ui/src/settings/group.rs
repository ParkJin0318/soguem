use ui_base::prelude::dioxus_elements::events::onmounted;
use ui_base::prelude::*;
use ui_kit::ui::{EntryAnimationPreset, Heading, InfoTip, InfoTipSize, Section, SectionVariant, SpacingStep, Text, TextColor, TextType, use_entry_animation};
use ui_kit::{FieldScope, use_rise};

jskit::string_enum! {
    pub enum ControlWidth { Field = "field", Auto = "auto" }
}

fn filled(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.is_empty())
}

#[component]
pub fn SettingsGroup(title: String, description: Option<String>, summary: Option<String>, trailing: Option<Element>, children: Element) -> Element {
    let entry = use_entry_animation(EntryAnimationPreset::FadeIn);
    let root = use_element();
    let rise = use_rise(None, root);
    rsx! {
        Section {
            variant: SectionVariant::Transparent,
            padding: SpacingStep::S0,
            class: classes!("settings-group", rise.class.or(entry)),
            style: rise.style,
            attributes: vec![Attribute::new("aria-label", title.clone(), None, false), onmounted(root.mount())],
            div { class: "settings-group-head",
                div { class: "settings-group-titles",
                    Heading { level: 4, accessibility_level: 3, "{title}" }
                    if let Some(description) = filled(description) {
                        Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "settings-group-description", "{description}" }
                    }
                }
                if let Some(summary) = summary {
                    Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, class: "settings-group-summary", "{summary}" }
                }
                {trailing}
            }
            div { class: "settings-group-rows", {children} }
        }
    }
}

#[component]
pub fn SettingRow(
    title: String,
    description: Option<String>,
    help: Option<String>,
    accessory: Option<Element>,
    control: Option<Element>,
    detail: Option<Element>,
    #[props(default = ControlWidth::Auto)] width: ControlWidth,
    notice: Option<Element>,
) -> Element {
    let id = use_id();
    let label_id = format!("{id}-label");
    rsx! {
        div { class: "setting-row", role: "group", "aria-labelledby": "{label_id}",
            FieldScope { id: id.clone(),
                div { class: "setting-line",
                    div { class: "setting-text",
                        span { class: "setting-title",
                            label { id: "{label_id}", r#for: "{id}", class: "setting-label text-item text-ink", "{title}" }
                            if let Some(help) = help {
                                InfoTip { content: rsx! { "{help}" }, label: t!("{title} help", title = title.clone()), size: InfoTipSize::Sm }
                            }
                            {accessory}
                        }
                        if let Some(description) = filled(description) {
                            div { class: "setting-description text-body text-ink-secondary", "{description}" }
                        }
                    }
                    if let Some(control) = control {
                        div { class: "setting-control", "data-width": width.as_str(), {control} }
                    }
                }
                if let Some(detail) = detail {
                    div { class: "setting-detail", {detail} }
                }
                {notice}
            }
        }
    }
}

#[component]
pub fn SettingsPageHead(title: String, lead: String, trailing: Option<Element>) -> Element {
    rsx! {
        header { class: "settings-page-head",
            div { class: "settings-page-text",
                Heading { level: 2, "{title}" }
                if !lead.is_empty() {
                    div { class: "settings-page-lead text-body text-ink-secondary", "{lead}" }
                }
            }
            if let Some(trailing) = trailing {
                div { class: "settings-page-trailing", {trailing} }
            }
        }
    }
}
