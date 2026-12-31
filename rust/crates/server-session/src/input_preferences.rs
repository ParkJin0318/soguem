use std::cell::RefCell;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::json;
use jskit::rt::{self, Timer, Unsubscribe};
use serde_json::Value;
use server_data::sys::{exists, join, read_text};
use shared_base::t;
use shared_protocol::InputPreferences;
use shared_session::KeyBindingBlock;

use crate::directory_watch::watch_directory;
use crate::settings_files::settings_value;

const SETTLE_MS: u64 = 200;

pub fn read_editor_mode(home: &str) -> String {
    let mode = |path: String| match settings_value(&path, "editorMode") {
        Some(Value::String(mode)) => Some(mode),
        _ => None,
    };
    mode(join(&[home, ".claude", "settings.json"])).or_else(|| mode(join(&[home, ".claude.json"]))).unwrap_or_else(|| "normal".to_owned())
}

pub fn read_input_preferences(home: &str) -> InputPreferences {
    let mut vim_insert_remaps = IndexMap::new();
    if let Some(Value::Object(remaps)) = settings_value(&join(&[home, ".claude", "settings.json"]), "vimInsertModeRemaps") {
        for (keys, target) in remaps {
            if let Value::String(target) = target
                && keys.chars().count() == 2
            {
                vim_insert_remaps.insert(keys, target);
            }
        }
    }
    let (keybindings, problem) = match read_keybindings(&join(&[home, ".claude", "keybindings.json"])) {
        Ok(keybindings) => (keybindings, None),
        Err(problem) => (Vec::new(), Some(problem)),
    };
    InputPreferences { vim: read_editor_mode(home) == "vim", vim_insert_remaps, keybindings, problem }
}

fn read_keybindings(path: &str) -> Result<Vec<KeyBindingBlock>, String> {
    if !exists(path) {
        return Ok(Vec::new());
    }
    let parsed = read_text(path).ok().and_then(|text| json::parse(&text)).ok_or_else(|| t!("keybindings.json isn't valid JSON."))?;
    let blocks = parsed.get("bindings").and_then(Value::as_array).ok_or_else(|| t!("keybindings.json has no bindings array."))?;
    Ok(blocks.iter().filter_map(keybinding_block).collect())
}

fn keybinding_block(block: &Value) -> Option<KeyBindingBlock> {
    let bindings = block.get("bindings")?.as_object()?.iter().filter_map(|(keys, action)| match action {
        Value::String(action) => Some((keys.clone(), Some(action.clone()))),
        Value::Null => Some((keys.clone(), None)),
        _ => None,
    });
    Some(KeyBindingBlock { context: block.get("context")?.as_str()?.to_owned(), bindings: bindings.collect() })
}

pub fn watch_input_preferences(home: &str, on_change: impl Fn() + 'static) -> Unsubscribe {
    let timer: Rc<RefCell<Option<Timer>>> = Rc::default();
    let on_change = Rc::new(on_change);
    let pending = timer.clone();
    let watcher = watch_directory(&join(&[home, ".claude"]), move |name| {
        if name != "keybindings.json" && name != "settings.json" {
            return;
        }
        let on_change = on_change.clone();
        if let Some(earlier) = pending.replace(Some(rt::set_timeout(SETTLE_MS, move || on_change()))) {
            earlier.clear();
        }
    });
    let watcher = RefCell::new(watcher.ok());
    Rc::new(move || {
        if let Some(timer) = timer.take() {
            timer.clear();
        }
        watcher.take();
    })
}
