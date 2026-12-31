use std::cell::RefCell;
use std::collections::HashMap;

use jskit::re;
use jskit::regex::RegexExt;

mod table;

use table::{CONFLICTS, ORDERED_MODIFIERS, PARTS, POSTFIX_CONFLICTS, POSTFIX_LOOKUP};

const CACHE_LIMIT: usize = 500;

#[derive(Clone, Copy)]
enum Check {
    Any,
    AnyNonArbitrary,
    ArbitraryFamilyName,
    ArbitraryImage,
    ArbitraryLength,
    ArbitraryMaskPosition,
    ArbitraryNumber,
    ArbitraryPosition,
    ArbitraryShadow,
    ArbitrarySize,
    ArbitraryValue,
    ArbitraryVariable,
    ArbitraryVariableFamilyName,
    ArbitraryVariableImage,
    ArbitraryVariableLength,
    ArbitraryVariableMaskPosition,
    ArbitraryVariablePosition,
    ArbitraryVariableShadow,
    ArbitraryVariableSize,
    ArbitraryVariableWeight,
    ArbitraryWeight,
    Fraction,
    Integer,
    NamedContainerQuery,
    Number,
    Percent,
    TshirtSize,
}

struct Arbitrary<'a> {
    label: Option<&'a str>,
    value: &'a str,
}

fn arbitrary(text: &str, open: char, close: char) -> Option<Arbitrary<'_>> {
    let inner = text.strip_prefix(open)?.strip_suffix(close)?;
    if inner.is_empty() || inner.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return None;
    }
    if let Some((label, value)) = inner.split_once(':') {
        let word = |character: char| character.is_ascii_alphanumeric() || character == '_';
        let labelled = label.starts_with(word) && label.chars().all(|character| word(character) || character == '-');
        if labelled && !value.is_empty() {
            return Some(Arbitrary { label: Some(label), value });
        }
    }
    Some(Arbitrary { label: None, value: inner })
}

fn value_is(text: &str, label: impl Fn(&str) -> bool, value: impl Fn(&str) -> bool) -> bool {
    arbitrary(text, '[', ']').is_some_and(|found| found.label.map_or_else(|| value(found.value), label))
}

fn variable_is(text: &str, label: impl Fn(&str) -> bool, unlabelled: bool) -> bool {
    arbitrary(text, '(', ')').is_some_and(|found| found.label.map_or(unlabelled, label))
}

fn never(_: &str) -> bool {
    false
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && !jskit::num::parse(text).is_nan()
}

fn is_color_function(text: &str) -> bool {
    re!(r"(?i)^(rgba?|hsla?|hwb|(ok)?(lab|lch)|color-mix|color|light-dark|contrast-color|device-cmyk|--alpha)\(.+\)$").test(text)
}

fn is_length(text: &str) -> bool {
    re!(r"[0-9]+(%|px|r?em|[sdl]?v([hwib]|min|max)|pt|pc|in|cm|mm|Q|cap|ch|ex|r?lh|cq(w|h|i|b|min|max))|(?<![A-Za-z0-9_])(calc|min|max|clamp)\(.+\)|^--spacing\(.+\)|^0$").test(text)
        && !is_color_function(text)
}

fn is_mask_position(text: &str) -> bool {
    re!(r"(?i)^(?:_*[+-]?(?:[0-9]|\.[0-9])|[A-Za-z0-9_-]+\(|_*(?:inherit|initial|revert(?:-layer)?|unset)_*$)").test(text) && !is_color_function(text)
}

fn is_shadow(text: &str) -> bool {
    re!(r"^(inset_)?-?(([0-9]+)?\.?([0-9]+)[a-z]+|0)_-?(([0-9]+)?\.?([0-9]+)[a-z]+|0)").test(text)
}

fn is_image(text: &str) -> bool {
    re!(r"^(url|image|image-set|cross-fade|element|(repeating-)?(linear|radial|conic)-gradient)\(.+\)$").test(text)
}

fn is_decimal(text: &str) -> bool {
    let digits = |part: &str| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
    match text.split_once('.') {
        Some((whole, fraction)) => digits(whole) && digits(fraction),
        None => digits(text),
    }
}

fn is_named_container(text: &str) -> bool {
    text.strip_prefix("@container")
        .is_some_and(|rest| ["/", "-size/", "-normal/"].iter().any(|prefix| rest.strip_prefix(prefix).is_some_and(|name| !name.is_empty())))
}

