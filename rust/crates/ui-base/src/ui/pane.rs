use dioxus::prelude::*;

#[derive(Clone, Copy, PartialEq)]
struct PaneFocus(Signal<bool>);

#[component]
pub fn PaneFocusProvider(focused: bool, children: Element) -> Element {
    let mut shared = use_context_provider(|| PaneFocus(Signal::new(focused)));
    if *shared.0.peek() != focused {
        shared.0.set(focused);
    }
    children
}

pub fn use_pane_focused() -> bool {
    let shared = use_hook(try_consume_context::<PaneFocus>);
    shared.is_none_or(|shared| (shared.0)())
}
