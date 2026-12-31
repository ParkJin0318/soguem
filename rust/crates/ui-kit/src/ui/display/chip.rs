use ui_base::icons::X;
use ui_base::prelude::*;

use super::WASH;
use crate::ui::hooks::{emit, merged};
use crate::ui::layout::{attribute, taken};

jskit::string_enum! {
    pub enum BadgeVariant {
        Neutral = "neutral", Info = "info", Success = "success", Warning = "warning", Error = "error", Accent = "accent",
        WarningMuted = "warning-muted", ErrorMuted = "error-muted", Blue = "blue", Cyan = "cyan", Green = "green", Orange = "orange",
        Pink = "pink", Purple = "purple", Red = "red", Teal = "teal", Yellow = "yellow"
    }
    pub enum TokenColor {
        Default = "default", Red = "red", Orange = "orange", Yellow = "yellow", Green = "green", Teal = "teal", Cyan = "cyan",
        Blue = "blue", Purple = "purple", Pink = "pink", Gray = "gray"
    }
    pub enum TokenSize { Sm = "sm", Md = "md" }
    pub enum StatusDotVariant { Success = "success", Warning = "warning", Error = "error", Accent = "accent", Neutral = "neutral" }
}

fn badge_tone(variant: BadgeVariant) -> Option<&'static str> {
    match variant {
        BadgeVariant::Neutral => None,
        BadgeVariant::Error => Some("danger"),
        BadgeVariant::ErrorMuted => Some("danger-muted"),
        other => Some(other.as_str()),
    }
}

#[derive(Clone, PartialEq)]
pub enum BadgeLabel {
    Count(i64),
    Node(Element),
}

impl From<i32> for BadgeLabel {
    fn from(count: i32) -> Self {
        BadgeLabel::Count(i64::from(count))
    }
}

impl From<i64> for BadgeLabel {
    fn from(count: i64) -> Self {
        BadgeLabel::Count(count)
    }
}

impl From<usize> for BadgeLabel {
    fn from(count: usize) -> Self {
        BadgeLabel::Count(count as i64)
    }
}

impl From<&str> for BadgeLabel {
    fn from(text: &str) -> Self {
        BadgeLabel::Node(rsx! { "{text}" })
    }
}

impl From<String> for BadgeLabel {
    fn from(text: String) -> Self {
        BadgeLabel::from(text.as_str())
    }
}

impl From<Element> for BadgeLabel {
    fn from(element: Element) -> Self {
        BadgeLabel::Node(element)
    }
}

#[component]
pub fn Badge(
    #[props(default = BadgeVariant::Neutral)] variant: BadgeVariant,
    #[props(into)] label: BadgeLabel,
    icon: Option<Element>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let is_count = matches!(label, BadgeLabel::Count(_));
    let label = match label {
        BadgeLabel::Count(count) => rsx! { "{count}" },
        BadgeLabel::Node(element) => element,
    };
    rsx! {
        span { "data-tone": badge_tone(variant), class: classes!("ui-chip", is_count.then_some("tabular-nums"), class), ..attributes,
            {icon}
            span { class: "truncate", {label} }
        }
    }
}

fn token_tone(color: TokenColor) -> Option<&'static str> {
    match color {
        TokenColor::Default | TokenColor::Gray => None,
        other => Some(other.as_str()),
    }
}

#[component]
pub fn Token(
    label: String,
    icon: Option<Element>,
    end_content: Option<Element>,
    on_remove: Option<EventHandler<MouseEvent>>,
    on_click: Option<EventHandler<MouseEvent>>,
    #[props(default = TokenSize::Md)] size: TokenSize,
    #[props(default = TokenColor::Default)] color: TokenColor,
    #[props(default = false)] is_disabled: bool,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let tone = token_tone(color);
    let is_pressable = on_click.is_some();
    rsx! {
        span {
            "data-tone": tone,
            "data-size": (size == TokenSize::Sm).then_some("sm"),
            "aria-disabled": is_disabled.then_some("true"),
            class: classes!(
                "ui-chip",
                is_disabled.then_some("opacity-50"),
                is_pressable.then_some("relative has-[[data-token-press]:focus-visible]:outline-2 has-[[data-token-press]:focus-visible]:outline-offset-2 has-[[data-token-press]:focus-visible]:outline-focus"),
                (is_pressable && !is_disabled && tone.is_none()).then_some(WASH),
                class,
            ),
            ..attributes,
            {icon}
            if is_pressable {
                button {
                    r#type: "button",
                    "data-token-press": "",
                    disabled: is_disabled,
                    onclick: move |event| emit(on_click, event),
                    class: "min-w-0 truncate outline-none after:absolute after:inset-0 after:rounded-full",
                    "{label}"
                }
            } else {
                span { class: "truncate", "{label}" }
            }
            {end_content}
            if on_remove.is_some() {
                button {
                    r#type: "button",
                    class: "ui-chip-remove relative",
                    "aria-label": t!("Remove {label}", label = label),
                    title: t!("Remove"),
                    disabled: is_disabled,
                    onclick: move |event| emit(on_remove, event),
                    X { size: 12 }
                }
            }
        }
    }
}

fn dot_tone(variant: StatusDotVariant) -> Option<&'static str> {
    match variant {
        StatusDotVariant::Neutral => None,
        StatusDotVariant::Error => Some("danger"),
        other => Some(other.as_str()),
    }
}

#[component]
pub fn StatusDot(
    #[props(default = StatusDotVariant::Neutral)] variant: StatusDotVariant,
    #[props(default = false)] is_pulsing: bool,
    label: Option<String>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let mut attributes = attributes;
    let hidden = taken(&mut attributes, "aria-hidden");
    let label = label.filter(|label| !label.is_empty());
    let hidden = if label.is_none() { Some("true".to_owned()) } else { hidden };
    let all = merged(
        attributes,
        [
            attribute("aria-hidden", hidden),
            attribute("role", label.is_some().then(|| "img".to_owned())),
            attribute("aria-label", label),
            attribute("data-tone", dot_tone(variant).map(str::to_owned)),
            attribute("data-pulse", is_pulsing.then(|| "true".to_owned())),
        ],
    );
    rsx! {
        span { class: classes!("ui-status-dot", is_pulsing.then_some("motion-reduce:animate-none"), class), ..all }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 바탕_빛깔은_위험만_이름이_다르다() {
        assert_eq!(badge_tone(BadgeVariant::Neutral), None);
        assert_eq!(badge_tone(BadgeVariant::Error), Some("danger"));
        assert_eq!(badge_tone(BadgeVariant::ErrorMuted), Some("danger-muted"));
        assert_eq!(badge_tone(BadgeVariant::WarningMuted), Some("warning-muted"));
        assert_eq!(token_tone(TokenColor::Gray), None);
        assert_eq!(token_tone(TokenColor::Teal), Some("teal"));
        assert_eq!(dot_tone(StatusDotVariant::Error), Some("danger"));
        assert_eq!(dot_tone(StatusDotVariant::Neutral), None);
    }

    #[test]
    fn 수와_글을_이름표로_받는다() {
        assert!(BadgeLabel::from(3) == BadgeLabel::Count(3));
        assert!(BadgeLabel::from(3usize) == BadgeLabel::Count(3));
        assert!(matches!(BadgeLabel::from("새 글"), BadgeLabel::Node(_)));
    }
}