impl Check {
    fn accepts(self, text: &str) -> bool {
        let size = |label: &str| matches!(label, "length" | "size" | "bg-size");
        let image = |label: &str| matches!(label, "image" | "url");
        let position = |label: &str| matches!(label, "position" | "percentage");
        let weight = |label: &str| matches!(label, "number" | "weight");
        match self {
            Check::Any => true,
            Check::AnyNonArbitrary => arbitrary(text, '[', ']').is_none() && arbitrary(text, '(', ')').is_none(),
            Check::ArbitraryFamilyName => value_is(text, |label| label == "family-name", never),
            Check::ArbitraryImage => value_is(text, image, is_image),
            Check::ArbitraryLength => value_is(text, |label| label == "length", is_length),
            Check::ArbitraryMaskPosition => value_is(text, |label| label != "color", is_mask_position),
            Check::ArbitraryNumber => value_is(text, |label| label == "number", is_number),
            Check::ArbitraryPosition => value_is(text, position, never),
            Check::ArbitraryShadow => value_is(text, |label| label == "shadow", is_shadow),
            Check::ArbitrarySize => value_is(text, size, never),
            Check::ArbitraryValue => arbitrary(text, '[', ']').is_some(),
            Check::ArbitraryVariable => arbitrary(text, '(', ')').is_some(),
            Check::ArbitraryVariableFamilyName => variable_is(text, |label| label == "family-name", false),
            Check::ArbitraryVariableImage => variable_is(text, image, false),
            Check::ArbitraryVariableLength => variable_is(text, |label| label == "length", false),
            Check::ArbitraryVariableMaskPosition => variable_is(text, |label| label != "color", true),
            Check::ArbitraryVariablePosition => variable_is(text, position, false),
            Check::ArbitraryVariableShadow => variable_is(text, |label| label == "shadow", true),
            Check::ArbitraryVariableSize => variable_is(text, size, false),
            Check::ArbitraryVariableWeight => variable_is(text, weight, true),
            Check::ArbitraryWeight => value_is(text, weight, |_| true),
            Check::Fraction => text.split_once('/').is_some_and(|(top, bottom)| is_decimal(top) && is_decimal(bottom)),
            Check::Integer => is_number(text) && jskit::num::parse(text).fract() == 0.0,
            Check::NamedContainerQuery => is_named_container(text),
            Check::Number => is_number(text),
            Check::Percent => text.strip_suffix('%').is_some_and(is_number),
            Check::TshirtSize => {
                ["xs", "sm", "md", "lg", "xl"].iter().any(|unit| text.strip_suffix(unit).is_some_and(|count| count.is_empty() || is_decimal(count)))
            }
        }
    }
}

#[derive(Clone, PartialEq)]
enum Group {
    Known(u16),
    Property(String),
}

fn find_group(rest: Option<&str>, part: usize) -> Option<u16> {
    let part = &PARTS[part];
    let Some(rest) = rest else { return part.group };
    let (head, tail) = rest.split_once('-').map_or((rest, None), |(head, tail)| (head, Some(tail)));
    if let Ok(index) = part.next.binary_search_by(|(key, _)| (*key).cmp(head))
        && let Some(group) = find_group(tail, part.next[index].1.into())
    {
        return Some(group);
    }
    part.checks.iter().find(|(check, _)| check.accepts(rest)).map(|(_, group)| *group)
}

fn group_of(class: &str) -> Option<Group> {
    if let Some(inner) = class.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
        let property = inner.split_once(':')?.0;
        return (!property.is_empty()).then(|| Group::Property(property.to_owned()));
    }
    let start = class.strip_prefix('-').unwrap_or(class);
    find_group(Some(start), 0).map(Group::Known)
}

struct Parsed<'a> {
    modifiers: Vec<&'a str>,
    important: bool,
    base: &'a str,
    postfix: Option<usize>,
}

fn parse(class: &str) -> Parsed<'_> {
    let bytes = class.as_bytes();
    let mut modifiers = Vec::new();
    let (mut brackets, mut parens, mut start) = (0i32, 0i32, 0);
    let mut postfix = None;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if brackets == 0 && parens == 0 {
            if byte == b':' {
                modifiers.push(&class[start..index]);
                start = index + 1;
                index += 1;
                continue;
            }
            if byte == b'/' {
                postfix = Some(index);
                index += 1;
                continue;
            }
        }
        match byte {
            b'[' => brackets += 1,
            b']' => brackets -= 1,
            b'(' => parens += 1,
            b')' => parens -= 1,
            b'\\' => index += 1,
            b'"' | b'\'' => {
                index += 1;
                while index < bytes.len() {
                    if bytes[index] == b'\\' {
                        index += 1;
                    } else if bytes[index] == byte {
                        break;
                    }
                    index += 1;
                }
            }
            _ => {}
        }
        index += 1;
    }
    let named = &class[start..];
    let front = named.starts_with('!');
    let (base, important) = match (named.strip_suffix('!'), named.strip_prefix('!')) {
        (Some(base), _) | (None, Some(base)) => (base, true),
        _ => (named, false),
    };
    let postfix = postfix.filter(|at| *at > start).map(|at| at - start - usize::from(front)).filter(|at| *at > 0);
    Parsed { modifiers, important, base, postfix }
}

