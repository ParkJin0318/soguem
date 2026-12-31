use std::cell::{Cell, RefCell};
use std::cmp::Ordering;
use std::rc::Rc;

use indexmap::IndexSet;
use jskit::num;
use ui_base::prelude::*;
use ui_base::{ScopeHandle, after, document};

use web_sys::{HtmlElement, Node};

use super::hooks::{emit, merged, use_rerender};
use super::layout::{px, styled};

const RISE_STEPS: i64 = 12;
const RISE_SEATS: usize = 40;
const RISE_BATCH_MS: u32 = 160;
const RISE_STEP_MS: i64 = 40;
const RISE_MS: i64 = 240;
const RISE_SLACK_MS: i64 = 120;
const FRESH_MS: u32 = 1_800;
const POP_MS: u32 = 400;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RiseStyle {
    pub class: Option<&'static str>,
    pub style: Option<String>,
}

#[derive(Clone, Copy)]
struct RiseSeat {
    index: CopyValue<Option<i64>>,
    element: ElementRef,
}

struct RiseSeats {
    open: Cell<bool>,
    next: Cell<i64>,
    taken: Cell<usize>,
    closing: Cell<bool>,
    unsettled: RefCell<Vec<RiseSeat>>,
}

fn dealt<T>(mut seats: Vec<(i64, T)>, before: impl Fn(&T, &T) -> Ordering) -> Vec<(i64, T)> {
    let mut indexes: Vec<i64> = seats.iter().map(|(index, _)| *index).collect();
    indexes.sort_unstable();
    seats.sort_by(|(_, one), (_, other)| before(one, other));
    indexes.into_iter().zip(seats.into_iter().map(|(_, seat)| seat)).collect()
}

fn document_order(one: &HtmlElement, other: &HtmlElement) -> Ordering {
    let place = one.compare_document_position(other);
    if place & Node::DOCUMENT_POSITION_FOLLOWING != 0 {
        Ordering::Less
    } else if place & Node::DOCUMENT_POSITION_PRECEDING != 0 {
        Ordering::Greater
    } else {
        Ordering::Equal
    }
}

impl RiseSeats {
    fn new(from: i64) -> Self {
        RiseSeats { open: Cell::new(true), next: Cell::new(from.max(0)), taken: Cell::new(0), closing: Cell::new(false), unsettled: RefCell::default() }
    }

    fn take(&self) -> Option<i64> {
        if !self.open.get() || self.taken.get() >= RISE_SEATS {
            return None;
        }
        self.taken.set(self.taken.get() + 1);
        Some(self.next.replace(self.next.get() + 1))
    }

    fn settle(&self) {
        let seats = self.unsettled.take().into_iter().filter_map(|seat| Some(((*seat.index.try_peek().ok()?)?, (seat.element.get()?, seat.index)))).collect();
        for (index, (element, mut held)) in dealt(seats, |(one, _), (other, _)| document_order(one, other)) {
            if held.replace(Some(index)) != Some(index) {
                let _ = element.style().set_property("--ui-i", &rise_step(index).to_string());
            }
        }
    }

    fn close_soon(self: Rc<Self>) {
        if !self.open.get() || self.closing.replace(true) {
            return;
        }
        ScopeHandle::root().run(|| after(RISE_BATCH_MS, move || self.open.set(false)));
    }
}

#[derive(Clone, Copy)]
struct RiseContext(CopyValue<Option<Rc<RiseSeats>>>);

fn rise_seats() -> Option<Rc<RiseSeats>> {
    let context = try_consume_context::<RiseContext>()?;
    context.0.peek().clone()
}

fn rise_ms(index: i64) -> u32 {
    (index.min(RISE_STEPS) * RISE_STEP_MS + RISE_MS + RISE_SLACK_MS).max(0) as u32
}

fn rise_step(index: i64) -> i64 {
    index.clamp(0, RISE_STEPS)
}

pub fn rise_style(index: i64) -> String {
    format!("--ui-i: {}", rise_step(index))
}

#[component]
pub fn RiseScope(#[props(default)] on: String, #[props(default = false)] off: bool, #[props(default = 0)] from: i64, children: Element) -> Element {
    let held = use_hook(|| Rc::new(RefCell::new((on.clone(), Rc::new(RiseSeats::new(from))))));
    let mut context = use_hook(|| CopyValue::new(None));
    use_context_provider(|| RiseContext(context));
    if held.borrow().0 != on {
        held.replace((on, Rc::new(RiseSeats::new(from))));
    }
    let seats = held.borrow().1.clone();
    context.set((!off).then_some(seats));
    children
}

pub fn use_rise(index: Option<i64>, element: ElementRef) -> RiseStyle {
    let (mut claim, seats) = use_hook(|| match index {
        Some(index) => (CopyValue::new(Some(index)), None),
        None => {
            let seats = rise_seats();
            let index = CopyValue::new(seats.as_ref().and_then(|seats| seats.take()));
            let seats = seats.filter(|_| index.peek().is_some());
            if let Some(seats) = &seats {
                seats.unsettled.borrow_mut().push(RiseSeat { index, element });
            }
            (index, seats)
        }
    });
    let rerender = use_rerender();
    let timer = use_timer();
    use_mount(move || {
        if let Some(seats) = seats {
            seats.settle();
            seats.close_soon();
        }
        let Some(index) = claim.cloned() else { return };
        timer.set(rise_ms(index), move || {
            claim.set(None);
            rerender.now();
        });
    });
    claim.cloned().map_or_else(RiseStyle::default, |index| RiseStyle { class: Some("ui-rise"), style: Some(rise_style(index)) })
}

