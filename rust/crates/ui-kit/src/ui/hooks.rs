use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use dioxus::core::{AttributeValue, schedule_update};
use dioxus::html::PlatformEventData;
use ui_base::prelude::*;
use ui_base::{ListenerOptions, NativeEvent, ResizeWatch, ScopeHandle, listen, use_after_every_render, watch_resize, window};
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

#[derive(Clone, Copy)]
pub(crate) struct Rerender(CopyValue<Arc<dyn Fn() + Send + Sync>>);

impl Rerender {
    pub(crate) fn now(self) {
        let update = self.0.peek().clone();
        update();
    }
}

pub(crate) fn use_rerender() -> Rerender {
    use_hook(|| Rerender(CopyValue::new(schedule_update())))
}

pub(crate) fn use_latest<T: 'static>(value: T) -> CopyValue<T> {
    let mut value = Some(value);
    let mut held = use_hook(|| CopyValue::new(value.take().expect("the first render has a value")));
    if let Some(value) = value {
        held.set(value);
    }
    held
}

pub(crate) fn emit<T: 'static>(handler: Option<EventHandler<T>>, value: T) {
    if let Some(handler) = handler {
        handler.call(value);
    }
}

fn both(first: &AttributeValue, second: AttributeValue) -> AttributeValue {
    match (first, second) {
        (AttributeValue::Listener(first), AttributeValue::Listener(second)) => {
            let first = first.clone();
            AttributeValue::listener(move |event: Event<PlatformEventData>| {
                first.call(event.clone().into_any());
                second.call(event.into_any());
            })
        }
        (_, second) => second,
    }
}

pub(crate) fn merged(under: Vec<Attribute>, over: impl IntoIterator<Item = Attribute>) -> Vec<Attribute> {
    let mut all = under;
    for mut next in over {
        match all.iter_mut().find(|own| own.name == next.name && own.namespace == next.namespace) {
            Some(own) => {
                if next.name == "onmounted" {
                    next.value = both(&own.value, next.value);
                }
                *own = next;
            }
            None => all.push(next),
        }
    }
    all.sort_by_key(|attribute| attribute.name);
    all
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FirstPaint {
    Unwatched,
    Waiting,
    Done,
}

thread_local! {
    static FIRST_PAINT: Cell<FirstPaint> = const { Cell::new(FirstPaint::Unwatched) };
}

pub fn watch_first_paint() {
    if cfg!(target_arch = "wasm32") && FIRST_PAINT.get() == FirstPaint::Unwatched {
        FIRST_PAINT.set(FirstPaint::Waiting);
        ScopeHandle::root().run(|| frame(|| FIRST_PAINT.set(FirstPaint::Done)));
    }
}

jskit::string_enum! {
    pub enum EntryAnimationPreset { SlideDown = "slideDown", SlideUp = "slideUp", FadeIn = "fadeIn", ScaleIn = "scaleIn" }
}

fn entry(preset: EntryAnimationPreset) -> &'static str {
    match preset {
        EntryAnimationPreset::SlideDown => "animate-fade-in motion-reduce:animate-none",
        EntryAnimationPreset::SlideUp => "animate-msg-in motion-reduce:animate-none",
        EntryAnimationPreset::FadeIn => "animate-fade-in motion-reduce:animate-none",
        EntryAnimationPreset::ScaleIn => "animate-pop-in motion-reduce:animate-none",
    }
}

pub fn use_entry_animation(preset: EntryAnimationPreset) -> Option<&'static str> {
    let animate = use_hook(|| {
        watch_first_paint();
        FIRST_PAINT.get() == FirstPaint::Done
    });
    animate.then(|| entry(preset))
}

const EXIT_MS: u32 = 150;

pub fn use_presence(open: bool) -> bool {
    let mut was = use_hook(|| CopyValue::new(open));
    let mut leaving = use_hook(|| CopyValue::new(false));
    let rerender = use_rerender();
    let timer = use_timer();
    if *was.peek() != open {
        was.set(open);
        leaving.set(!open);
    }
    let left = leaving.cloned();
    use_layout(left, move || {
        if left {
            timer.set(EXIT_MS, move || {
                leaving.set(false);
                rerender.now();
            });
        }
        move || timer.clear()
    });
    open || left
}

pub fn use_held<T: Clone + 'static>(value: T, open: bool) -> T {
    let mut held = use_hook(|| CopyValue::new(value.clone()));
    if open {
        held.set(value);
    }
    held.cloned()
}

fn offset_within(item: &HtmlElement, container: &HtmlElement) -> Option<(i32, i32)> {
    let (mut x, mut y) = (0, 0);
    let mut node: Option<web_sys::Element> = Some(item.clone().into());
    while let Some(element) = node.as_ref().and_then(|node| node.dyn_ref::<HtmlElement>()) {
        if element == container {
            return Some((x, y));
        }
        x += element.offset_left();
        y += element.offset_top();
        let next = element.offset_parent();
        node = next;
    }
    None
}

