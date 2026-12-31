use jskit::text;
use serde::Deserialize;
use shared_protocol::{BrowserInput, BrowserKeyEvent};
use web_sys::{KeyboardEvent, MouseEvent};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyLike {
    pub key: String,
    pub code: String,
    pub alt_key: bool,
    pub ctrl_key: bool,
    pub meta_key: bool,
    pub shift_key: bool,
}

impl From<&KeyboardEvent> for KeyLike {
    fn from(event: &KeyboardEvent) -> Self {
        KeyLike {
            key: event.key(),
            code: event.code(),
            alt_key: event.alt_key(),
            ctrl_key: event.ctrl_key(),
            meta_key: event.meta_key(),
            shift_key: event.shift_key(),
        }
    }
}

struct Named {
    text: Option<&'static str>,
    key_code: i64,
}

fn named(key: &str) -> Option<Named> {
    let (text, key_code) = match key {
        "Enter" => (Some("\r"), 13),
        "Tab" => (Some("\t"), 9),
        "Backspace" => (None, 8),
        "Escape" => (None, 27),
        "ArrowLeft" => (None, 37),
        "ArrowUp" => (None, 38),
        "ArrowRight" => (None, 39),
        "ArrowDown" => (None, 40),
        "Delete" => (None, 46),
        "Home" => (None, 36),
        "End" => (None, 35),
        "PageUp" => (None, 33),
        "PageDown" => (None, 34),
        "Shift" => (None, 16),
        "Control" => (None, 17),
        "Alt" => (None, 18),
        "Meta" => (None, 91),
        "CapsLock" => (None, 20),
        _ => return None,
    };
    Some(Named { text, key_code })
}

fn physical(code: &str) -> Option<i64> {
    let single = |prefix: &str| code.strip_prefix(prefix).and_then(|rest| <[u8; 1]>::try_from(rest.as_bytes()).ok()).map(|[byte]| byte);
    if let Some(letter) = single("Key").filter(u8::is_ascii_uppercase) {
        return Some(i64::from(letter));
    }
    if let Some(digit) = single("Digit").filter(u8::is_ascii_digit) {
        return Some(i64::from(digit));
    }
    if let Some(digit) = single("Numpad").filter(u8::is_ascii_digit) {
        return Some(96 + i64::from(digit - b'0'));
    }
    if let Some(number) =
        code.strip_prefix('F').filter(|rest| !rest.starts_with(['0', '+'])).and_then(|rest| rest.parse::<i64>().ok()).filter(|number| (1..=12).contains(number))
    {
        return Some(111 + number);
    }
    Some(match code {
        "Space" => 32,
        "Minus" => 189,
        "Equal" => 187,
        "BracketLeft" => 219,
        "BracketRight" => 221,
        "Backslash" => 220,
        "Semicolon" => 186,
        "Quote" => 222,
        "Backquote" => 192,
        "Comma" => 188,
        "Period" => 190,
        "Slash" => 191,
        "IntlBackslash" => 226,
        _ => return None,
    })
}

pub fn key_code_of(event: &KeyLike) -> i64 {
    physical(&event.code).or_else(|| named(&event.key).map(|named| named.key_code)).unwrap_or(0)
}

const fn bits(alt: bool, ctrl: bool, meta: bool, shift: bool) -> i64 {
    alt as i64 | (ctrl as i64) << 1 | (meta as i64) << 2 | (shift as i64) << 3
}

pub fn modifiers_of(event: &MouseEvent) -> i64 {
    bits(event.alt_key(), event.ctrl_key(), event.meta_key(), event.shift_key())
}

pub fn key_modifiers_of(event: &KeyLike) -> i64 {
    bits(event.alt_key, event.ctrl_key, event.meta_key, event.shift_key)
}

pub fn edit_commands(event: &KeyLike) -> Option<Vec<String>> {
    if !event.meta_key || event.ctrl_key {
        return None;
    }
    let key = if text::len(&event.key) == 1 { event.key.to_lowercase() } else { event.key.clone() };
    let command = match (key.as_str(), event.shift_key) {
        ("a", false) => "selectAll",
        ("z", false) => "undo",
        ("z", true) => "redo",
        ("ArrowLeft", false) => "moveToBeginningOfLine",
        ("ArrowLeft", true) => "moveToBeginningOfLineAndModifySelection",
        ("ArrowRight", false) => "moveToEndOfLine",
        ("ArrowRight", true) => "moveToEndOfLineAndModifySelection",
        ("ArrowUp", false) => "moveToBeginningOfDocument",
        ("ArrowUp", true) => "moveToBeginningOfDocumentAndModifySelection",
        ("ArrowDown", false) => "moveToEndOfDocument",
        ("ArrowDown", true) => "moveToEndOfDocumentAndModifySelection",
        ("Backspace", _) => "deleteToBeginningOfLine",
        _ => return None,
    };
    Some(vec![command.to_owned()])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyPhase {
    Down,
    Up,
}

pub fn key_input(event: &KeyLike, phase: KeyPhase) -> Option<BrowserInput> {
    let down = phase == KeyPhase::Down;
    let commands = if down { edit_commands(event) } else { None };
    if event.meta_key && down && commands.is_none() {
        return None;
    }
    let printable = event.key.chars().count() == 1;
    let typed = || named(&event.key).and_then(|named| named.text).map(str::to_owned).or_else(|| printable.then(|| event.key.clone()));
    let text = if down && !event.meta_key && !event.ctrl_key { typed() } else { None };
    let modifiers = key_modifiers_of(event);
    Some(BrowserInput::Key {
        event: match (phase, &text) {
            (KeyPhase::Up, _) => BrowserKeyEvent::KeyUp,
            (KeyPhase::Down, Some(_)) => BrowserKeyEvent::KeyDown,
            (KeyPhase::Down, None) => BrowserKeyEvent::RawKeyDown,
        },
        key: text::slice(&event.key, 0, 32).to_owned(),
        code: text::slice(&event.code, 0, 32).to_owned(),
        text,
        key_code: key_code_of(event),
        modifiers: (modifiers != 0).then_some(modifiers),
        commands,
    })
}
