use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use shared_session::{ConversationContent, ConversationItem, TurnAction, UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME};
use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, ScrollBehavior, ScrollToOptions};

use super::items::{GroupPosition, ItemView};
use crate::device;
use crate::list_core::{Drawn, ListCore, Order, Place, Wait};
use crate::same::{Same, use_derived};

const NEWEST: usize = 3;

pub fn child_counts(items: &[Rc<ConversationItem>]) -> HashMap<String, usize> {
    let mut counts = HashMap::new();
    for parent in items.iter().filter_map(|item| item.parent_tool_use_id.as_ref()) {
        *counts.entry(parent.clone()).or_default() += 1;
    }
    counts
}

pub fn visible_items(items: &[Rc<ConversationItem>], expanded: &HashSet<String>) -> Vec<Rc<ConversationItem>> {
    let shown = |item: &&Rc<ConversationItem>| {
        if item.parent_tool_use_id.as_ref().is_some_and(|parent| !expanded.contains(parent)) {
            return false;
        }
        match &item.content {
            ConversationContent::Tool { call } => call.name != UPDATE_PLAN_FULL_NAME,
            ConversationContent::Thinking { text, is_streaming } => *is_streaming || !text.is_empty(),
            _ => true,
        }
    };
    items.iter().filter(shown).cloned().collect()
}

pub fn live_box(items: &[Rc<ConversationItem>]) -> Option<&str> {
    for item in items.iter().rev() {
        match &item.content {
            ConversationContent::User { .. } => return None,
            ConversationContent::Tool { call } if call.name == WRAP_UP_FULL_NAME && item.parent_tool_use_id.is_none() => return Some(&item.id),
            _ => {}
        }
    }
    None
}

pub fn group_positions(visible: &[Rc<ConversationItem>]) -> Vec<GroupPosition> {
    let is_tool = |index: Option<usize>, parent: &Option<String>| {
        index.and_then(|index| visible.get(index)).is_some_and(|item| {
            matches!(&item.content, ConversationContent::Tool { call } if call.name != WRAP_UP_FULL_NAME) && item.parent_tool_use_id == *parent
        })
    };
    let position = |(index, item): (usize, &Rc<ConversationItem>)| {
        let parent = &item.parent_tool_use_id;
        if !is_tool(Some(index), parent) {
            return GroupPosition::Solo;
        }
        match (is_tool(index.checked_sub(1), parent), is_tool(Some(index + 1), parent)) {
            (true, true) => GroupPosition::Middle,
            (true, false) => GroupPosition::Last,
            (false, true) => GroupPosition::First,
            (false, false) => GroupPosition::Solo,
        }
    };
    visible.iter().enumerate().map(position).collect()
}

#[derive(Clone, Copy, PartialEq)]
pub struct ListHandle {
    core: CopyValue<ListCore>,
    scroller: ElementRef,
    header: ElementRef,
    footer: ElementRef,
    rows: ElementRef,
    drawn: CopyValue<Drawn>,
    laid: CopyValue<Option<f64>>,
    framed: CopyValue<Option<(i32, i32)>>,
    waits: [Timer; Wait::COUNT],
    turn: Signal<u32>,
    turned: CopyValue<u32>,
    at_bottom: Signal<bool>,
}

pub fn use_list_handle() -> ListHandle {
    let waits = [use_timer(), use_timer(), use_timer(), use_timer(), use_timer(), use_timer(), use_timer()];
    use_hook(|| ListHandle {
        core: CopyValue::new(ListCore::new(keeps_momentum())),
        scroller: ElementRef::new(),
        header: ElementRef::new(),
        footer: ElementRef::new(),
        rows: ElementRef::new(),
        drawn: CopyValue::new(Drawn::default()),
        laid: CopyValue::new(None),
        framed: CopyValue::new(None),
        waits,
        turn: Signal::new(0),
        turned: CopyValue::new(0),
        at_bottom: Signal::new(true),
    })
}

fn place_of(node: &HtmlElement) -> Place {
    Place { top: node.scroll_y(), viewport: f64::from(node.offset_height()), height: f64::from(node.scroll_height()) }
}

fn glide_to(node: &HtmlElement, top: f64) {
    let options = ScrollToOptions::new();
    options.set_top(top);
    options.set_behavior(ScrollBehavior::Smooth);
    node.scroll_to_with_scroll_to_options(&options);
}

fn row_height(row: &HtmlElement) -> Option<(usize, f64)> {
    Some((row.get_attribute("data-index")?.parse().ok()?, row.rect().height))
}

