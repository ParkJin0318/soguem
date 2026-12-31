use ui_base::icons::{
    self, Check, ChevronDown, ChevronLeft, ChevronRight, ChevronUp, CircleAlert, CircleCheck, Ellipsis, ExternalLink, Info, Minus, Plus, Search, TriangleAlert,
    Wrench, X,
};
use ui_base::prelude::*;

use super::{TextLook, look_class};
use crate::ui::hooks::{emit, merged};
use crate::ui::layout::{attribute, text_of};

jskit::string_enum! {
    pub enum IconName {
        Close = "close", Check = "check", ChevronDown = "chevronDown", ChevronUp = "chevronUp", ChevronLeft = "chevronLeft",
        ChevronRight = "chevronRight", Success = "success", Error = "error", Warning = "warning", Info = "info", Wrench = "wrench",
        ExternalLink = "externalLink", Search = "search", MoreHorizontal = "moreHorizontal", Plus = "plus", Minus = "minus"
    }
    pub enum IconSize { Xsm = "xsm", Sm = "sm", Md = "md", Lg = "lg" }
    pub enum IconColor {
        Inherit = "inherit", Primary = "primary", Secondary = "secondary", Tertiary = "tertiary", Accent = "accent", Success = "success",
        Error = "error", Warning = "warning", Info = "info"
    }
    pub enum InfoTipSize { Xsm = "xsm", Sm = "sm" }
}

impl IconName {
    pub fn glyph(self) -> LucideIcon {
        match self {
            IconName::Close => X,
            IconName::Check => Check,
            IconName::ChevronDown => ChevronDown,
            IconName::ChevronUp => ChevronUp,
            IconName::ChevronLeft => ChevronLeft,
            IconName::ChevronRight => ChevronRight,
            IconName::Success => CircleCheck,
            IconName::Error => CircleAlert,
            IconName::Warning => TriangleAlert,
            IconName::Info => Info,
            IconName::Wrench => Wrench,
            IconName::ExternalLink => ExternalLink,
            IconName::Search => Search,
            IconName::MoreHorizontal => Ellipsis,
            IconName::Plus => Plus,
            IconName::Minus => Minus,
        }
    }
}

fn icon_px(size: IconSize) -> f64 {
    match size {
        IconSize::Xsm => 12.0,
        IconSize::Sm => 16.0,
        IconSize::Md => 20.0,
        IconSize::Lg => 24.0,
    }
}

fn icon_ink(color: IconColor) -> Option<&'static str> {
    match color {
        IconColor::Inherit => None,
        IconColor::Primary => Some("text-ink"),
        IconColor::Secondary => Some("text-ink-secondary"),
        IconColor::Tertiary => Some("text-ink-tertiary"),
        IconColor::Accent => Some("text-accent-text"),
        IconColor::Success => Some("text-success"),
        IconColor::Error => Some("text-danger"),
        IconColor::Warning => Some("text-warning"),
        IconColor::Info => Some("text-info"),
    }
}

pub(crate) fn glyph(icon: LucideIcon, size: f64, class: String, attributes: Vec<Attribute>) -> Element {
    icon(icons::IconProps { size, class, stroke_width: 2.0, color: "currentColor".to_owned(), fill: "none".to_owned(), attributes })
}

#[derive(Clone, Copy, Debug)]
pub struct IconGlyph(pub LucideIcon);

impl PartialEq for IconGlyph {
    fn eq(&self, other: &Self) -> bool {
        self.0 as usize == other.0 as usize
    }
}

impl From<LucideIcon> for IconGlyph {
    fn from(icon: LucideIcon) -> Self {
        IconGlyph(icon)
    }
}

impl From<IconName> for IconGlyph {
    fn from(name: IconName) -> Self {
        IconGlyph(name.glyph())
    }
}

