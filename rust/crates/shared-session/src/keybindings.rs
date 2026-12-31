use std::borrow::Cow;

use indexmap::IndexMap;
use jskit::text::{is_space, len, trim};
use serde::{Deserialize, Serialize};

jskit::string_enum! {
    pub enum KeyContext { Global = "Global", Chat = "Chat", Autocomplete = "Autocomplete", Task = "Task" }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyBindingBlock {
    pub context: String,
    pub bindings: IndexMap<String, Option<String>>,
}

const DEFAULT_KEY_BINDINGS: &[(KeyContext, &[(&str, &str)])] = &[
    (
        KeyContext::Global,
        &[("ctrl+c", "app:interrupt"), ("ctrl+d", "app:exit"), ("ctrl+t", "app:toggleTodos"), ("ctrl+o", "app:toggleTranscript"), ("ctrl+r", "history:search")],
    ),
    (
        KeyContext::Chat,
        &[
            ("escape", "chat:cancel"),
            ("ctrl+l", "chat:clearInput"),
            ("ctrl+x ctrl+k", "chat:killAgents"),
            ("shift+tab", "chat:cycleMode"),
            ("meta+p", "chat:modelPicker"),
            ("meta+o", "chat:fastMode"),
            ("enter", "chat:submit"),
            ("ctrl+x enter", "chat:queueSubmit"),
            ("ctrl+x ctrl+s", "chat:sendNow"),
            ("ctrl+enter", "chat:sendNow"),
            ("ctrl+j", "chat:newline"),
            ("up", "history:previous"),
            ("down", "history:next"),
            ("ctrl+_", "chat:undo"),
            ("ctrl+-", "chat:undo"),
            ("ctrl+shift+-", "chat:undo"),
            ("ctrl+shift+_", "chat:undo"),
            ("ctrl+x ctrl+e", "chat:externalEditor"),
            ("ctrl+g", "chat:externalEditor"),
            ("ctrl+s", "chat:stash"),
            ("cmd+enter", "chat:queueSubmit"),
            ("shift+cmd+m", "chat:modeMenu"),
            ("shift+cmd+i", "chat:modelPicker"),
            ("shift+cmd+e", "chat:effortMenu"),
            ("meta+cmd+f", "chat:fastMode"),
            ("cmd+u", "chat:attachFiles"),
        ],
    ),
    (
        KeyContext::Autocomplete,
        &[("tab", "autocomplete:accept"), ("escape", "autocomplete:dismiss"), ("up", "autocomplete:previous"), ("down", "autocomplete:next")],
    ),
    (KeyContext::Task, &[("ctrl+x ctrl+b", "task:background"), ("ctrl+b", "task:background")]),
];

const RESERVED: &[&str] = &["ctrl+c", "ctrl+d", "ctrl+m", "ctrl+[", "ctrl+i", "ctrl+h"];

pub type Keymap = IndexMap<String, IndexMap<String, String>>;

pub fn keymap(user: &[KeyBindingBlock]) -> Keymap {
    let mut contexts = Keymap::new();
    for (context, bindings) in DEFAULT_KEY_BINDINGS {
        let table = contexts.entry(context.as_str().to_owned()).or_default();
        for (keys, action) in *bindings {
            if let Some(normalized) = normalize_sequence(keys) {
                table.insert(normalized, (*action).to_owned());
            }
        }
    }
    for block in user {
        let table = contexts.entry(block.context.clone()).or_default();
        for (keys, action) in &block.bindings {
            let Some(normalized) = normalize_sequence(keys).filter(|keys| !RESERVED.contains(&keys.as_str())) else { continue };
            match action {
                None => drop(table.shift_remove(&normalized)),
                Some(action) => drop(table.insert(normalized, action.clone())),
            }
        }
    }
    contexts
}

const MODIFIER_ORDER: [&str; 4] = ["ctrl", "shift", "meta", "cmd"];

fn key_alias(key: &str) -> &str {
    match key {
        "return" => "enter",
        "esc" => "escape",
        "option" | "alt" | "opt" => "meta",
        "command" => "cmd",
        "control" => "ctrl",
        "arrowup" => "up",
        "arrowdown" => "down",
        "arrowleft" => "left",
        "arrowright" => "right",
        " " => "space",
        "del" => "delete",
        other => other,
    }
}

pub fn normalize_sequence(sequence: &str) -> Option<String> {
    let presses: Option<Vec<String>> = trim(sequence).split(is_space).filter(|press| !press.is_empty()).map(normalize_press).collect();
    presses.filter(|presses| !presses.is_empty()).map(|presses| presses.join(" "))
}

fn normalize_press(press: &str) -> Option<String> {
    let lowered = press.to_lowercase();
    let mut parts: Vec<&str> = lowered.split('+').collect();
    if parts.len() >= 2 && parts.last() == Some(&"") {
        parts.pop();
        *parts.last_mut()? = "+";
    }
    let key = parts.pop().filter(|key| !key.is_empty())?;
    let mut held = [false; MODIFIER_ORDER.len()];
    for part in parts {
        held[MODIFIER_ORDER.iter().position(|name| *name == key_alias(part))?] = true;
    }
    Some(joined(held, key_alias(key)))
}

fn joined(held: [bool; MODIFIER_ORDER.len()], key: &str) -> String {
    let mut parts: Vec<&str> = MODIFIER_ORDER.iter().zip(held).filter(|(_, held)| *held).map(|(name, _)| *name).collect();
    parts.push(key);
    parts.join("+")
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyPress {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    pub ctrl_key: bool,
    pub shift_key: bool,
    pub alt_key: bool,
    pub meta_key: bool,
}

const SILENT_KEYS: &[&str] = &["Control", "Shift", "Alt", "Meta", "CapsLock", "Dead", "Process", "Unidentified"];

fn key_from_code(code: &str) -> Option<String> {
    let letter = code.strip_prefix("Key").filter(|rest| matches!(rest.as_bytes(), [b'A'..=b'Z']));
    let digit = code.strip_prefix("Digit").filter(|rest| matches!(rest.as_bytes(), [b'0'..=b'9']));
    letter.or(digit).map(str::to_lowercase)
}

pub fn press_name(event: &KeyPress) -> Option<String> {
    if SILENT_KEYS.contains(&event.key.as_str()) {
        return None;
    }
    let code = event.code.as_deref().filter(|_| event.alt_key).and_then(key_from_code);
    let from_code = code.is_some();
    let key: Cow<str> = code.map_or(Cow::Borrowed(event.key.as_str()), Cow::Owned);
    let lowered = key.to_lowercase();
    let names_shift = from_code
        || len(&key) > 1
        || key.bytes().any(|byte| byte.is_ascii_uppercase())
        || ((event.meta_key || event.ctrl_key) && matches!(key.as_bytes(), [b'a'..=b'z']));
    Some(joined([event.ctrl_key, event.shift_key && names_shift, event.alt_key, event.meta_key], key_alias(&lowered)))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum KeyLookup {
    Action { action: String },
    Pending,
    None,
}

pub fn lookup_keys<S: AsRef<str>>(map: &Keymap, contexts: &[KeyContext], presses: &[S]) -> KeyLookup {
    let sequence = presses.iter().map(AsRef::as_ref).collect::<Vec<&str>>().join(" ");
    let prefix = format!("{sequence} ");
    let mut pending = false;
    for table in contexts.iter().filter_map(|context| map.get(context.as_str())) {
        if let Some(action) = table.get(&sequence) {
            return KeyLookup::Action { action: action.clone() };
        }
        pending = pending || table.keys().any(|keys| keys.starts_with(&prefix));
    }
    if pending { KeyLookup::Pending } else { KeyLookup::None }
}

pub const CHORD_TIMEOUT_MS: i64 = 3_000;