pub fn use_rise_together() -> bool {
    let (mut rising, seats) = use_hook(|| {
        let seats = rise_seats().filter(|seats| seats.open.get());
        (CopyValue::new(seats.is_some()), seats)
    });
    let rerender = use_rerender();
    let timer = use_timer();
    use_mount(move || {
        let Some(seats) = seats else { return };
        seats.close_soon();
        timer.set(rise_ms(RISE_STEPS), move || {
            rising.set(false);
            rerender.now();
        });
    });
    rising.cloned()
}

fn some_class(class: String) -> Option<String> {
    Some(class).filter(|class| !class.is_empty())
}

#[component]
pub fn Rise(
    index: Option<i64>,
    class: Option<String>,
    style: Option<String>,
    on_click: Option<EventHandler<MouseEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let root = use_element();
    let element = reference.unwrap_or(root);
    let rise = use_rise(index, element);
    let style = super::layout::joined(style.as_deref(), rise.style.as_deref());
    let mut own = styled([], style.as_deref());
    own.extend(on_click.map(|on_click| onclick(move |event| emit(Some(on_click), event))));
    own.push(onmounted(element.mount()));
    let all = merged(attributes, own);
    rsx! {
        div { class: some_class(classes!(class, rise.class)), ..all, {children} }
    }
}

#[derive(Debug, PartialEq)]
struct SwapTurn<T> {
    on: T,
    turn: u64,
}

impl<T: PartialEq> SwapTurn<T> {
    fn turned(&mut self, on: T) -> Option<&'static str> {
        if self.on != on {
            self.on = on;
            self.turn += 1;
        }
        match self.turn {
            0 => None,
            turn if turn % 2 == 1 => Some("ui-swap"),
            _ => Some("ui-swap ui-swap-again"),
        }
    }
}

pub fn use_swap<T: PartialEq + Clone + 'static>(on: T) -> Option<&'static str> {
    let held = use_hook(|| Rc::new(RefCell::new(SwapTurn { on: on.clone(), turn: 0 })));
    held.borrow_mut().turned(on)
}

#[component]
pub fn Swap(on: String, class: Option<String>, #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>, children: Element) -> Element {
    let swap = use_swap(on);
    rsx! {
        div { class: some_class(classes!(class, swap)), ..attributes, {children} }
    }
}

pub fn replay_swap(element: Option<&web_sys::Element>) {
    let Some(element) = element else { return };
    let names = element.class_list();
    let again = names.contains("ui-swap") && !names.contains("ui-swap-again");
    let _ = names.add_1("ui-swap");
    let _ = names.toggle_with_force("ui-swap-again", again);
}

pub fn use_swap_panel(value: &str, panel_of: impl Fn() -> Option<String> + 'static) {
    let mut shown = use_hook(|| CopyValue::new(value.to_owned()));
    let value = value.to_owned();
    use_layout(value.clone(), move || {
        if *shown.peek() == value {
            return;
        }
        shown.set(value);
        if let Some(id) = panel_of().filter(|id| !id.is_empty()) {
            replay_swap(document().get_element_by_id(&id).as_ref());
        }
    });
}

pub fn use_pop(on: bool) -> Option<&'static str> {
    let mut held = use_hook(|| CopyValue::new((on, false)));
    if held.cloned().0 != on {
        held.set((on, on));
    }
    let popped = held.cloned().1;
    let rerender = use_rerender();
    let timer = use_timer();
    use_layout(popped, move || {
        if popped {
            timer.set(POP_MS, move || {
                let (on, _) = held.cloned();
                held.set((on, false));
                rerender.now();
            });
        }
        move || timer.clear()
    });
    popped.then_some("ui-check-pop")
}

fn added_ids(before: &IndexSet<String>, ids: &[String]) -> IndexSet<String> {
    ids.iter().filter(|id| !before.contains(*id)).cloned().collect()
}

pub fn use_fresh(ids: &[String], scope: &str) -> IndexSet<String> {
    let mut known = use_hook(|| CopyValue::new(None::<(String, IndexSet<String>)>));
    let mut fresh = use_signal(IndexSet::<String>::new);
    let timer = use_timer();
    let now = (ids.to_vec(), scope.to_owned());
    use_layout(now.clone(), move || {
        let (ids, scope) = now;
        let before = known.replace(Some((scope.clone(), ids.iter().cloned().collect())));
        let added = before.filter(|(was, _)| *was == scope).map(|(_, before)| added_ids(&before, &ids)).unwrap_or_default();
        if !added.is_empty() {
            fresh.set(added);
            timer.set(FRESH_MS, move || fresh.set(IndexSet::new()));
        }
        move || timer.clear()
    });
    fresh.cloned()
}