#[derive(Clone, Copy, PartialEq)]
pub struct SelectionIndicator {
    pub container_ref: ElementRef,
    pub indicator_ref: ElementRef,
}

#[derive(Default)]
struct IndicatorPlace {
    placed: RefCell<String>,
    observer: RefCell<Option<ResizeWatch>>,
    observed: RefCell<Vec<web_sys::Element>>,
}

impl IndicatorPlace {
    fn place(&self, indicator: &SelectionIndicator, selected: &str, slide: bool) {
        let (Some(container), Some(mark)) = (indicator.container_ref.get(), indicator.indicator_ref.get()) else { return };
        let item = container.query_selector(selected).ok().flatten().and_then(|item| item.dyn_into::<HtmlElement>().ok());
        let at = item.as_ref().and_then(|item| offset_within(item, &container));
        let (Some(item), Some((x, y))) = (item, at) else {
            mark.set_hidden(true);
            self.placed.borrow_mut().clear();
            return;
        };
        let (width, height) = (item.offset_width(), item.offset_height());
        if width == 0 {
            mark.set_hidden(true);
            self.placed.borrow_mut().clear();
            return;
        }
        let next = format!("{x}:{y}:{width}:{height}");
        if *self.placed.borrow() == next {
            return;
        }
        let jump = !slide || self.placed.borrow().is_empty();
        self.placed.replace(next);
        let style = mark.style();
        if jump {
            let _ = style.set_property("transition", "none");
        }
        mark.set_hidden(false);
        for (name, value) in [("--indicator-x", x), ("--indicator-y", y), ("--indicator-w", width), ("--indicator-h", height)] {
            let _ = style.set_property(name, &format!("{value}px"));
        }
        if jump {
            let _ = mark.offset_width();
            let _ = style.remove_property("transition");
        }
    }

    fn watch(self: &Rc<Self>, indicator: SelectionIndicator, selected: CopyValue<String>) {
        let Some(container) = indicator.container_ref.get() else { return };
        let mark: Option<web_sys::Element> = indicator.indicator_ref.get().map(Into::into);
        let children = container.children();
        let mut watched: Vec<web_sys::Element> = vec![container.into()];
        watched.extend((0..children.length()).filter_map(|at| children.item(at)));
        watched.retain(|element| Some(element) != mark.as_ref());
        if watched == *self.observed.borrow() {
            return;
        }
        let elements: Vec<&web_sys::Element> = watched.iter().collect();
        let place = Rc::downgrade(self);
        let next = watch_resize(&elements, move || {
            if let Some(place) = place.upgrade() {
                let selected = selected.cloned();
                place.place(&indicator, &selected, false);
            }
        });
        self.observer.replace(next);
        self.observed.replace(watched);
    }

    fn stop(&self) {
        self.observer.take();
        self.observed.borrow_mut().clear();
    }
}

pub fn use_selection_indicator(selected: &str) -> SelectionIndicator {
    let indicator = SelectionIndicator { container_ref: use_element(), indicator_ref: use_element() };
    let place = use_hook(|| Rc::new(IndicatorPlace::default()));
    let selected = use_latest(selected.to_owned());
    use_after_every_render({
        let place = place.clone();
        move || {
            let now = selected.cloned();
            place.place(&indicator, &now, true);
            place.watch(indicator, selected);
        }
    });
    use_mount(move || move || place.stop());
    indicator
}

#[derive(Clone, Copy, PartialEq)]
pub struct AnimatedLayout {
    pub container_ref: ElementRef,
}