fn keeps_momentum() -> bool {
    let (user_agent, touch_points) = device::browser();
    device::is_apple_mobile(&user_agent, touch_points)
}

impl ListHandle {
    pub fn at_bottom(&self) -> bool {
        (self.at_bottom)()
    }

    pub fn glide_to_bottom(self) {
        self.to_bottom(true);
    }

    pub fn keep_bottom(self) {
        if self.core.peek().keeps_bottom() {
            frame(move || self.to_bottom(false));
        }
    }

    fn to_bottom(self, smooth: bool) {
        self.change(|core| core.to_bottom(smooth));
        self.settle();
    }

    fn change<R>(self, change: impl FnOnce(&mut ListCore) -> R) -> R {
        let mut core = self.core;
        change(&mut core.write())
    }

    fn node(self) -> Option<HtmlElement> {
        self.scroller.get().filter(|node| node.offset_height() > 0)
    }

    fn draw(self, count: usize) -> Drawn {
        let turn = (self.turn)();
        let (mut turned, mut drawn) = (self.turned, self.drawn);
        let by_owner = turned.replace(turn) == turn;
        let next = self.change(|core| {
            core.set_count(count, by_owner);
            core.drawn()
        });
        drawn.set(next.clone());
        next
    }

    fn settle(self) {
        let Some(node) = self.node() else { return };
        while let Some(order) = self.change(ListCore::next_order) {
            match order {
                Order::ScrollTo { top, smooth } => match self.change(|core| core.aim(place_of(&node), top, smooth)) {
                    Some(goal) if smooth => glide_to(&node, goal),
                    Some(goal) => self.scroll(&node, goal),
                    None => {}
                },
                Order::ScrollBy(amount) => self.scroll(&node, node.scroll_y() + amount),
                Order::Wait(wait, ms) => self.waits[wait as usize].set(ms, move || {
                    self.change(|core| core.due(wait));
                    self.settle();
                }),
                Order::AtBottom(at_bottom) => {
                    let mut shown = self.at_bottom;
                    shown.set(at_bottom);
                }
            }
        }
        if self.core.peek().drawn() != *self.drawn.peek() {
            self.draw_again();
        }
    }

    fn draw_again(self) {
        let mut turn = self.turn;
        turn += 1;
    }

    fn scroll(self, node: &HtmlElement, top: f64) {
        node.set_scroll_y(top);
        self.change(|core| core.scrolled(place_of(node)));
    }

    fn scrolled(self) {
        let Some(node) = self.node() else { return };
        self.change(|core| core.scrolled(place_of(&node)));
        self.settle();
    }

    fn measure(self) {
        let Some(node) = self.node() else { return };
        let height = |place: ElementRef| place.element().map_or(0.0, |element| element.rect().height.round());
        let (header, footer) = (height(self.header), height(self.footer));
        let sizes: Vec<(usize, f64)> = self.rows.element().map(|rows| html_children(&rows)).unwrap_or_default().iter().filter_map(row_height).collect();
        let content = Some(sizes.iter().map(|(_, size)| size).sum::<f64>());
        let mut laid = self.laid;
        let is_relaid = laid.replace(content) != content;
        let is_learned = self.change(|core| {
            core.resized(header, footer, f64::from(node.offset_height()));
            (is_relaid || core.is_opening()) && core.measured(place_of(&node), &sizes)
        });
        self.settle();
        if is_learned {
            self.draw_again();
        }
    }

    fn resized(self) {
        self.measure();
        let Some(node) = self.scroller.get() else { return };
        let frame = Some((node.offset_width(), node.offset_height()));
        let mut framed = self.framed;
        if framed.replace(frame).is_some_and(|before| Some(before) != frame) {
            self.keep_bottom();
        }
    }
}

