use std::cell::RefCell;
use std::collections::HashSet;

use dioxus::core::{Attribute, AttributeValue, SuperFrom};
use jskit::num;

#[derive(Clone, Debug, PartialEq)]
pub enum Length {
    Px(f64),
    Css(String),
}

impl Length {
    pub fn css(&self) -> String {
        match self {
            Length::Px(value) => px(*value),
            Length::Css(text) => text.clone(),
        }
    }
}

pub struct LengthMarker;

macro_rules! length_from {
    ($($from:ty => |$value:ident| $length:expr),+ $(,)?) => {$(
        impl From<$from> for Length {
            fn from($value: $from) -> Self {
                $length
            }
        }

        impl SuperFrom<$from, LengthMarker> for Option<Length> {
            fn super_from(value: $from) -> Self {
                Some(Length::from(value))
            }
        }
    )+};
}

length_from! {
    i32 => |value| Length::Px(f64::from(value)),
    i64 => |value| Length::Px(value as f64),
    f64 => |value| Length::Px(value),
    String => |value| Length::Css(value),
    &str => |value| Length::Css(value.to_owned()),
}

pub(crate) type Rule = (&'static str, Option<String>);

pub(crate) fn px(value: f64) -> String {
    format!("{}px", num::to_string(value))
}

pub(crate) fn declarations(css: &str) -> Vec<(&str, &str)> {
    let mut found = Vec::new();
    let mut depth = 0usize;
    let mut quote = None;
    let mut start = 0;
    let mut colon = None;
    for (at, character) in css.char_indices().chain([(css.len(), ';')]) {
        match (quote, character) {
            (Some(open), _) if at < css.len() => {
                if character == open {
                    quote = None;
                }
            }
            (None, '"' | '\'') => quote = Some(character),
            (None, '(') => depth += 1,
            (None, ')') => depth = depth.saturating_sub(1),
            (None, ':') if depth == 0 && colon.is_none() => colon = Some(at),
            (_, ';') if depth == 0 || at == css.len() => {
                if let Some(colon) = colon.take() {
                    let (name, value) = (css[start..colon].trim(), css[colon + 1..at].trim());
                    if !name.is_empty() && !value.is_empty() {
                        found.push((name, value));
                    }
                }
                start = at + 1;
            }
            _ => {}
        }
    }
    found
}

fn interned(name: &str) -> &'static str {
    thread_local! {
        static NAMES: RefCell<HashSet<&'static str>> = RefCell::new(HashSet::new());
    }
    NAMES.with_borrow_mut(|names| {
        if let Some(known) = names.get(name) {
            return *known;
        }
        let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
        names.insert(leaked);
        leaked
    })
}

pub(crate) fn joined(under: Option<&str>, over: Option<&str>) -> Option<String> {
    match (under, over) {
        (Some(under), Some(over)) => Some(format!("{under};{over}")),
        (one, other) => one.or(other).map(str::to_owned),
    }
}

pub(crate) fn styled(rules: impl IntoIterator<Item = Rule>, style: Option<&str>) -> Vec<Attribute> {
    let mut all: Vec<Rule> = rules.into_iter().collect();
    for (name, value) in declarations(style.unwrap_or_default()) {
        all.retain(|(own, _)| *own != name);
        all.push((interned(name), Some(value.to_owned())));
    }
    all.sort_by_key(|(name, _)| *name);
    all.into_iter()
        .map(|(name, value)| Attribute { name, value: value.map_or(AttributeValue::None, AttributeValue::Text), namespace: Some("style"), volatile: false })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 선언을_괄호와_따옴표_밖에서만_자른다() {
        assert_eq!(
            declarations("width: calc(100% - 8px); --a:1;background: url(\"a;b:c\") ; ;height:"),
            [("width", "calc(100% - 8px)"), ("--a", "1"), ("background", "url(\"a;b:c\")")]
        );
        assert_eq!(declarations(""), []);
    }

    #[test]
    fn 바깥_선언이_제_선언을_이기고_이름순으로_선다() {
        let styles = styled([("width", Some("10px".to_owned())), ("gap", None)], Some("width: 50%; color: red"));
        let found: Vec<(&str, Option<String>)> = styles
            .iter()
            .map(|attribute| (attribute.name, if let AttributeValue::Text(text) = &attribute.value { Some(text.clone()) } else { None }))
            .collect();
        assert_eq!(found, [("color", Some("red".to_owned())), ("gap", None), ("width", Some("50%".to_owned()))]);
    }

    #[test]
    fn 길이는_수면_px_글이면_그대로다() {
        assert_eq!(Length::from(12).css(), "12px");
        assert_eq!(Length::from(12.5).css(), "12.5px");
        assert_eq!(Length::from("60%").css(), "60%");
    }
}