pub fn use_animated_layout(container_ref: ElementRef) -> AnimatedLayout {
    AnimatedLayout { container_ref }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContainerRevealOptions {
    pub is_active: bool,
    pub hover_delay: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ContentRevealOptions {
    pub is_reveal_inverted: bool,
    pub is_layout_preserved: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RevealProps {
    pub class: Option<&'static str>,
    pub style: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContainerReveal {
    is_enabled: bool,
}

const CONTAINER: &str = concat!(
    "[--reveal-opacity:0] [--reveal-position:absolute] [--reveal-delay:0s,var(--duration-hover)] [--conceal-opacity:1] [--fade-delay:0s] ",
    "hover:[--reveal-opacity:1] hover:[--reveal-position:static] hover:[--reveal-delay:var(--reveal-hover-delay,0s),var(--reveal-hover-delay,0s)] hover:[--conceal-opacity:0] hover:[--fade-delay:var(--reveal-hover-delay,0s)] ",
    "focus-within:[--reveal-opacity:1] focus-within:[--reveal-position:static] focus-within:[--reveal-delay:0s,0s] focus-within:[--fade-delay:0s] ",
    "pointer-coarse:[--reveal-opacity:1] pointer-coarse:[--reveal-position:static] pointer-coarse:[--reveal-delay:0s,0s] pointer-coarse:[--conceal-opacity:1] pointer-coarse:[--fade-delay:0s]",
);
const CONTAINER_ACTIVE: &str = "[--reveal-opacity:1] [--reveal-position:static] [--reveal-delay:0s,0s] [--conceal-opacity:0] [--fade-delay:0s]";
const REVEAL: &str = "opacity-(--reveal-opacity,1) [position:var(--reveal-position,static)] [transition-property:opacity,position] [transition-behavior:allow-discrete] [transition-duration:var(--duration-hover),0s] [transition-delay:var(--reveal-delay,0s,0s)]";
const REVEAL_PRESERVED: &str = "opacity-(--reveal-opacity,1) transition-opacity duration-(--duration-hover) delay-(--fade-delay,0s)";
const CONCEAL: &str = "opacity-(--conceal-opacity,1) transition-opacity duration-(--duration-hover) delay-(--fade-delay,0s)";

impl ContainerReveal {
    pub fn get_container_props(&self, options: ContainerRevealOptions) -> RevealProps {
        if !self.is_enabled {
            return RevealProps::default();
        }
        RevealProps {
            class: Some(if options.is_active { CONTAINER_ACTIVE } else { CONTAINER }),
            style: (options.hover_delay > 0).then(|| format!("--reveal-hover-delay: {}ms", options.hover_delay)),
        }
    }

    pub fn get_content_reveal_props(&self, options: ContentRevealOptions) -> RevealProps {
        if !self.is_enabled {
            return RevealProps::default();
        }
        let class = if options.is_reveal_inverted {
            CONCEAL
        } else if options.is_layout_preserved {
            REVEAL_PRESERVED
        } else {
            REVEAL
        };
        RevealProps { class: Some(class), style: None }
    }
}

pub fn use_container_reveal(is_enabled: bool) -> ContainerReveal {
    ContainerReveal { is_enabled }
}

jskit::string_enum! {
    pub enum ListOrientation { Vertical = "vertical", Horizontal = "horizontal", Both = "both" }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListFocusOptions {
    pub item_selector: String,
    pub orientation: ListOrientation,
    pub has_home_end: bool,
    pub has_roving_tab_index: bool,
}

impl Default for ListFocusOptions {
    fn default() -> Self {
        ListFocusOptions {
            item_selector: "[role=\"menuitem\"]".to_owned(),
            orientation: ListOrientation::Vertical,
            has_home_end: true,
            has_roving_tab_index: false,
        }
    }
}

pub fn list_step(options: &ListFocusOptions, key: &str, current: Option<usize>, count: usize) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let vertical = options.orientation != ListOrientation::Horizontal;
    let horizontal = options.orientation != ListOrientation::Vertical;
    match key {
        "ArrowDown" if vertical => Some(step_forward(current, count)),
        "ArrowRight" if horizontal => Some(step_forward(current, count)),
        "ArrowUp" if vertical => Some(step_back(current, count)),
        "ArrowLeft" if horizontal => Some(step_back(current, count)),
        "Home" if options.has_home_end => Some(0),
        "End" if options.has_home_end => Some(count - 1),
        _ => None,
    }
}

pub(crate) fn step_forward(current: Option<usize>, count: usize) -> usize {
    current.map_or(0, |at| (at + 1) % count)
}

pub(crate) fn step_back(current: Option<usize>, count: usize) -> usize {
    current.map_or(count - 1, |at| (at + count - 1) % count)
}

fn is_skipped(element: &HtmlElement) -> bool {
    element.get_attribute("aria-disabled").as_deref() == Some("true")
        || element.has_attribute("disabled")
        || element.closest("[hidden], [inert]").is_ok_and(|found| found.is_some())
}

#[derive(Clone, Copy, PartialEq)]
pub struct ListFocus {
    pub list_ref: ElementRef,
    options: CopyValue<ListFocusOptions>,
}

impl ListFocus {
    pub fn get_items(&self) -> Vec<HtmlElement> {
        let Some(list) = self.list_ref.get() else { return Vec::new() };
        let selector = self.options.peek().item_selector.clone();
        list.query_all_html(&selector).into_iter().filter(|item| !is_skipped(item)).collect()
    }

    fn stamp(&self, target: &HtmlElement) {
        if !self.options.peek().has_roving_tab_index {
            return;
        }
        for item in self.get_items() {
            item.set_tab_index(if item == *target { 0 } else { -1 });
        }
    }

    fn focus_at(&self, item: Option<&HtmlElement>) -> bool {
        let Some(item) = item else { return false };
        self.stamp(item);
        let _ = item.focus();
        true
    }

    pub fn handle_key_down(&self, event: KeyboardEvent) {
        let held = event.modifiers();
        if event.is_prevented() || held.alt() || held.ctrl() || held.meta() {
            return;
        }
        let items = self.get_items();
        let target = event.native_target();
        let current = target.and_then(|target| items.iter().position(|item| item.contains(Some(&target))));
        let options = self.options.cloned();
        let Some(next) = list_step(&options, &event.key().to_string(), current, items.len()) else { return };
        event.prevent_default();
        self.focus_at(items.get(next));
    }

    pub fn handle_focus(&self, event: FocusEvent) {
        let Some(target) = event.native_target() else { return };
        if let Some(item) = self.get_items().iter().find(|item| item.contains(Some(&target))) {
            self.stamp(item);
        }
    }

    pub fn focus_first(&self) -> bool {
        self.focus_at(self.get_items().first())
    }
}

pub fn use_list_focus(options: ListFocusOptions) -> ListFocus {
    let list_ref = use_element();
    let focus = ListFocus { list_ref, options: use_latest(options) };
    use_after_every_render(move || {
        if focus.options.peek().has_roving_tab_index {
            let items = focus.get_items();
            if let Some(first) = items.first()
                && !items.iter().any(|item| item.tab_index() == 0)
            {
                first.set_tab_index(0);
            }
        }
    });
    focus
}

fn media_list(query: &str) -> Option<web_sys::MediaQueryList> {
    window().match_media(query).ok().flatten()
}

pub fn use_media_query(query: &str) -> bool {
    let rerender = use_rerender();
    use_layout(query.to_owned(), {
        let query = query.to_owned();
        move || {
            let changed = media_list(&query).map(|list| listen(&list, "change", ListenerOptions::default(), move |_| rerender.now()));
            move || drop(changed)
        }
    });
    media_list(query).is_some_and(|list| list.matches())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(orientation: ListOrientation, has_home_end: bool) -> ListFocusOptions {
        ListFocusOptions { orientation, has_home_end, ..ListFocusOptions::default() }
    }

    #[test]
    fn 목록_이동은_끝에서_돌아온다() {
        let list = options(ListOrientation::Vertical, true);
        assert_eq!(list_step(&list, "ArrowDown", None, 3), Some(0));
        assert_eq!(list_step(&list, "ArrowDown", Some(2), 3), Some(0));
        assert_eq!(list_step(&list, "ArrowUp", None, 3), Some(2));
        assert_eq!(list_step(&list, "ArrowUp", Some(0), 3), Some(2));
        assert_eq!(list_step(&list, "ArrowUp", Some(2), 3), Some(1));
        assert_eq!(list_step(&list, "Home", Some(2), 3), Some(0));
        assert_eq!(list_step(&list, "End", Some(0), 3), Some(2));
        assert_eq!(list_step(&list, "ArrowDown", None, 0), None);
    }

    #[test]
    fn 방향에_맞는_글쇠만_받는다() {
        let vertical = options(ListOrientation::Vertical, false);
        assert_eq!(list_step(&vertical, "ArrowRight", Some(0), 3), None);
        assert_eq!(list_step(&vertical, "Home", Some(2), 3), None);
        let horizontal = options(ListOrientation::Horizontal, true);
        assert_eq!(list_step(&horizontal, "ArrowRight", Some(0), 3), Some(1));
        assert_eq!(list_step(&horizontal, "ArrowDown", Some(0), 3), None);
        let both = options(ListOrientation::Both, true);
        assert_eq!(list_step(&both, "ArrowLeft", Some(0), 3), Some(2));
        assert_eq!(list_step(&both, "ArrowDown", Some(0), 3), Some(1));
    }

    #[test]
    fn 숨김과_보임_부류를_고른다() {
        let reveal = ContainerReveal { is_enabled: true };
        assert_eq!(reveal.get_container_props(ContainerRevealOptions::default()).class, Some(CONTAINER));
        let active = reveal.get_container_props(ContainerRevealOptions { is_active: true, hover_delay: 120 });
        assert_eq!(active, RevealProps { class: Some(CONTAINER_ACTIVE), style: Some("--reveal-hover-delay: 120ms".to_owned()) });
        assert_eq!(reveal.get_content_reveal_props(ContentRevealOptions { is_reveal_inverted: true, is_layout_preserved: true }).class, Some(CONCEAL));
        assert_eq!(reveal.get_content_reveal_props(ContentRevealOptions { is_layout_preserved: true, ..Default::default() }).class, Some(REVEAL_PRESERVED));
        assert_eq!(ContainerReveal { is_enabled: false }.get_container_props(ContainerRevealOptions::default()), RevealProps::default());
    }
}
