use std::cell::RefCell;

use dioxus::core::SuperFrom;
use ui_base::prelude::*;
use ui_base::{Listener, ListenerOptions, ScopeHandle, document, listen, window};
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, Node};

use super::hooks::use_latest;
use super::layout::px;

jskit::string_enum! {
    pub enum Placement { Above = "above", Below = "below", Start = "start", End = "end" }
    pub enum Alignment { Start = "start", Center = "center", End = "end" }
}

pub(crate) type Rule = (&'static str, Option<String>);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

#[derive(Clone, Copy, PartialEq)]
pub struct NodeRef(CopyValue<Option<HtmlElement>>);

impl NodeRef {
    pub fn get(&self) -> Option<HtmlElement> {
        self.0.peek().clone()
    }

    pub fn set(&self, node: Option<HtmlElement>) {
        let mut held = self.0;
        held.set(node);
    }
}

pub fn use_node_ref() -> NodeRef {
    use_hook(|| NodeRef(CopyValue::new(None)))
}

#[derive(Clone, Copy, PartialEq)]
pub enum AnchorRef {
    Element(ElementRef),
    Node(NodeRef),
}

impl AnchorRef {
    pub fn get(&self) -> Option<HtmlElement> {
        match self {
            AnchorRef::Element(element) => element.get(),
            AnchorRef::Node(node) => node.get(),
        }
    }
}

impl From<ElementRef> for AnchorRef {
    fn from(element: ElementRef) -> Self {
        AnchorRef::Element(element)
    }
}

impl From<NodeRef> for AnchorRef {
    fn from(node: NodeRef) -> Self {
        AnchorRef::Node(node)
    }
}

pub struct AnchorMarker;

impl SuperFrom<ElementRef, AnchorMarker> for Option<AnchorRef> {
    fn super_from(element: ElementRef) -> Self {
        Some(AnchorRef::Element(element))
    }
}

impl SuperFrom<NodeRef, AnchorMarker> for Option<AnchorRef> {
    fn super_from(node: NodeRef) -> Self {
        Some(AnchorRef::Node(node))
    }
}

#[derive(Clone, Copy)]
struct OpenLayer {
    id: u64,
    element: ElementRef,
    anchor: Option<AnchorRef>,
    dismiss: Option<CopyValue<Option<EventHandler<()>>>>,
}

impl OpenLayer {
    fn dismiss(self) {
        let dismiss = self.dismiss.and_then(|dismiss| *dismiss.peek());
        if let Some(dismiss) = dismiss {
            dismiss.call(());
        }
    }
}

#[derive(Default)]
struct LayerStack {
    layers: Vec<OpenLayer>,
    next: u64,
    listeners: Vec<Listener>,
}

thread_local! {
    static STACK: RefCell<LayerStack> = RefCell::default();
}

fn open_layers() -> Vec<OpenLayer> {
    STACK.with_borrow(|stack| stack.layers.clone())
}

fn inside_from(layers: &[OpenLayer], index: usize, target: &Node) -> bool {
    let holds = |node: Option<HtmlElement>| node.is_some_and(|node| node.contains(Some(target)));
    layers[index..].iter().any(|layer| holds(layer.element.get())) || holds(layers[index].anchor.and_then(|anchor| anchor.get()))
}

fn on_pointer_down(event: web_sys::Event) {
    let Some(target) = event.target().and_then(|target| target.dyn_into::<Node>().ok()) else { return };
    let layers = open_layers();
    for at in (0..layers.len()).rev() {
        if inside_from(&layers, at, &target) {
            break;
        }
        layers[at].dismiss();
    }
}

fn on_key_down(event: web_sys::Event) {
    let escape = event.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|event| event.key() == "Escape");
    if !escape || event.default_prevented() {
        return;
    }
    if let Some(layer) = open_layers().into_iter().rev().find(|layer| layer.dismiss.is_some()) {
        event.prevent_default();
        event.stop_propagation();
        layer.dismiss();
    }
}

fn push_layer(element: ElementRef, anchor: Option<AnchorRef>, dismiss: Option<CopyValue<Option<EventHandler<()>>>>) -> u64 {
    STACK.with_borrow_mut(|stack| {
        stack.next += 1;
        let id = stack.next;
        stack.layers.push(OpenLayer { id, element, anchor, dismiss });
        if stack.listeners.is_empty() {
            let capture = ListenerOptions { capture: true, passive: None };
            stack.listeners = ScopeHandle::root()
                .run(|| vec![listen(&document(), "pointerdown", capture, on_pointer_down), listen(&document(), "keydown", capture, on_key_down)]);
        }
        id
    })
}

fn remove_layer(id: u64) {
    let done = STACK.with_borrow_mut(|stack| {
        stack.layers.retain(|layer| layer.id != id);
        if stack.layers.is_empty() { std::mem::take(&mut stack.listeners) } else { Vec::new() }
    });
    drop(done);
}

fn is_popover_open(node: &HtmlElement) -> bool {
    node.matches(":popover-open").unwrap_or(false)
}

pub fn use_layer(open: bool, on_dismiss: Option<EventHandler<()>>, anchor: Option<AnchorRef>) -> ElementRef {
    let element = use_element();
    let dismiss = use_latest(on_dismiss);
    use_layout((open, anchor), move || {
        let node = element.get().filter(|_| open)?;
        if !is_popover_open(&node) {
            let _ = node.show_popover();
        }
        let dismissable = dismiss.peek().is_some();
        let id = push_layer(element, anchor, dismissable.then_some(dismiss));
        Some(move || {
            remove_layer(id);
            if node.is_connected() && is_popover_open(&node) {
                let _ = node.hide_popover();
            }
        })
    });
    element
}

