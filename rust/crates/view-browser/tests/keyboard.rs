use jskit::{Value, json};
use serde::Deserialize;
use view_browser::{KeyLike, KeyPhase, key_input};

const GOLDEN: &str = include_str!("golden/keyboard.json");

#[derive(Deserialize)]
struct Case {
    key: String,
    code: String,
    down: Vec<Value>,
    up: Vec<Value>,
}

fn sent(case: &Case, bits: usize, phase: KeyPhase) -> Value {
    let held = |bit: usize| bits & bit != 0;
    let event = KeyLike { key: case.key.clone(), code: case.code.clone(), alt_key: held(1), ctrl_key: held(2), meta_key: held(4), shift_key: held(8) };
    json::to_value(key_input(&event, phase))
}

#[test]
fn 키_입력이_원본과_같은_메시지가_된다() {
    let cases: Vec<Case> = serde_json::from_str(GOLDEN).unwrap();
    for case in &cases {
        for (bits, expected) in case.down.iter().enumerate() {
            let sent = sent(case, bits, KeyPhase::Down);
            assert!(json::equals(&sent, expected), "{:?} {:?} {bits}: {sent} / {expected}", case.key, case.code);
        }
        for (bits, expected) in [0, 15].into_iter().zip(&case.up) {
            let sent = sent(case, bits, KeyPhase::Up);
            assert!(json::equals(&sent, expected), "{:?} {:?} up {bits}: {sent} / {expected}", case.key, case.code);
        }
    }
}
