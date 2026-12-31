use indexmap::IndexMap;
use jskit::{Value, text};
use serde_json::json;
use ui_session::vim::{VimBuffer, VimMode, VimOptions, new_vim_state, vim_key};

type Fields = IndexMap<&'static str, Value>;

fn changed(before: &Fields, after: &Fields) -> Value {
    let fields = after.iter().filter(|(name, value)| before.get(*name).unwrap_or(&Value::Null) != *value);
    Value::Object(fields.map(|(name, value)| ((*name).to_owned(), value.clone())).collect())
}

fn check(name: &str, source: &str) {
    let cases: Vec<(String, i64, VimMode, Vec<(String, i64, Value)>)> = serde_json::from_str(source).unwrap();
    let remaps: IndexMap<String, String> = [("jk", "<Esc>"), ("jj", "x")].map(|(from, to)| (from.to_owned(), to.to_owned())).into();
    let mut failed = Vec::new();
    for (index, (start, cursor, mode, steps)) in cases.iter().enumerate() {
        let mut state = new_vim_state(*mode);
        let mut buffer = VimBuffer { text: start.clone(), cursor: *cursor };
        let mut before = Fields::from([
            ("mode", json!(mode)),
            ("text", json!(start)),
            ("cursor", json!(cursor)),
            ("pending", json!("")),
            ("anchor", json!(0)),
            ("undo", json!(0)),
        ]);
        let mut pressed = Vec::new();
        for (key, now, expected) in steps {
            pressed.push(key.as_str());
            let found = vim_key(&state, &buffer, key, VimOptions { remaps: Some(&remaps), now: Some(*now) });
            state = found.state;
            match &found.buffer {
                Some(next) => buffer = next.clone(),
                None if !found.handled && state.mode == VimMode::Insert && (text::len(key) == 1 || key == "enter") => {
                    let typed = if key == "enter" { "\n" } else { key };
                    let (head, tail) = (text::slice(&buffer.text, 0, buffer.cursor), text::slice_from(&buffer.text, buffer.cursor));
                    buffer = VimBuffer { text: format!("{head}{typed}{tail}"), cursor: buffer.cursor + 1 };
                }
                None => {}
            }
            let after = Fields::from([
                ("mode", json!(state.mode)),
                ("text", json!(buffer.text)),
                ("cursor", json!(buffer.cursor)),
                ("pending", json!(state.pending.join(" "))),
                ("anchor", json!(state.anchor)),
                ("undo", json!(state.undo.len())),
                ("undone", json!(state.undo.last().map(|last| VimBuffer::clone(last)))),
                ("register", json!(state.register)),
                ("find", json!(state.last_find)),
                ("change", json!(state.last_change)),
                ("start", json!(state.insert_start)),
                ("insert", json!(state.last_insert)),
                ("selection", json!(found.selection)),
                ("effect", json!(found.effect)),
                ("handled", if found.handled { Value::Null } else { json!(false) }),
                ("buffer", if found.buffer.is_some() { json!(true) } else { Value::Null }),
            ]);
            let actual = changed(&before, &after);
            if actual != *expected {
                failed.push(format!("#{index} {start:?}@{cursor} {mode} {pressed:?}\n  expected {expected}\n  actual   {actual}"));
                break;
            }
            before = after;
        }
    }
    assert!(failed.is_empty(), "{name}: {} of {}\n{}", failed.len(), cases.len(), failed[..failed.len().min(12)].join("\n"));
}

#[test]
fn 명령마다_키마다의_상태가_원본과_같다() {
    check("vim-commands", include_str!("golden/vim-commands.json"));
}

#[test]
fn 길게_이어_친_키의_상태가_원본과_같다() {
    check("vim-sessions", include_str!("golden/vim-sessions.json"));
}

fn press(text: &str, cursor: i64, keys: &str) -> VimBuffer {
    let mut state = new_vim_state(VimMode::Normal);
    let mut buffer = VimBuffer { text: text.to_owned(), cursor };
    for key in keys.chars() {
        let found = vim_key(&state, &buffer, &key.to_string(), VimOptions { remaps: None, now: Some(1_000) });
        state = found.state;
        buffer = found.buffer.unwrap_or(buffer);
    }
    buffer
}

/// Letters of Unicode 17, which the original's engine knows and the `regex` crate (Unicode 16) does not.
const UNICODE_17_LETTERS: [u32; 8] = [0x088F, 0x0C5C, 0x0CDC, 0xA7CE, 0xA7CF, 0xA7D2, 0xA7D4, 0xA7F1];

type Places<T> = IndexMap<String, Vec<T>>;

#[test]
fn 낱말의_경계가_모든_글자와_모든_자리에서_원본과_같다() {
    let golden: Vec<Value> = serde_json::from_str(include_str!("golden/vim-words.json")).unwrap();
    let (classes, words) = golden.split_first().unwrap();
    let classes: Vec<(u32, String)> = serde_json::from_value(classes.clone()).unwrap();
    let mut failed = Vec::new();
    for unit in (1..0x10000).filter(|unit| *unit != 10 && !UNICODE_17_LETTERS.contains(unit)) {
        let Some(char) = char::from_u32(unit) else { continue };
        let expected = &classes[classes.partition_point(|(start, _)| *start <= unit) - 1].1;
        let text = format!("_{char}.");
        let seen = format!("{}{}", press(&text, 0, "w").cursor, press(&text, 0, "e").cursor);
        if seen != *expected {
            failed.push(format!("U+{unit:04X} {expected} {seen}"));
        }
    }
    assert!(failed.is_empty(), "{}: {}", failed.len(), failed.join(", "));

    for each in words {
        let (text, cursors, left): (String, Places<i64>, Places<(String, i64)>) = serde_json::from_value(each.clone()).unwrap();
        for (keys, places) in &cursors {
            let seen: Vec<i64> = (0..places.len() as i64).map(|at| press(&text, at, keys).cursor).collect();
            assert_eq!(seen, *places, "{text:?} {keys}");
        }
        for (keys, places) in &left {
            for (at, (expected, cursor)) in places.iter().enumerate() {
                let after = press(&text, at as i64, keys);
                assert_eq!((&after.text, after.cursor), (expected, *cursor), "{text:?} {keys} at {at}");
            }
        }
    }
}