fn variant_of(mut modifiers: Vec<&str>) -> String {
    let is_fixed = |modifier: &str| modifier.starts_with('[') || ORDERED_MODIFIERS.contains(&modifier);
    for run in modifiers.split_mut(|modifier| is_fixed(modifier)) {
        run.sort_unstable();
    }
    modifiers.join(":")
}

fn resolve(parsed: &Parsed<'_>) -> Option<(Group, bool)> {
    let Some(at) = parsed.postfix else { return group_of(parsed.base).map(|group| (group, false)) };
    match group_of(parsed.base.get(..at).unwrap_or(parsed.base)) {
        Some(Group::Known(group)) if POSTFIX_LOOKUP.contains(&group) => match group_of(parsed.base) {
            Some(whole) if whole != Group::Known(group) => Some((whole, false)),
            _ => Some((Group::Known(group), true)),
        },
        Some(group) => Some((group, true)),
        None => group_of(parsed.base).map(|group| (group, false)),
    }
}

fn merge(classes: &str) -> String {
    let mut taken: Vec<(String, Group)> = Vec::new();
    let mut kept = Vec::new();
    for class in classes.split_whitespace().rev() {
        let parsed = parse(class);
        let Some((group, has_postfix)) = resolve(&parsed) else {
            kept.push(class);
            continue;
        };
        let mut variant = variant_of(parsed.modifiers);
        if parsed.important {
            variant.push('!');
        }
        if taken.iter().any(|(known, taken)| *known == variant && *taken == group) {
            continue;
        }
        if let Group::Known(id) = group {
            let extra = POSTFIX_CONFLICTS.iter().find(|(owner, _)| has_postfix && *owner == id).map_or(&[][..], |(_, groups)| groups);
            taken.extend(CONFLICTS[usize::from(id)].iter().chain(extra).map(|other| (variant.clone(), Group::Known(*other))));
        }
        taken.push((variant, group));
        kept.push(class);
    }
    kept.reverse();
    kept.join(" ")
}

#[derive(Default)]
struct Cache {
    recent: HashMap<String, String>,
    older: HashMap<String, String>,
}

impl Cache {
    fn get(&mut self, classes: &str) -> Option<String> {
        if let Some(known) = self.recent.get(classes) {
            return Some(known.clone());
        }
        let (key, known) = self.older.remove_entry(classes)?;
        self.keep(key, known.clone());
        Some(known)
    }

    fn keep(&mut self, classes: String, merged: String) {
        if self.recent.len() >= CACHE_LIMIT {
            self.older = std::mem::take(&mut self.recent);
        }
        self.recent.insert(classes, merged);
    }
}

thread_local! {
    static CACHE: RefCell<Cache> = RefCell::default();
}

fn merged(classes: &str) -> String {
    CACHE.with_borrow_mut(|cache| {
        cache.get(classes).unwrap_or_else(|| {
            let result = merge(classes);
            cache.keep(classes.to_owned(), result.clone());
            result
        })
    })
}

pub fn cn(classes: &[&str]) -> String {
    ClassList::of(classes).merge()
}

pub trait ClassPart {
    fn class_part(&self) -> &str;
}

impl ClassPart for str {
    fn class_part(&self) -> &str {
        self
    }
}

impl ClassPart for String {
    fn class_part(&self) -> &str {
        self
    }
}

impl<T: ClassPart + ?Sized> ClassPart for &T {
    fn class_part(&self) -> &str {
        (**self).class_part()
    }
}

impl<T: ClassPart> ClassPart for Option<T> {
    fn class_part(&self) -> &str {
        self.as_ref().map_or("", ClassPart::class_part)
    }
}

#[derive(Default)]
pub struct ClassList(String);

impl ClassList {
    fn of(classes: &[&str]) -> Self {
        let mut list = ClassList::default();
        for class in classes {
            list.push(class);
        }
        list
    }

    pub fn push(&mut self, part: &(impl ClassPart + ?Sized)) {
        let part = part.class_part();
        if part.is_empty() {
            return;
        }
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        self.0.push_str(part);
    }

    pub fn merge(&self) -> String {
        merged(&self.0)
    }
}

#[macro_export]
macro_rules! classes {
    ($($part:expr $(=> $when:expr)?),* $(,)?) => {{
        let mut list = $crate::cn::ClassList::default();
        $(if true $(&& $when)? { list.push(&$part); })*
        list.merge()
    }};
}
