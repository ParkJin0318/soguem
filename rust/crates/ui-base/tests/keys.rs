use std::cell::RefCell;

use dioxus::prelude::*;
use ui_base::{unique_keys, with_keys};

thread_local! {
    static NAMES: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
}

fn texts(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| (*key).to_owned()).collect()
}

#[test]
fn 처음_나온_열쇠는_그대로_두고_되풀이된_열쇠만_바꾼다() {
    let keys = unique_keys(texts(&["가", "나", "가", "가", "나"]));
    assert_eq!(keys[..2], texts(&["가", "나"]));
    let mut unique = keys.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), keys.len());
    assert_eq!(with_keys([1, 1], i32::to_string).into_iter().map(|(_, item)| item).collect::<Vec<_>>(), [1, 1]);
}

#[test]
fn 열쇠가_겹치는_목록이_줄고_자리를_바꿔도_그려진다() {
    fn app() -> Element {
        let names = NAMES.with_borrow(Clone::clone);
        rsx! {
            for (key, name) in with_keys(names, |name| (*name).to_owned()) {
                span { key: "{key}", "{name}" }
            }
        }
    }
    NAMES.set(vec!["가", "가", "나"]);
    let mut dom = VirtualDom::new(app);
    dom.rebuild_in_place();
    for names in [vec!["나", "가", "가"], vec!["가"], vec!["가", "가"], vec!["다", "가", "다", "가"], vec!["가"]] {
        NAMES.set(names);
        dom.mark_dirty(ScopeId::APP);
        dom.render_immediate(&mut dioxus::core::NoOpMutations);
    }
}
