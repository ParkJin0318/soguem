use dioxus::prelude::*;
use dioxus::web::WebEventExt;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::wasm_bindgen;
use web_sys::{Element as DomElement, EventTarget, HtmlElement, Node};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(extends = web_sys::MouseEvent)]
    type ExactPoint;
    #[wasm_bindgen(method, getter, js_name = clientX)]
    fn exact_client_x(this: &ExactPoint) -> f64;
    #[wasm_bindgen(method, getter, js_name = clientY)]
    fn exact_client_y(this: &ExactPoint) -> f64;
}

pub fn client_point(event: &web_sys::MouseEvent) -> (f64, f64) {
    let event: &ExactPoint = event.unchecked_ref();
    (event.exact_client_x(), event.exact_client_y())
}

#[derive(Clone, Copy, PartialEq)]
pub struct ElementRef {
    node: Signal<Option<DomElement>>,
    mount: EventHandler<MountedEvent>,
}

impl ElementRef {
    pub fn new() -> Self {
        let node = Signal::new(None);
        let mount = EventHandler::new(move |event: MountedEvent| assign(node, &event));
        ElementRef { node, mount }
    }

    pub fn mount(&self) -> EventHandler<MountedEvent> {
        self.mount
    }

    pub fn assign(&self, event: &MountedEvent) {
        assign(self.node, event);
    }

    pub fn get(&self) -> Option<HtmlElement> {
        self.element().map(JsCast::unchecked_into)
    }

    pub fn element(&self) -> Option<DomElement> {
        self.node.peek().clone().filter(|node| node.is_connected())
    }

    pub fn read(&self) -> Option<HtmlElement> {
        self.node.read().clone().filter(|node| node.is_connected()).map(JsCast::unchecked_into)
    }

    pub fn contains(&self, target: Option<&EventTarget>) -> bool {
        let node = target.and_then(|target| target.dyn_ref::<Node>());
        self.element().is_some_and(|element| element.contains(node) && node.is_some())
    }

    pub fn focus(&self) {
        if let Some(element) = self.get() {
            let _ = element.focus();
        }
    }
}

impl Default for ElementRef {
    fn default() -> Self {
        ElementRef::new()
    }
}

fn assign(mut node: Signal<Option<DomElement>>, event: &MountedEvent) {
    node.set(event.data().try_as_web_event());
}

pub fn use_element() -> ElementRef {
    use_hook(ElementRef::new)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub right: f64,
    pub bottom: f64,
    pub width: f64,
    pub height: f64,
}

pub trait ElementExt {
    fn rect(&self) -> Rect;
    fn scroll_y(&self) -> f64;
    fn set_scroll_y(&self, top: f64);
    fn set_scroll_x(&self, left: f64);
    fn closest_html(&self, selector: &str) -> Option<HtmlElement>;
    fn query_html(&self, selector: &str) -> Option<HtmlElement>;
    fn query_all_html(&self, selector: &str) -> Vec<HtmlElement>;
    fn set_style(&self, name: &str, value: &str);
    fn remove_style(&self, name: &str);
    fn contains_target(&self, target: Option<&EventTarget>) -> bool;
}

fn number(target: &DomElement, name: &str) -> f64 {
    js_sys::Reflect::get(target, &name.into()).ok().and_then(|value| value.as_f64()).unwrap_or_default()
}

pub fn html_list(list: &web_sys::NodeList) -> Vec<HtmlElement> {
    (0..list.length()).filter_map(|index| list.item(index)?.dyn_into().ok()).collect()
}

impl ElementExt for DomElement {
    fn rect(&self) -> Rect {
        let rect = self.get_bounding_client_rect();
        Rect { left: rect.left(), top: rect.top(), right: rect.right(), bottom: rect.bottom(), width: rect.width(), height: rect.height() }
    }

    fn scroll_y(&self) -> f64 {
        number(self, "scrollTop")
    }

    fn set_scroll_y(&self, top: f64) {
        let _ = js_sys::Reflect::set(self, &"scrollTop".into(), &top.into());
    }

