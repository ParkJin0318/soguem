mod avatar;
mod breadcrumbs;
mod card;
mod chip;
mod icon;
mod metadata;
mod notice;
mod progress;
mod stepper;
mod time;

use ui_base::prelude::*;

use super::hooks::merged;
use super::layout::{SpacingStep, attribute, space, styled, tagged};
use super::text::TextWeight;

pub use avatar::*;
pub use breadcrumbs::*;
pub use card::*;
pub use chip::*;
pub use icon::*;
pub use metadata::*;
pub use notice::*;
pub use progress::*;
pub use stepper::*;
pub use time::*;

jskit::string_enum! {
    pub enum TextLook {
        Body = "body", Label = "label", Supporting = "supporting", Large = "large", Code = "code",
        Display1 = "display-1", Display2 = "display-2", Display3 = "display-3", Inherit = "inherit"
    }
    pub enum InkColor {
        Primary = "primary", Secondary = "secondary", Tertiary = "tertiary", Disabled = "disabled", Placeholder = "placeholder",
        Accent = "accent", Inherit = "inherit"
    }
    pub enum SurfaceElevation { None = "none", Low = "low", Med = "med", High = "high" }
    pub enum SectionVariant { Section = "section", Transparent = "transparent", Muted = "muted" }
    pub enum SectionSide { Top = "top", Bottom = "bottom", Start = "start", End = "end" }
}

fn look_class(look: TextLook) -> Option<&'static str> {
    match look {
        TextLook::Body => Some("text-body"),
        TextLook::Label => Some("text-body font-medium"),
        TextLook::Supporting => Some("text-meta"),
        TextLook::Large => Some("text-chat"),
        TextLook::Code => Some("font-mono text-code"),
        TextLook::Display1 | TextLook::Display2 | TextLook::Display3 => Some("text-title font-semibold tracking-[-0.01em]"),
        TextLook::Inherit => None,
    }
}

fn ink_class(color: InkColor) -> Option<&'static str> {
    match color {
        InkColor::Primary => Some("text-ink"),
        InkColor::Secondary => Some("text-ink-secondary"),
        InkColor::Tertiary | InkColor::Disabled | InkColor::Placeholder => Some("text-ink-tertiary"),
        InkColor::Accent => Some("text-accent-text"),
        InkColor::Inherit => None,
    }
}

fn weight_class(weight: TextWeight) -> &'static str {
    match weight {
        TextWeight::Normal => "font-normal",
        TextWeight::Medium => "font-medium",
        TextWeight::Semibold | TextWeight::Bold => "font-semibold",
    }
}

const WASH: &str = "hover:[background-image:linear-gradient(var(--color-hover),var(--color-hover))] active:[background-image:linear-gradient(var(--color-pressed),var(--color-pressed))]";

fn section_face(variant: SectionVariant) -> Option<&'static str> {
    match variant {
        SectionVariant::Section => Some("bg-app"),
        SectionVariant::Transparent => None,
        SectionVariant::Muted => Some("bg-panel"),
    }
}

fn section_divider(side: SectionSide) -> &'static str {
    match side {
        SectionSide::Top => "border-t",
        SectionSide::Bottom => "border-b",
        SectionSide::Start => "border-s",
        SectionSide::End => "border-e",
    }
}

fn names_region(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| matches!(attribute.name, "aria-label" | "aria-labelledby") && attribute.value != dioxus::core::AttributeValue::None)
}

#[component]
pub fn Section(
    #[props(default = SectionVariant::Section)] variant: SectionVariant,
    #[props(default = SpacingStep::S4, into)] padding: SpacingStep,
    padding_block_start: Option<SpacingStep>,
    padding_block_end: Option<SpacingStep>,
    #[props(default)] dividers: Vec<SectionSide>,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let sides = dividers.iter().map(|side| section_divider(*side)).collect::<Vec<_>>().join(" ");
    let class = classes!(
        "min-w-0",
        section_face(variant),
        space::p(padding),
        padding_block_start.map(space::pt),
        padding_block_end.map(space::pb),
        (!dividers.is_empty()).then_some("border-line"),
        sides,
        class,
    );
    let tag = if names_region(&attributes) { "section" } else { "div" };
    let mut own = styled([], style.as_deref());
    own.push(attribute("class", class));
    tagged(tag, merged(attributes, own), children)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 이름이_있는_구획만_구획_요소다() {
        assert!(names_region(&[attribute("aria-label", "이름".to_owned())]));
        assert!(names_region(&[attribute("aria-labelledby", "a".to_owned())]));
        assert!(!names_region(&[attribute("aria-label", None), attribute("role", "group".to_owned())]));
    }
}
