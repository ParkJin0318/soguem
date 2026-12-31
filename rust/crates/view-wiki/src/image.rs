use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

use dioxus::core::Task;
use shared_protocol::{Intent, WikiImageArgs, WikiImageValue, intents};
use ui_base::prelude::*;
use ui_base::timer::after;
use wasm_bindgen::prelude::*;
use web_sys::{Element as DomElement, IntersectionObserver, IntersectionObserverEntry, IntersectionObserverInit, Node};

const LOAD_AHEAD: &str = "800px";

struct Loaded {
    from: String,
    href: String,
    revision: i64,
    outcome: Result<String, String>,
}

type Turn = (DomElement, Box<dyn FnOnce()>);

thread_local! {
    static WAITING: RefCell<Vec<Turn>> = const { RefCell::new(Vec::new()) };
}

/// The browser reports the images that came near in no fixed order, and the order of the replies decides how far it moves the scroll position.
fn in_document_order(element: DomElement, turn: impl FnOnce() + 'static) {
    let first = WAITING.with_borrow_mut(|waiting| {
        waiting.push((element, Box::new(turn)));
        waiting.len() == 1
    });
    if first {
        ScopeHandle::root().run(|| after(0, take_turns));
    }
}

fn take_turns() {
    let (mut placed, removed): (Vec<Turn>, Vec<Turn>) = WAITING.take().into_iter().partition(|(element, _)| element.is_connected());
    placed.sort_by(|(one, _), (other, _)| document_order(one.compare_document_position(other)));
    placed.into_iter().chain(removed).for_each(|(_, turn)| turn());
}

fn document_order(position_of_other: u16) -> Ordering {
    match position_of_other {
        0 => Ordering::Equal,
        position if position & Node::DOCUMENT_POSITION_PRECEDING != 0 => Ordering::Greater,
        _ => Ordering::Less,
    }
}

fn scroll_box(element: &DomElement) -> Option<DomElement> {
    let mut parent = element.parent_element();
    while let Some(element) = parent {
        let overflow = window().get_computed_style(&element).ok().flatten().and_then(|style| style.get_property_value("overflow-y").ok());
        if matches!(overflow.as_deref(), Some("auto" | "scroll")) {
            return Some(element);
        }
        parent = element.parent_element();
    }
    None
}

#[component]
pub fn WikiInlineImage(from: String, href: String, alt: String, title: Option<String>, revision: ReadSignal<i64>) -> Element {
    let intents = use_core().intents();
    let place = use_element();
    let mut near = use_signal(|| false);
    let mut state = use_signal(|| None::<Loaded>);

    use_layout(near(), move || {
        let element = place.get().filter(|_| !*near.peek())?;
        let scope = ScopeHandle::current();
        let seen = Closure::<dyn FnMut(Vec<IntersectionObserverEntry>)>::new(move |entries: Vec<IntersectionObserverEntry>| {
            if entries.iter().any(IntersectionObserverEntry::is_intersecting) {
                scope.run(|| near.set(true));
            }
        });
        let options = IntersectionObserverInit::new();
        options.set_root(scroll_box(&element).as_ref());
        options.set_root_margin(LOAD_AHEAD);
        let observer = IntersectionObserver::new_with_options(seen.as_ref().unchecked_ref(), &options).ok()?;
        observer.observe(&element);
        Some(move || {
            observer.disconnect();
            drop(seen);
        })
    });

    use_layout((near(), from.clone(), href.clone(), revision()), {
        let (from, href, revision) = (from.clone(), href.clone(), revision());
        move || {
            let element = place.get().filter(|_| *near.peek())?;
            let scope = ScopeHandle::current();
            let loading = Rc::new(RefCell::new(None::<Task>));
            let slot = Rc::downgrade(&loading);
            in_document_order(element.into(), move || {
                let Some(slot) = slot.upgrade() else { return };
                let reply = intents.call::<WikiImageValue>(intents::WikiImage::NAME, WikiImageArgs { from: from.clone(), href: href.clone() });
                let load = async move { state.set(Some(Loaded { from, href, revision, outcome: reply.await.map(|image| image.src).map_err(error_message) })) };
                *slot.borrow_mut() = Some(scope.run(|| spawn(load)));
            });
            Some(move || {
                if let Some(load) = loading.take() {
                    load.cancel();
                }
            })
        }
    });

    let state = state.read();
    match state.as_ref().filter(|state| state.from == from && state.href == href) {
        Some(Loaded { outcome: Ok(src), .. }) => rsx! { img { onmounted: place.mount(), src: "{src}", alt, title } },
        Some(Loaded { outcome: Err(error), revision: at, .. }) if *at == revision() => {
            let message = if alt.is_empty() { error.clone() } else { format!("{alt} — {error}") };
            rsx! { span { onmounted: place.mount(), class: "wiki-image-missing selectable", "{message}" } }
        }
        _ => rsx! { span { onmounted: place.mount(), class: "wiki-image-pending", role: "img", "aria-label": alt } },
    }
}

#[component]
pub fn WikiImageView(src: String, title: String) -> Element {
    rsx! {
        div { class: "wiki-image-view",
            img { src, alt: title }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 그림은_문서에_놓인_순서대로_부른다() {
        let position = |one: usize, other: usize| match other.cmp(&one) {
            Ordering::Equal => 0,
            Ordering::Less => Node::DOCUMENT_POSITION_PRECEDING,
            Ordering::Greater => Node::DOCUMENT_POSITION_FOLLOWING,
        };
        let mut places = vec![3, 0, 4, 1, 1, 2];
        places.sort_by(|one, other| document_order(position(*one, *other)));
        assert_eq!(places, [0, 1, 1, 2, 3, 4]);
        assert_eq!(document_order(Node::DOCUMENT_POSITION_PRECEDING | Node::DOCUMENT_POSITION_CONTAINS), Ordering::Greater);
        assert_eq!(document_order(Node::DOCUMENT_POSITION_FOLLOWING | Node::DOCUMENT_POSITION_CONTAINED_BY), Ordering::Less);
    }
}