fn html_children(element: &web_sys::Element) -> Vec<HtmlElement> {
    let children = element.children();
    (0..children.length()).filter_map(|index| children.item(index)?.dyn_into().ok()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Working {
    pub since: Option<i64>,
    pub waiting: bool,
}

#[component]
fn WorkingLine(since: Option<i64>, waiting: bool) -> Element {
    let now = use_now(1_000)();
    let seconds = since.map(|since| elapsed_seconds(since, now));
    rsx! {
        div { class: "item working", role: "status",
            span { class: if waiting { "dot warning pulse" } else { "spinner" }, "aria-hidden": "true" }
            span { class: if waiting { "working-ask" } else { "shimmer" },
                if waiting { {t!("Waiting for your answer")} } else { {tc!("pwa", "Working")} }
            }
            if let Some(seconds) = seconds {
                span { class: "working-seconds", {t!("{seconds}s", seconds = seconds)} }
            }
        }
    }
}

pub fn elapsed_seconds(since: i64, now: i64) -> i64 {
    ((now - since) as f64 / 1000.0).round().max(0.0) as i64
}

#[component]
pub fn ChatList(
    list: ListHandle,
    #[props(into)] items: Same<Vec<Rc<ConversationItem>>>,
    image_session: Option<String>,
    on_act: Option<EventHandler<TurnAction>>,
    working: Option<Working>,
) -> Element {
    let mut expanded = use_signal(|| Same::from(HashSet::<String>::new()));
    let toggle_children = use_callback(move |tool_use_id: String| {
        let mut next = HashSet::clone(&expanded.peek());
        if !next.remove(&tool_use_id) {
            next.insert(tool_use_id);
        }
        expanded.set(Same::from(next));
    });
    let opened = expanded();
    let counts = use_derived(items.clone(), |items| child_counts(items));
    let visible = use_derived((items.clone(), opened.clone()), |(items, opened)| visible_items(items, opened));
    let groups = use_derived(visible.clone(), |visible| group_positions(visible));
    let known = use_hook(|| Rc::new(items.iter().map(|item| item.id.clone()).collect::<HashSet<_>>()));
    let entered = use_hook(|| Rc::new(RefCell::new(HashSet::<String>::new())));
    let newest = &items[items.len().saturating_sub(NEWEST)..];
    let live = on_act.and_then(|_| live_box(&items).map(str::to_owned));

    let passive = ListenerOptions { capture: false, passive: Some(true) };
    use_listener_with(Target::Element(list.scroller), "scroll", passive, move |_| list.scrolled());
    use_layout((), move || {
        let parts = [list.scroller, list.header, list.rows, list.footer].map(|part| part.element());
        let parts: Vec<&web_sys::Element> = parts.iter().flatten().collect();
        let watch = watch_resize(&parts, move || list.resized());
        move || drop(watch)
    });
    use_after_every_render(move || list.measure());
    let drawn = list.draw(visible.len());

    let rows = with_keys(drawn.rows.clone(), |index| visible[*index].id.clone()).into_iter().map(|(key, index)| {
        let item = &visible[index];
        let tool = match &item.content {
            ConversationContent::Tool { call } => Some(&call.tool_use_id),
            _ => None,
        };
        let fresh = matches!(item.content, ConversationContent::User { .. })
            && newest.iter().any(|new| new.id == item.id)
            && !known.contains(&item.id)
            && entered.borrow_mut().insert(item.id.clone());
        rsx! {
            div { key: "{key}", "data-index": "{index}", "data-item-index": "{index}", style: "overflow-anchor: none;",
                ItemView {
                    item: item.clone(), image_session: image_session.clone(), child_count: tool.and_then(|id| counts.get(id)).copied().unwrap_or_default(),
                    expanded: tool.is_some_and(|id| opened.contains(id)), on_toggle_children: toggle_children, group: groups[index], fresh,
                    on_act: on_act.filter(|_| live.as_ref() == Some(&item.id)),
                }
            }
        }
    });
    let margin = if drawn.shift == 0.0 { "auto".to_owned() } else { format!("{}px", drawn.shift) };
    let visibility = (drawn.hidden && !visible.is_empty()).then_some("hidden");
    rsx! {
        div {
            class: "chat-scroller", tabindex: "0", onmounted: list.scroller.mount(),
            style: "height: 100%; outline: none; overflow-y: auto; position: relative; -webkit-overflow-scrolling: touch;",
            div { style: "height: 100%; position: absolute; top: 0px; width: 100%; display: flex; flex-direction: column;",
                div { onmounted: list.header.mount(),
                    div { class: "list-top" }
                }
                div {
                    onmounted: list.rows.mount(),
                    box_sizing: "border-box", margin_top: margin, padding_top: "{drawn.before}px", padding_bottom: "{drawn.after}px", visibility,
                    {rows}
                }
                div { onmounted: list.footer.mount(),
                    div { class: "list-foot",
                        if let Some(Working { since, waiting }) = working {
                            WorkingLine { since, waiting }
                        }
                        div { class: "list-bottom" }
                    }
                }
            }
        }
    }
}
