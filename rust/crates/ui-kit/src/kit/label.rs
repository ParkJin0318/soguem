use dioxus::core::SuperFrom;
use ui_base::prelude::*;

use crate::ui::layout::is_text;

#[derive(Clone, PartialEq)]
pub struct Label(pub Element);

impl From<&str> for Label {
    fn from(text: &str) -> Self {
        Label(rsx! { "{text}" })
    }
}

impl From<String> for Label {
    fn from(text: String) -> Self {
        Label::from(text.as_str())
    }
}

impl From<&String> for Label {
    fn from(text: &String) -> Self {
        Label::from(text.as_str())
    }
}

impl From<Element> for Label {
    fn from(element: Element) -> Self {
        Label(element)
    }
}

pub struct LabelMarker;

macro_rules! optional_label {
    ($($from:ty),+) => {$(
        impl SuperFrom<$from, LabelMarker> for Option<Label> {
            fn super_from(value: $from) -> Self {
                Some(Label::from(value))
            }
        }
    )+};
}

optional_label!(&str, String, Element);

impl Label {
    pub fn is_plain(&self) -> bool {
        is_text(&self.0)
    }

    pub(super) fn inline(&self) -> Element {
        inline(self.0.clone())
    }
}

pub(super) fn inline(node: Element) -> Element {
    if is_text(&node) {
        node
    } else {
        rsx! { span { class: "kit-inline", {node} } }
    }
}
