use ui_base::prelude::*;

use super::hooks::merged;
use super::layer::Rule;
use super::layout::{attribute, styled, tagged};

jskit::string_enum! {
    pub enum TextType {
        Body = "body", Label = "label", Supporting = "supporting", Large = "large", Code = "code",
        Display1 = "display-1", Display2 = "display-2", Display3 = "display-3"
    }
    pub enum TextColor {
        Primary = "primary", Secondary = "secondary", Tertiary = "tertiary", Disabled = "disabled", Inherit = "inherit",
        Accent = "accent", Danger = "danger", Error = "error", Success = "success", Warning = "warning"
    }
    pub enum TextWeight { Normal = "normal", Medium = "medium", Semibold = "semibold", Bold = "bold" }
    pub enum WordBreak { Normal = "normal", BreakAll = "break-all", KeepAll = "keep-all", BreakWord = "break-word" }
    pub enum TextWrap { Wrap = "wrap", Nowrap = "nowrap", Balance = "balance", Pretty = "pretty" }
    pub enum TextJustify { Start = "start", Center = "center", End = "end" }
    pub enum DividerOrientation { Horizontal = "horizontal", Vertical = "vertical" }
}

fn type_class(r#type: TextType) -> &'static str {
    match r#type {
        TextType::Body => "text-body",
        TextType::Label => "text-body font-medium",
        TextType::Supporting => "text-meta",
        TextType::Large => "text-chat",
        TextType::Code => "font-mono text-code tracking-normal",
        TextType::Display1 | TextType::Display2 | TextType::Display3 => "text-title font-semibold tracking-[-0.01em]",
    }
}

fn color_class(color: TextColor) -> &'static str {
    match color {
        TextColor::Primary => "text-ink",
        TextColor::Secondary => "text-ink-secondary",
        TextColor::Tertiary | TextColor::Disabled => "text-ink-tertiary",
        TextColor::Inherit => "text-inherit",
        TextColor::Accent => "text-accent-text",
        TextColor::Danger | TextColor::Error => "text-danger",
        TextColor::Success => "text-success",
        TextColor::Warning => "text-warning",
    }
}

fn weight_class(weight: TextWeight) -> &'static str {
    match weight {
        TextWeight::Normal => "font-normal",
        TextWeight::Medium => "font-medium",
        TextWeight::Semibold | TextWeight::Bold => "font-semibold",
    }
}

fn clamp(lines: Option<i64>) -> (Option<&'static str>, Vec<Rule>) {
    match lines {
        None => (None, Vec::new()),
        Some(lines) if lines <= 1 => (Some("truncate"), Vec::new()),
        Some(lines) => (
            Some("overflow-hidden"),
            vec![
                ("display", Some("-webkit-box".to_owned())),
                ("-webkit-line-clamp", Some(lines.to_string())),
                ("-webkit-box-orient", Some("vertical".to_owned())),
            ],
        ),
    }
}

