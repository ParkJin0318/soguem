use std::cell::RefCell;

use dioxus::core::NoOpMutations;
use dioxus::prelude::*;
use ui_base::prelude::*;

thread_local! {
    static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

static TURN: GlobalSignal<u32> = Signal::global(|| 0);

fn see(text: String) {
    SEEN.with_borrow_mut(|seen| seen.push(text));
}

fn watch(name: &'static str) {
    let turn = TURN();
    use_layout(turn, move || {
        see(format!("{name} 시작 {turn}"));
        move || see(format!("{name} 정리 {turn}"))
    });
}

#[component]
fn Outer() -> Element {
    watch("바깥");
    rsx! { Inner {} }
}

#[component]
fn Inner() -> Element {
    watch("안");
    rsx! {}
}

#[test]
fn 정리는_모두_끝난_뒤에_새_효과가_돈다() {
    let mut dom = VirtualDom::new(Outer);
    dom.rebuild_in_place();
    dom.process_events();
    assert_eq!(SEEN.take(), ["바깥 시작 0", "안 시작 0"]);

    dom.in_scope(ScopeId::ROOT, || *TURN.write() = 1);
    dom.process_events();
    dom.render_immediate(&mut NoOpMutations);
    dom.process_events();
    assert_eq!(SEEN.take(), ["바깥 정리 0", "안 정리 0", "바깥 시작 1", "안 시작 1"]);
}