    fn set_scroll_x(&self, left: f64) {
        let _ = js_sys::Reflect::set(self, &"scrollLeft".into(), &left.into());
    }

    fn closest_html(&self, selector: &str) -> Option<HtmlElement> {
        self.closest(selector).ok().flatten()?.dyn_into().ok()
    }

    fn query_html(&self, selector: &str) -> Option<HtmlElement> {
        self.query_selector(selector).ok().flatten()?.dyn_into().ok()
    }

    fn query_all_html(&self, selector: &str) -> Vec<HtmlElement> {
        self.query_selector_all(selector).map(|list| html_list(&list)).unwrap_or_default()
    }

    fn set_style(&self, name: &str, value: &str) {
        if let Some(element) = self.dyn_ref::<HtmlElement>() {
            let _ = element.style().set_property(name, value);
        }
    }

    fn remove_style(&self, name: &str) {
        if let Some(element) = self.dyn_ref::<HtmlElement>() {
            let _ = element.style().remove_property(name);
        }
    }

    fn contains_target(&self, target: Option<&EventTarget>) -> bool {
        target.and_then(|target| target.dyn_ref::<Node>()).is_some_and(|node| self.contains(Some(node)))
    }
}

pub trait EventExt {
    fn target_element(&self) -> Option<DomElement>;
    fn target_html(&self) -> Option<HtmlElement>;
}

impl EventExt for web_sys::Event {
    fn target_element(&self) -> Option<DomElement> {
        let target = self.target()?;
        match target.dyn_into::<DomElement>() {
            Ok(element) => Some(element),
            Err(target) => target.dyn_ref::<Node>()?.parent_element(),
        }
    }

    fn target_html(&self) -> Option<HtmlElement> {
        self.target_element()?.dyn_into().ok()
    }
}

pub trait NativeEvent {
    fn native(&self) -> Option<web_sys::Event>;

    fn halt(&self);

    fn is_prevented(&self) -> bool;

    fn native_target(&self) -> Option<DomElement> {
        self.native()?.target_element()
    }

    fn native_current_contains_related(&self, element: ElementRef) -> bool {
        let related = self.native().and_then(|event| js_sys::Reflect::get(&event, &"relatedTarget".into()).ok());
        let related = related.and_then(|value| value.dyn_into::<EventTarget>().ok());
        element.contains(related.as_ref())
    }
}

macro_rules! native_events {
    ($($data:ident)*) => {$(
        impl NativeEvent for Event<$data> {
            fn native(&self) -> Option<web_sys::Event> {
                self.data().try_as_web_event().map(|event| event.unchecked_into())
            }

            fn halt(&self) {
                self.stop_propagation();
                if let Some(event) = self.native() {
                    event.stop_propagation();
                }
            }

            fn is_prevented(&self) -> bool {
                !self.default_action_enabled() || self.native().is_some_and(|event| event.default_prevented())
            }
        }
    )*};
}

native_events! {
    AnimationData ClipboardData CompositionData DragData FocusData FormData ImageData KeyboardData MediaData MouseData
    PointerData ScrollData SelectionData ToggleData TouchData WheelData
}

pub trait PointEvent {
    fn point(&self) -> (f64, f64);
}

macro_rules! point_events {
    ($($data:ident)*) => {$(
        impl PointEvent for Event<$data> {
            fn point(&self) -> (f64, f64) {
                self.native().map_or((0.0, 0.0), |event| client_point(event.unchecked_ref()))
            }
        }
    )*};
}

point_events! { MouseData PointerData DragData WheelData }

pub fn window() -> web_sys::Window {
    web_sys::window().expect("window")
}

pub fn document() -> web_sys::Document {
    window().document().expect("document")
}

pub fn document_element() -> HtmlElement {
    document().document_element().expect("documentElement").unchecked_into()
}

pub fn active_element() -> Option<HtmlElement> {
    document().active_element()?.dyn_into().ok()
}