pub fn use_anchor_name() -> String {
    let id = use_id();
    use_hook(|| {
        let id: String = id.chars().filter(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-')).collect();
        format!("--anchor-{id}")
    })
}

fn is_vertical(placement: Placement) -> bool {
    matches!(placement, Placement::Above | Placement::Below)
}

fn entry_rules(placement: Placement, alignment: Alignment) -> [Rule; 3] {
    let vertical = is_vertical(placement);
    let along = match (alignment, vertical) {
        (Alignment::Center, _) => "center",
        (Alignment::Start, true) => "left",
        (Alignment::End, true) => "right",
        (Alignment::Start, false) => "top",
        (Alignment::End, false) => "bottom",
    };
    let (side, x, y) = match placement {
        Placement::Above => ("bottom", "0px", "2px"),
        Placement::Below => ("top", "0px", "-2px"),
        Placement::Start => ("right", "2px", "0px"),
        Placement::End => ("left", "-2px", "0px"),
    };
    [
        ("transform-origin", Some(if vertical { format!("{along} {side}") } else { format!("{side} {along}") })),
        ("--layer-shift-x", Some(x.to_owned())),
        ("--layer-shift-y", Some(y.to_owned())),
    ]
}

pub(crate) fn floating_style(anchor_name: &str, placement: Placement, alignment: Alignment, offset: f64) -> Vec<Rule> {
    let side = match placement {
        Placement::Above => "block-start",
        Placement::Below => "block-end",
        Placement::Start => "inline-start",
        Placement::End => "inline-end",
    };
    let span = match (alignment, is_vertical(placement)) {
        (Alignment::Center, _) => None,
        (Alignment::Start, true) => Some("span-inline-end"),
        (Alignment::End, true) => Some("span-inline-start"),
        (Alignment::Start, false) => Some("span-block-end"),
        (Alignment::End, false) => Some("span-block-start"),
    };
    let margin = match placement {
        Placement::Above => "margin-block-end",
        Placement::Below => "margin-block-start",
        Placement::Start => "margin-inline-end",
        Placement::End => "margin-inline-start",
    };
    let fallbacks = if is_vertical(placement) { "flip-block, flip-inline, flip-block flip-inline" } else { "flip-inline, flip-block, flip-inline flip-block" };
    let mut rules: Vec<Rule> =
        vec![("position", Some("fixed".to_owned())), ("inset", Some("auto".to_owned())), ("margin", Some("0".to_owned())), (margin, Some(px(offset)))];
    rules.extend(entry_rules(placement, alignment));
    rules.extend([
        ("position-anchor", Some(anchor_name.to_owned())),
        ("position-area", Some(span.map_or_else(|| side.to_owned(), |span| format!("{side} {span}")))),
        ("position-try-fallbacks", Some(fallbacks.to_owned())),
        ("max-height", Some("calc(100dvh - 16px)".to_owned())),
        ("overflow", Some("auto".to_owned())),
    ]);
    rules
}

pub(crate) fn point_style(at: Point) -> Vec<Rule> {
    vec![
        ("position", Some("fixed".to_owned())),
        ("inset", Some("auto".to_owned())),
        ("margin", Some("0".to_owned())),
        ("left", Some(px(at.x))),
        ("top", Some(px(at.y))),
        ("transform-origin", Some("left top".to_owned())),
        ("max-height", Some("calc(100dvh - 16px)".to_owned())),
        ("overflow", Some("auto".to_owned())),
    ]
}

const VIEWPORT_MARGIN: f64 = 8.0;

pub(crate) fn viewport_fit(at: Point, size: (f64, f64), viewport: (f64, f64)) -> (Option<f64>, Option<f64>) {
    let left = (at.x + size.0 > viewport.0 - VIEWPORT_MARGIN).then(|| VIEWPORT_MARGIN.max(viewport.0 - VIEWPORT_MARGIN - size.0));
    let top = (at.y + size.1 > viewport.1 - VIEWPORT_MARGIN).then(|| VIEWPORT_MARGIN.max(at.y - size.1));
    (left, top)
}

fn viewport() -> (f64, f64) {
    let number = |value: Result<wasm_bindgen::JsValue, _>| value.ok().and_then(|value| value.as_f64()).unwrap_or_default();
    (number(window().inner_width()), number(window().inner_height()))
}

pub(crate) fn use_keep_in_viewport(element: ElementRef, open: bool, at: Option<Point>) {
    use_layout((element, open, at), move || {
        let (true, Some(node), Some(at)) = (open, element.get(), at) else { return };
        let size = (f64::from(node.offset_width()), f64::from(node.offset_height()));
        let (left, top) = viewport_fit(at, size, viewport());
        if let Some(left) = left {
            node.set_style("left", &px(left));
        }
        if let Some(top) = top {
            node.set_style("top", &px(top));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 화면을_넘는_점은_안으로_옮긴다() {
        let view = (1000.0, 800.0);
        assert_eq!(viewport_fit(Point { x: 10.0, y: 10.0 }, (200.0, 100.0), view), (None, None));
        assert_eq!(viewport_fit(Point { x: 900.0, y: 10.0 }, (200.0, 100.0), view), (Some(792.0), None));
        assert_eq!(viewport_fit(Point { x: 10.0, y: 750.0 }, (200.0, 100.0), view), (None, Some(650.0)));
        assert_eq!(viewport_fit(Point { x: 900.0, y: 40.0 }, (2000.0, 900.0), view), (Some(8.0), Some(8.0)));
    }
}