#[derive(Debug, PartialEq)]
struct RingShape {
    center: String,
    radius: String,
    around: String,
    offset: String,
    done: bool,
}

fn ring_shape(value: f64, size: f64, stroke: f64) -> RingShape {
    let radius = (size - stroke) / 2.0;
    let around = 2.0 * std::f64::consts::PI * radius;
    let value = if value.is_finite() { value.clamp(0.0, 1.0) } else { 0.0 };
    RingShape {
        center: num::to_string(size / 2.0),
        radius: num::to_string(radius),
        around: num::to_string(around),
        offset: num::to_string(around * (1.0 - value)),
        done: value >= 1.0,
    }
}

#[component]
pub fn ProgressRing(
    value: f64,
    #[props(default = 36.0)] size: f64,
    #[props(default = 3.0)] stroke: f64,
    label: Option<String>,
    class: Option<String>,
    children: Option<Element>,
) -> Element {
    let ring = ring_shape(value, size, stroke);
    let box_style = styled([("width", Some(px(size))), ("height", Some(px(size)))], None);
    let size = num::to_string(size);
    let stroke = num::to_string(stroke);
    rsx! {
        span { class: classes!("ui-ring", class), role: "img", "aria-label": label, "data-done": ring.done.then_some(""), ..box_style,
            svg { width: "{size}", height: "{size}", view_box: "0 0 {size} {size}", "aria-hidden": "true",
                circle { class: "ui-ring-track", cx: "{ring.center}", cy: "{ring.center}", r: "{ring.radius}", stroke_width: "{stroke}" }
                circle {
                    class: "ui-ring-value",
                    cx: "{ring.center}",
                    cy: "{ring.center}",
                    r: "{ring.radius}",
                    stroke_width: "{stroke}",
                    stroke_dasharray: "{ring.around}",
                    stroke_dashoffset: "{ring.offset}",
                }
            }
            if let Some(children) = children {
                span { class: "ui-ring-label", {children} }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 자리는_차례로_마흔까지_내준다() {
        let seats = RiseSeats::new(3);
        assert_eq!(seats.take(), Some(3));
        assert_eq!(seats.take(), Some(4));
        for _ in 2..RISE_SEATS {
            assert!(seats.take().is_some());
        }
        assert_eq!(seats.take(), None);
        let closed = RiseSeats::new(-2);
        assert_eq!(closed.take(), Some(0));
        closed.open.set(false);
        assert_eq!(closed.take(), None);
    }

    #[test]
    fn 받은_번호는_문서에_선_차례로_다시_나눈다() {
        assert_eq!(dealt(vec![(3, "c"), (4, "b"), (5, "a")], |one, other| one.cmp(other)), [(3, "a"), (4, "b"), (5, "c")]);
        assert_eq!(dealt(vec![(1, "b"), (0, "c"), (2, "a")], |one, other| one.cmp(other)), [(0, "a"), (1, "b"), (2, "c")]);
        assert_eq!(dealt(Vec::<(i64, &str)>::new(), |one, other| one.cmp(other)), []);
    }

    #[test]
    fn 떠오르는_차례는_열둘에서_멈춘다() {
        assert_eq!(rise_style(-1), "--ui-i: 0");
        assert_eq!(rise_style(7), "--ui-i: 7");
        assert_eq!(rise_style(40), "--ui-i: 12");
        assert_eq!(rise_ms(2), 440);
        assert_eq!(rise_ms(40), 840);
    }

    #[test]
    fn 값이_바뀔_때마다_부류가_번갈아_선다() {
        let mut turn = SwapTurn { on: "a", turn: 0 };
        assert_eq!(turn.turned("a"), None);
        assert_eq!(turn.turned("b"), Some("ui-swap"));
        assert_eq!(turn.turned("b"), Some("ui-swap"));
        assert_eq!(turn.turned("c"), Some("ui-swap ui-swap-again"));
        assert_eq!(turn.turned("a"), Some("ui-swap"));
    }

    #[test]
    fn 새로_든_것만_고른다() {
        let before: IndexSet<String> = ["a", "b"].map(str::to_owned).into();
        let ids = ["b", "c", "a", "d"].map(str::to_owned);
        assert_eq!(added_ids(&before, &ids).into_iter().collect::<Vec<_>>(), ["c", "d"]);
    }

    #[test]
    fn 고리는_값을_영과_하나_사이로_묶는다() {
        let half = ring_shape(0.5, 36.0, 3.0);
        assert_eq!((half.center.as_str(), half.radius.as_str(), half.done), ("18", "16.5", false));
        assert_eq!(half.around, num::to_string(2.0 * std::f64::consts::PI * 16.5));
        assert_eq!(half.offset, num::to_string(std::f64::consts::PI * 16.5));
        assert_eq!(ring_shape(3.0, 36.0, 3.0).offset, "0");
        assert!(ring_shape(3.0, 36.0, 3.0).done);
        assert_eq!(ring_shape(f64::NAN, 36.0, 3.0).offset, half.around);
    }
}
