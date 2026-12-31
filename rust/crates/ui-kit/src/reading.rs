use jskit::intl::{DateOptions, Style};
use jskit::time;
use ui_base::prelude::*;

use crate::kit::Collapsible;
use crate::ui::layout::rendered;
use crate::ui::{Card, CardVariant, Heading, Text, TextColor, TextType};

#[component]
pub fn CollapsibleCard(#[props(into)] title: String, count: i64, #[props(default)] initially_expanded: bool, children: Element) -> Element {
    let trailing = rsx! { Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{count}" } };
    rsx! {
        Card { class: "card reading-collapsible", "data-style": "outline", variant: CardVariant::Transparent, padding: 3,
            Collapsible { title: rsx! { "{title}" }, default_open: initially_expanded, trailing, div { class: "reading-collapsible-body", {children} } }
        }
    }
}

#[component]
pub fn ReadingHeader(leading: Option<Element>, title: Element, meta: Element, actions: Option<Element>) -> Element {
    rsx! {
        header { class: "reading-header",
            div { class: "readable reading-header-row",
                {leading}
                div { class: "reading-heading",
                    Heading { level: 1, class: "reading-title", {title} }
                    Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "reading-meta", {meta} }
                }
                if let Some(actions) = rendered(actions) {
                    div { class: "reading-actions", {actions} }
                }
            }
        }
    }
}

pub fn day_time(iso: &str) -> String {
    let Some(ms) = time::parse(iso).filter(|ms| time::here(*ms).year() >= 1970) else { return String::new() };
    let options = DateOptions {
        month: Some(Style::Long),
        day: Some(Style::Numeric),
        hour: Some(Style::TwoDigit),
        minute: Some(Style::TwoDigit),
        hour12: Some(false),
        ..DateOptions::default()
    };
    date_formatter(&options, ms)
}