#[component]
pub fn Icon(
    #[props(into)] icon: IconGlyph,
    #[props(default = IconSize::Sm)] size: IconSize,
    #[props(default = IconColor::Inherit)] color: IconColor,
    label: Option<String>,
    class: Option<String>,
) -> Element {
    let naming = match label {
        None => vec![attribute("aria-hidden", "true".to_owned())],
        Some(label) => vec![attribute("aria-label", label), attribute("role", "img".to_owned())],
    };
    glyph(icon.0, icon_px(size), classes!(icon_ink(color), class), naming)
}

#[component]
pub fn InfoTip(content: Element, label: Option<String>, #[props(default = InfoTipSize::Sm)] size: InfoTipSize) -> Element {
    rsx! {
        button {
            r#type: "button",
            "aria-label": label.unwrap_or_else(|| t!("Help")),
            title: text_of(&content),
            class: "inline-flex flex-none items-center justify-center rounded-full p-0.5 align-middle text-ink-tertiary transition-colors duration-(--duration-hover) hover:text-ink-secondary motion-reduce:transition-none",
            Info { size: if size == InfoTipSize::Xsm { 12 } else { 16 } }
        }
    }
}

fn rel_text(rel: Option<&str>, opens_tab: bool) -> Option<String> {
    let mut tokens: Vec<&str> = Vec::new();
    for token in rel.unwrap_or_default().split_whitespace().chain(opens_tab.then_some(["noopener", "noreferrer"]).into_iter().flatten()) {
        if !tokens.contains(&token) {
            tokens.push(token);
        }
    }
    (!tokens.is_empty()).then(|| tokens.join(" "))
}

#[component]
pub fn Link(
    href: Option<String>,
    target: Option<String>,
    rel: Option<String>,
    on_click: Option<EventHandler<MouseEvent>>,
    #[props(default = false)] is_standalone: bool,
    r#type: Option<TextLook>,
    #[props(default = false)] is_external_link: bool,
    #[props(default = false)] is_disabled: bool,
    tooltip: Option<String>,
    title: Option<String>,
    label: Option<String>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let look = r#type.or(is_standalone.then_some(TextLook::Body)).and_then(look_class);
    let class = classes!("ui-link", look, is_disabled.then_some("cursor-not-allowed opacity-50 hover:no-underline"), class);
    let press = move |event: MouseEvent| {
        if is_disabled {
            event.prevent_default();
            return;
        }
        emit(on_click, event);
    };
    let mut own = vec![attribute("title", tooltip.or(title)), attribute("aria-disabled", is_disabled.then(|| "true".to_owned())), onclick(press)];
    own.extend(label.map(|label| attribute("aria-label", label)));
    let all = merged(attributes, own);
    let Some(href) = href else {
        return rsx! {
            button { r#type: "button", class, ..all, {children} }
        };
    };
    let rel = rel_text(rel.as_deref(), is_external_link || target.as_deref() == Some("_blank"));
    rsx! {
        a { href: "{href}", target: if is_external_link { Some("_blank".to_owned()) } else { target }, rel, class, ..all,
            {children}
            if is_external_link {
                ExternalLink { size: 14, class: "ms-0.5 inline-block align-[-0.125em]" }
                span { class: "sr-only", {t!("(opens in a new window)")} }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 새_창_링크는_출처를_감춘다() {
        assert_eq!(rel_text(None, false), None);
        assert_eq!(rel_text(Some("  "), false), None);
        assert_eq!(rel_text(None, true).as_deref(), Some("noopener noreferrer"));
        assert_eq!(rel_text(Some("nofollow  noopener nofollow"), true).as_deref(), Some("nofollow noopener noreferrer"));
    }

    #[test]
    fn 이름으로_부른_그림이_같은_그림이다() {
        assert!(IconGlyph::from(IconName::Close) == IconGlyph::from(X as LucideIcon));
        assert_eq!(IconName::parse("moreHorizontal"), Some(IconName::MoreHorizontal));
    }
}
