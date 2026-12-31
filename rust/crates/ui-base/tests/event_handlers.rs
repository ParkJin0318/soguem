use std::cell::RefCell;

use dioxus::prelude::*;

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

fn log(text: impl Into<String>) {
    LOG.with_borrow_mut(|log| log.push(text.into()));
}

#[component]
fn Press(on_press: Option<EventHandler<i32>>, turn: usize) -> Element {
    if let Some(on_press) = on_press {
        on_press.call(0);
    }
    let first = use_hook(|| CopyValue::new(on_press));
    if let Some(first) = first.cloned() {
        first.call(1);
    }
    rsx! { "{turn}" }
}

#[component]
fn Must(on_press: EventHandler<i32>, turn: usize) -> Element {
    on_press.call(0);
    rsx! { "{turn}" }
}

fn run(root: fn() -> Element, turns: usize) -> Vec<String> {
    let mut dom = VirtualDom::new(root);
    dom.rebuild_in_place();
    for _ in 0..turns {
        dom.mark_dirty(ScopeId::APP);
        dom.render_immediate_to_vec();
    }
    LOG.take()
}

#[test]
fn 바꿔_끼운_핸들러는_저마다의_일을_한다() {
    fn root() -> Element {
        let turn = dioxus::core::generation();
        let a = use_callback(|_: i32| log("a"));
        let b = use_callback(|_: i32| log("b"));
        a.call(9);
        b.call(9);
        if turn.is_multiple_of(2) {
            rsx! { Must { on_press: a, turn } }
        } else {
            rsx! { Must { on_press: b, turn } }
        }
    }
    assert_eq!(run(root, 4), ["a", "b", "a", "a", "b", "b", "a", "b", "a", "a", "b", "b", "a", "b", "a"]);
}

#[test]
fn 없다가_생긴_핸들러는_다음에도_산다() {
    fn root() -> Element {
        let turn = dioxus::core::generation();
        if turn == 0 {
            rsx! { Press { turn } }
        } else {
            rsx! { Press { on_press: move |_| log(format!("{turn}")), turn } }
        }
    }
    assert_eq!(run(root, 4), ["1", "2", "3", "4"]);
}

#[test]
fn 처음에_잡아_둔_핸들러도_새_일을_한다() {
    fn root() -> Element {
        let turn = dioxus::core::generation();
        rsx! { Press { on_press: move |from| log(format!("{turn}:{from}")), turn } }
    }
    assert_eq!(run(root, 2), ["0:0", "0:1", "1:0", "1:1", "2:0", "2:1"]);
}

#[test]
fn 클로저와_함께_쓰는_핸들러가_번갈아_온다() {
    fn root() -> Element {
        let turn = dioxus::core::generation();
        let shared = use_callback(|_: i32| log("shared"));
        shared.call(9);
        if turn.is_multiple_of(2) {
            rsx! { Must { on_press: shared, turn } }
        } else {
            rsx! { Must { on_press: move |_| log(format!("{turn}")), turn } }
        }
    }
    assert_eq!(run(root, 5), ["shared", "shared", "shared", "1", "shared", "shared", "shared", "3", "shared", "shared", "shared", "5"]);
}

#[test]
fn 넘겨받은_핸들러는_준_쪽을_따른다() {
    #[component]
    fn Middle(on_press: EventHandler<i32>, turn: usize) -> Element {
        rsx! { Must { on_press, turn } }
    }
    fn root() -> Element {
        let turn = dioxus::core::generation();
        rsx! { Middle { on_press: move |_| log(format!("{turn}")), turn } }
    }
    assert_eq!(run(root, 3), ["0", "1", "2", "3"]);
}