#[component]
pub fn Text(
    #[props(default = "span")] r#as: &'static str,
    #[props(default = TextType::Body)] r#type: TextType,
    color: Option<TextColor>,
    weight: Option<TextWeight>,
    max_lines: Option<i64>,
    #[props(default = false)] has_tabular_numbers: bool,
    word_break: Option<WordBreak>,
    text_wrap: Option<TextWrap>,
    justify: Option<TextJustify>,
    class: Option<String>,
    style: Option<String>,
    on_click: Option<EventHandler<MouseEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let (lines, rules) = clamp(max_lines);
    let class = classes!(
        type_class(r#type),
        color.map(color_class),
        weight.map(weight_class),
        lines,
        has_tabular_numbers.then_some("tabular-nums"),
        (word_break == Some(WordBreak::KeepAll)).then_some("break-keep"),
        (word_break == Some(WordBreak::BreakAll)).then_some("break-all"),
        (word_break == Some(WordBreak::BreakWord)).then_some("wrap-break-word"),
        (text_wrap == Some(TextWrap::Nowrap)).then_some("whitespace-nowrap"),
        (text_wrap == Some(TextWrap::Balance)).then_some("text-balance"),
        (text_wrap == Some(TextWrap::Pretty)).then_some("text-pretty"),
        (justify == Some(TextJustify::Center)).then_some("text-center"),
        (justify == Some(TextJustify::End)).then_some("text-end"),
        class,
    );
    let mut own = vec![attribute("class", class)];
    own.extend(styled(rules, style.as_deref()));
    own.extend(on_click.map(onclick));
    own.extend(reference.map(|reference| onmounted(reference.mount())));
    tagged(r#as, merged(attributes, own), children)
}

fn heading_class(level: u8) -> &'static str {
    match level {
        1 => "text-title font-semibold tracking-[-0.01em]",
        2 => "text-section font-semibold tracking-[-0.01em]",
        3 => "text-item font-semibold",
        _ => "text-body font-semibold",
    }
}

fn heading_tag(level: u8) -> &'static str {
    match level {
        1 => "h1",
        2 => "h2",
        3 => "h3",
        4 => "h4",
        5 => "h5",
        _ => "h6",
    }
}

#[component]
pub fn Heading(
    #[props(default = 2)] level: u8,
    accessibility_level: Option<u8>,
    r#type: Option<TextType>,
    #[props(default = TextColor::Primary)] color: TextColor,
    max_lines: Option<i64>,
    justify: Option<TextJustify>,
    text_wrap: Option<TextWrap>,
    class: Option<String>,
    style: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let (lines, rules) = clamp(max_lines);
    let class = classes!(
        if r#type.is_none() { heading_class(level) } else { "text-title font-semibold tracking-[-0.01em] tabular-nums" },
        "m-0",
        color_class(color),
        lines,
        (justify == Some(TextJustify::Center)).then_some("text-center"),
        (justify == Some(TextJustify::End)).then_some("text-end"),
        (text_wrap == Some(TextWrap::Balance)).then_some("text-balance"),
        (text_wrap == Some(TextWrap::Pretty)).then_some("text-pretty"),
        class,
    );
    let mut own = vec![attribute("class", class)];
    own.extend(styled(rules, style.as_deref()));
    own.extend(reference.map(|reference| onmounted(reference.mount())));
    tagged(heading_tag(accessibility_level.unwrap_or(level)), merged(attributes, own), children)
}

#[component]
pub fn Code(
    color: Option<TextColor>,
    class: Option<String>,
    style: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let all = merged(attributes, styled([], style.as_deref()));
    rsx! {
        code { class: classes!("ui-code-chip", color.map(color_class), class), ..all, {children} }
    }
}

#[component]
pub fn Kbd(keys: String, class: Option<String>, #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>) -> Element {
    rsx! {
        kbd { class: classes!("ui-kbd", class), ..attributes,
            for (at, key) in keys.split('+').enumerate() {
                span { key: "{at}", "{key}" }
            }
        }
    }
}

#[component]
pub fn Divider(#[props(default = DividerOrientation::Horizontal)] orientation: DividerOrientation, class: Option<String>) -> Element {
    match orientation {
        DividerOrientation::Vertical => rsx! {
            span { role: "separator", "aria-orientation": "vertical", class: classes!("w-px self-stretch shrink-0 bg-line", class) }
        },
        DividerOrientation::Horizontal => rsx! {
            hr { class: classes!("m-0 h-px w-full shrink-0 border-0 bg-line", class) }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 줄_수에_따라_자르는_법이_다르다() {
        assert_eq!(clamp(None), (None, Vec::new()));
        assert_eq!(clamp(Some(1)), (Some("truncate"), Vec::new()));
        let (class, rules) = clamp(Some(3));
        assert_eq!(class, Some("overflow-hidden"));
        assert_eq!(rules[1], ("-webkit-line-clamp", Some("3".to_owned())));
    }
}
