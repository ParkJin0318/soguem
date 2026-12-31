use serde_json::{Value, json};
use shared_session::KeyContext::{Autocomplete, Chat, Global, Task};
use shared_session::*;

fn press(key: &str, modifiers: &str, code: Option<&str>) -> Option<String> {
    let held = |name: &str| modifiers.split(' ').any(|modifier| modifier == name);
    press_name(&KeyPress {
        key: key.to_owned(),
        code: code.map(str::to_owned),
        ctrl_key: held("ctrl"),
        shift_key: held("shift"),
        alt_key: held("alt"),
        meta_key: held("meta"),
    })
}

fn action(name: &str) -> KeyLookup {
    KeyLookup::Action { action: name.to_owned() }
}

fn blocks(value: Value) -> Vec<KeyBindingBlock> {
    serde_json::from_value(value).unwrap()
}

#[test]
fn 키_표기를_터미널과_같게_읽는다() {
    assert_eq!(normalize_sequence("Ctrl+X  ctrl+K").as_deref(), Some("ctrl+x ctrl+k"));
    assert_eq!(normalize_sequence("alt+p").as_deref(), Some("meta+p"));
    assert_eq!(normalize_sequence("shift+ctrl+B").as_deref(), Some("ctrl+shift+b"));
    assert_eq!(normalize_sequence("hyper+x"), None);
    assert_eq!(press("Enter", "", None).as_deref(), Some("enter"));
    assert_eq!(press("B", "ctrl shift", None).as_deref(), Some("ctrl+shift+b"));
    assert_eq!(press("_", "ctrl shift", None).as_deref(), Some("ctrl+_"));
    assert_eq!(press("π", "alt", Some("KeyP")).as_deref(), Some("meta+p"));
    assert_eq!(press("Shift", "shift", None), None);
    assert_eq!(press("m", "meta shift", None).as_deref(), Some("shift+cmd+m"));
    assert_eq!(press("ƒ", "meta alt", Some("KeyF")).as_deref(), Some("meta+cmd+f"));
}

#[test]
fn 데스크톱_앱의_입력란_키가_기본_묶음에_든다() {
    let map = keymap(&[]);
    for (keys, name) in [
        ("cmd+enter", "chat:queueSubmit"),
        ("shift+cmd+m", "chat:modeMenu"),
        ("shift+cmd+i", "chat:modelPicker"),
        ("shift+cmd+e", "chat:effortMenu"),
        ("meta+cmd+f", "chat:fastMode"),
        ("cmd+u", "chat:attachFiles"),
        ("shift+tab", "chat:cycleMode"),
        ("ctrl+enter", "chat:sendNow"),
    ] {
        assert_eq!(lookup_keys(&map, &[Chat, Global], &[normalize_sequence(keys).unwrap()]), action(name), "{keys}");
    }
}

#[test]
fn 기본_묶음_뒤에_사람의_묶음이_붙고_뒤의_것이_이긴다() {
    let map = keymap(&blocks(json!([
        { "context": "Chat", "bindings": { "ctrl+e": "chat:externalEditor", "ctrl+g": null, "ctrl+c": "chat:stash" } },
        { "context": "Chat", "bindings": { "ctrl+k": "command:compact" } },
    ])));
    assert_eq!(lookup_keys(&map, &[Chat, Global], &["ctrl+e"]), action("chat:externalEditor"));
    assert_eq!(lookup_keys(&map, &[Chat, Global], &["ctrl+g"]), KeyLookup::None);
    assert_eq!(lookup_keys(&map, &[Chat, Global], &["ctrl+c"]), action("app:interrupt"));
    assert_eq!(lookup_keys(&map, &[Chat], &["ctrl+k"]), action("command:compact"));
}

#[test]
fn 여러_번_누르는_키는_앞부분에서_기다리고_앞_문맥이_이긴다() {
    let map = keymap(&[]);
    assert_eq!(lookup_keys(&map, &[Chat], &["ctrl+x"]), KeyLookup::Pending);
    assert_eq!(lookup_keys(&map, &[Chat], &["ctrl+x", "ctrl+e"]), action("chat:externalEditor"));
    assert_eq!(lookup_keys(&map, &[Autocomplete, Chat], &["escape"]), action("autocomplete:dismiss"));
    assert_eq!(lookup_keys(&map, &[Chat], &["escape"]), action("chat:cancel"));
    assert_eq!(lookup_keys(&map, &[Chat, Global], &["ctrl+b"]), KeyLookup::None);
    assert_eq!(lookup_keys(&map, &[Task, Chat], &["ctrl+b"]), action("task:background"));
}
