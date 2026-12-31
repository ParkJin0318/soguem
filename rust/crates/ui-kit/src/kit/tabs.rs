use std::fmt::Display;

use ui_base::prelude::*;

use super::label::Label;
use crate::ui::layout::text_of;
use crate::ui::{ControlSize, SegmentedControl, SegmentedControlItem, Tab, TabList};

jskit::string_enum! {
    pub enum TabsVariant { Underline = "underline", Segmented = "segmented" }
}

#[derive(Clone, PartialEq)]
pub struct TabOption<T> {
    pub value: T,
    pub label: Element,
    pub text: Option<String>,
}

impl<T> TabOption<T> {
    pub fn new(value: T, label: impl Into<Label>) -> Self {
        TabOption { value, label: label.into().0, text: None }
    }

    pub fn text(self, text: impl Into<String>) -> Self {
        TabOption { text: Some(text.into()), ..self }
    }
}

struct TabFace {
    value: String,
    label: String,
    glyph: Option<Element>,
}

fn face<T: Display>(option: &TabOption<T>) -> TabFace {
    let value = option.value.to_string();
    let label = Label(option.label.clone());
    let text = option.text.clone().unwrap_or_else(|| text_of(&label.0));
    if label.is_plain() {
        return TabFace { value, label: text, glyph: None };
    }
    TabFace { label: if text.is_empty() { value.clone() } else { text }, value, glyph: Some(label.inline()) }
}

#[component]
pub fn Tabs<T: Clone + PartialEq + Display + 'static>(
    #[props(into)] id: String,
    options: Vec<TabOption<T>>,
    value: T,
    on_change: EventHandler<T>,
    #[props(default = TabsVariant::Underline)] variant: TabsVariant,
    panel: Option<String>,
) -> Element {
    let faces: Vec<TabFace> = options.iter().map(face).collect();
    let pick = move |next: String| {
        if let Some(option) = options.iter().find(|option| option.value.to_string() == next) {
            on_change.call(option.value.clone());
        }
    };
    if variant == TabsVariant::Segmented {
        return rsx! {
            SegmentedControl { class: "kit-tabs", "data-tabs": "{id}", label: id.clone(), size: ControlSize::Sm, value: value.to_string(), on_change: pick, panel_id: panel,
                for TabFace { value , label , glyph } in faces {
                    SegmentedControlItem { key: "{value}", value: value.clone(), label, is_label_hidden: glyph.is_some(), icon: glyph }
                }
            }
        };
    }
    rsx! {
        TabList { class: "kit-tabs", "data-tabs": "{id}", size: ControlSize::Sm, value: value.to_string(), on_change: pick,
            for TabFace { value , label , glyph } in faces {
                Tab { key: "{value}", value: value.clone(), label, is_label_hidden: glyph.is_some(), end_content: glyph, panel_id: panel.clone() }
            }
        }
    }
}
