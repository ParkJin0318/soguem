use jskit::num;
use serde_json::Value;
use ui_base::NativeEvent;
use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use super::{is_rtl, px};

jskit::string_enum! {
    pub enum ResizableDirection { Horizontal = "horizontal", Vertical = "vertical" }
}

#[derive(Clone, Copy, PartialEq)]
pub struct ResizableLink {
    handle: CopyValue<Option<HtmlElement>>,
    panel: CopyValue<Option<HtmlElement>>,
    live: CopyValue<Option<f64>>,
}

impl ResizableLink {
    pub fn handle(&self) -> Option<HtmlElement> {
        self.handle.read().clone().filter(|element| element.is_connected())
    }

    pub fn panel(&self) -> Option<HtmlElement> {
        self.panel.read().clone().filter(|element| element.is_connected())
    }

    pub fn live(&self) -> Option<f64> {
        *self.live.read()
    }

    pub fn attach_handle(mut self, element: Option<HtmlElement>) {
        self.handle.set(element);
    }

    pub fn attach_panel(mut self, element: Option<HtmlElement>) {
        self.panel.set(element);
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct ResizableProps {
    pub size: f64,
    pub is_collapsed: bool,
    pub is_dragging: bool,
    pub min_size: f64,
    pub max_size: f64,
    pub collapsible: bool,
    pub direction: ResizableDirection,
    pub link: ResizableLink,
    pub start: Callback<()>,
    pub r#move: Callback<f64>,
    pub end: Callback<()>,
    pub cancel: Callback<()>,
    pub toggle: Callback<()>,
}

#[derive(Clone, Copy, PartialEq)]
pub struct ResizableRegion {
    pub size: f64,
    pub is_collapsed: bool,
    pub collapse: Callback<()>,
    pub expand: Callback<()>,
    pub resize: Callback<f64>,
    pub props: ResizableProps,
}

impl From<ResizableRegion> for ResizableProps {
    fn from(region: ResizableRegion) -> Self {
        region.props
    }
}

pub struct RegionMarker;

impl dioxus::core::SuperFrom<ResizableRegion, RegionMarker> for Option<ResizableProps> {
    fn super_from(region: ResizableRegion) -> Self {
        Some(region.props)
    }
}

#[derive(Clone, PartialEq)]
pub struct ResizableOptions {
    pub default_size: f64,
    pub min_size: f64,
    pub max_size: f64,
    pub collapsible: bool,
    pub default_is_collapsed: Option<bool>,
    pub is_collapsed: Option<bool>,
    pub on_collapse_change: Option<EventHandler<bool>>,
    pub auto_save_id: Option<String>,
    pub direction: ResizableDirection,
}

impl Default for ResizableOptions {
    fn default() -> Self {
        ResizableOptions {
            default_size: 250.0,
            min_size: 50.0,
            max_size: f64::INFINITY,
            collapsible: false,
            default_is_collapsed: None,
            is_collapsed: None,
            on_collapse_change: None,
            auto_save_id: None,
            direction: ResizableDirection::Horizontal,
        }
    }
}

const STORAGE_PREFIX: &str = "astryx-resizable:";
const COLLAPSE_BELOW: f64 = 40.0;
const KEY_STEP: f64 = 10.0;
const KEY_STEP_LARGE: f64 = 50.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SavedSize {
    pub size: Option<f64>,
    pub is_collapsed: Option<bool>,
}

pub fn parse_saved_size(raw: &str) -> Option<SavedSize> {
    match serde_json::from_str::<Value>(raw).ok()? {
        Value::Number(number) => match number.as_f64()? {
            0.0 => Some(SavedSize { size: None, is_collapsed: Some(true) }),
            size => Some(SavedSize { size: Some(size), is_collapsed: None }),
        },
        Value::Object(saved) => {
            let size = saved.get("size").and_then(Value::as_f64).filter(|size| *size > 0.0);
            let is_collapsed = saved.get("isCollapsed") == Some(&Value::Bool(true));
            (size.is_some() || is_collapsed).then_some(SavedSize { size, is_collapsed: Some(is_collapsed) })
        }
        _ => None,
    }
}

fn load_saved(key: Option<&str>) -> Option<SavedSize> {
    let key = key.filter(|key| !key.is_empty())?;
    parse_saved_size(&storage::get(&format!("{STORAGE_PREFIX}{key}"))?)
}

fn save(key: Option<&str>, size: f64, is_collapsed: bool) {
    if let Some(key) = key.filter(|key| !key.is_empty()) {
        storage::set(&format!("{STORAGE_PREFIX}{key}"), &format!("{{\"size\":{},\"isCollapsed\":{is_collapsed}}}", num::to_string(size)));
    }
}

fn clamp(value: f64, min: f64, max: f64) -> f64 {
    value.max(min).min(max)
}

#[derive(Clone, Copy, PartialEq)]
struct Kept {
    size: f64,
    collapsed: bool,
}

#[derive(Clone)]
struct Live {
    size: f64,
    collapsed: bool,
    options: ResizableOptions,
}

#[derive(Clone, Copy)]
struct Gesture {
    from: f64,
    raw: f64,
    size: f64,
    before: Option<f64>,
    reopened: bool,
}

pub fn use_resizable(options: ResizableOptions) -> ResizableRegion {
    let mut state = use_signal(|| {
        let saved = load_saved(options.auto_save_id.as_deref());
        Kept {
            size: saved.and_then(|saved| saved.size).unwrap_or(options.default_size),
            collapsed: saved.and_then(|saved| saved.is_collapsed).or(options.default_is_collapsed).unwrap_or(false),
        }
    });
    let mut dragging = use_signal(|| false);
    let link = use_hook(|| ResizableLink { handle: CopyValue::new(None), panel: CopyValue::new(None), live: CopyValue::new(None) });
    let ResizableOptions { min_size, max_size, collapsible, direction, .. } = options;
    let size = clamp(state().size, min_size, max_size);
    let collapsed = collapsible && options.is_collapsed.unwrap_or(state().collapsed);

    let fresh = Live { size, collapsed, options };
    let mut live = use_hook(|| CopyValue::new(fresh.clone()));
    live.set(fresh);
    let mut gesture = use_hook(|| CopyValue::new(None::<Gesture>));
    let mut pending = use_hook(|| CopyValue::new(None::<Frame>));

    let mut set_collapsed = move |next: bool, size_after: Option<f64>| {
        let now = live.read().clone();
        if !now.options.collapsible || now.collapsed == next {
            return;
        }
        if now.options.is_collapsed.is_none() {
            let size = size_after.unwrap_or(state.peek().size);
            state.set(Kept { size, collapsed: next });
            live.write().collapsed = next;
        } else if let Some(size) = size_after {
            let collapsed = state.peek().collapsed;
            state.set(Kept { size, collapsed });
        }
        save(now.options.auto_save_id.as_deref(), size_after.unwrap_or(now.size), next);
        if let Some(on_collapse_change) = now.options.on_collapse_change {
            on_collapse_change.call(next);
        }
    };
    let mut set_size = move |size: f64| {
        let collapsed = state.peek().collapsed;
        state.set(Kept { size, collapsed });
    };

    let collapse = use_callback(move |()| set_collapsed(true, None));
    let expand = use_callback(move |()| set_collapsed(false, None));
    let toggle = use_callback(move |()| {
        let next = !live.read().collapsed;
        set_collapsed(next, None);
    });
    let resize = use_callback(move |next: f64| {
        let now = live.read().clone();
        let bounded = clamp(next, now.options.min_size, now.options.max_size);
        set_size(bounded);
        live.write().size = bounded;
        if now.collapsed {
            set_collapsed(false, None);
        } else {
            save(now.options.auto_save_id.as_deref(), bounded, false);
        }
    });

    let start = use_callback(move |()| {
        let now = live.read().clone();
        let from = if now.collapsed { 0.0 } else { now.size };
        gesture.set(Some(Gesture { from, raw: from, size: now.size, before: (!now.collapsed).then_some(now.size), reopened: false }));
        dragging.set(true);
    });

    let drag_to = use_callback(move |delta: f64| {
        let Some(mut drag) = gesture() else { return };
        let now = live.read().clone();
        drag.raw = drag.from + delta;
        let next = clamp(drag.raw, now.options.min_size, now.options.max_size);
        if now.collapsed {
            let reopens = drag.raw >= COLLAPSE_BELOW && !drag.reopened;
            if reopens {
                drag.reopened = true;
                drag.size = next;
            }
            gesture.set(Some(drag));
            if reopens {
                set_collapsed(false, Some(next));
            }
            return;
        }
        drag.size = next;
        gesture.set(Some(drag));
        if let Some(panel) = link.panel() {
            let mut link = link;
            link.live.set(Some(next));
            let side = if now.options.direction == ResizableDirection::Horizontal { "width" } else { "height" };
            panel.set_style(side, &px(next));
            if let Some(handle) = link.handle() {
                let _ = handle.set_attribute("aria-valuenow", &num::to_string(next));
            }
            return;
        }
        if let Some(waiting) = pending() {
            waiting.cancel();
        }
        pending.set(Some(frame(move || set_size(next))));
    });

    let mut finish = move |closes: bool| {
        let drag = gesture();
        gesture.set(None);
        if let Some(waiting) = pending.write().take() {
            waiting.cancel();
        }
        let mut link = link;
        link.live.set(None);
        dragging.set(false);
        let Some(drag) = drag else { return };
        let now = live.read().clone();
        if closes && now.options.collapsible && !now.collapsed && drag.raw < COLLAPSE_BELOW {
            set_collapsed(true, Some(drag.before.unwrap_or(now.size)));
            return;
        }
        set_size(drag.size);
        live.write().size = drag.size;
        save(now.options.auto_save_id.as_deref(), drag.size, now.collapsed);
    };
    let end = use_callback(move |()| finish(true));
    let cancel = use_callback(move |()| finish(false));

    ResizableRegion {
        size: if collapsed { 0.0 } else { size },
        is_collapsed: collapsed,
        collapse,
        expand,
        resize,
        props: ResizableProps {
            size,
            is_collapsed: collapsed,
            is_dragging: dragging(),
            min_size,
            max_size,
            collapsible,
            direction,
            link,
            start,
            r#move: drag_to,
            end,
            cancel,
            toggle,
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResizeBounds {
    pub size: f64,
    pub min_size: f64,
    pub max_size: f64,
    pub is_collapsed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ResizeKey {
    Stay,
    Step(f64),
    Toggle,
}

pub fn resize_key(key: &str, shift: bool, horizontal: bool, sign: f64, bounds: ResizeBounds) -> Option<ResizeKey> {
    if shift && !key.starts_with("Arrow") {
        return None;
    }
    let amount = if shift { KEY_STEP_LARGE } else { KEY_STEP };
    let (forward, backward) = if horizontal { ("ArrowRight", "ArrowLeft") } else { ("ArrowDown", "ArrowUp") };
    match key {
        _ if key == forward || key == backward => {
            let grows = (if key == forward { sign } else { -sign }) > 0.0;
            Some(match (bounds.is_collapsed, grows) {
                (true, true) => ResizeKey::Step((bounds.min_size + amount).max(COLLAPSE_BELOW)),
                (true, false) => ResizeKey::Stay,
                (false, _) => ResizeKey::Step(if grows { amount } else { -amount }),
            })
        }
        "Home" if bounds.is_collapsed => Some(ResizeKey::Stay),
        "Home" => Some(ResizeKey::Step(bounds.min_size - bounds.size)),
        "End" if bounds.is_collapsed || !bounds.max_size.is_finite() => Some(ResizeKey::Stay),
        "End" => Some(ResizeKey::Step(bounds.max_size - bounds.size)),
        "Enter" => Some(ResizeKey::Toggle),
        _ => None,
    }
}

#[derive(Clone)]
struct Held {
    id: i32,
    origin: f64,
    flip: f64,
    cursor: String,
}

fn pointer_of(event: &PointerEvent) -> Option<web_sys::PointerEvent> {
    event.native()?.dyn_into().ok()
}

#[component]
pub fn ResizeHandle(
    #[props(into)] resizable: ResizableProps,
    #[props(default = ResizableDirection::Horizontal)] direction: ResizableDirection,
    #[props(default = false)] is_reversed: bool,
    #[props(default = false)] has_divider: bool,
    label: Option<String>,
    is_always_visible: Option<bool>,
    class: Option<String>,
) -> Element {
    let _ = is_always_visible;
    let region = resizable;
    let horizontal = direction == ResizableDirection::Horizontal;
    let root = use_element();
    let mut drag = use_hook(|| CopyValue::new(None::<Held>));
    let link = region.link;
    use_layout(link, move || link.attach_handle(root.get()));

    let mut release = move |completed: bool| {
        let Some(held) = drag.write().take() else { return };
        document_element().set_style("cursor", &held.cursor);
        if let Some(element) = root.get().filter(|element| element.has_pointer_capture(held.id)) {
            let _ = element.release_pointer_capture(held.id);
        }
        if completed {
            region.end.call(());
        } else {
            region.cancel.call(());
        }
    };
    let sign = move |element: &HtmlElement| {
        let rtl = horizontal && is_rtl(element);
        (if rtl { -1.0 } else { 1.0 }) * (if is_reversed { -1.0 } else { 1.0 })
    };
    let along = move |event: &web_sys::PointerEvent| {
        let (x, y) = client_point(event);
        if horizontal { x } else { y }
    };

    let on_pointer_down = move |event: PointerEvent| {
        let (Some(pointer), Some(element)) = (pointer_of(&event), root.get()) else { return };
        if pointer.button() != 0 {
            return;
        }
        event.prevent_default();
        let _ = element.set_pointer_capture(pointer.pointer_id());
        let page = document_element();
        let cursor = page.style().get_property_value("cursor").unwrap_or_default();
        drag.set(Some(Held { id: pointer.pointer_id(), origin: along(&pointer), flip: sign(&element), cursor }));
        page.set_style("cursor", if horizontal { "col-resize" } else { "row-resize" });
        region.start.call(());
    };
    let on_pointer_move = move |event: PointerEvent| {
        let Some(pointer) = pointer_of(&event) else { return };
        let Some(held) = drag.peek().clone().filter(|held| held.id == pointer.pointer_id()) else { return };
        region.r#move.call((along(&pointer) - held.origin) * held.flip);
    };
    let on_key_down = move |event: KeyboardEvent| {
        let keys = event.modifiers();
        let Some(element) = root.get() else { return };
        if keys.alt() || keys.ctrl() || keys.meta() {
            return;
        }
        let bounds = ResizeBounds { size: region.size, min_size: region.min_size, max_size: region.max_size, is_collapsed: region.is_collapsed };
        let Some(action) = resize_key(&event.key().to_string(), keys.shift(), horizontal, sign(&element), bounds) else { return };
        event.prevent_default();
        match action {
            ResizeKey::Stay => {}
            ResizeKey::Toggle => region.toggle.call(()),
            ResizeKey::Step(delta) => {
                region.start.call(());
                region.r#move.call(delta);
                region.end.call(());
            }
        }
    };

    rsx! {
        div {
            onmounted: root.mount(),
            role: "separator",
            tabindex: 0,
            "aria-label": label.unwrap_or_else(|| t!("Resize")),
            "aria-orientation": if horizontal { "vertical" } else { "horizontal" },
            "aria-valuenow": num::to_string(if region.is_collapsed { region.min_size } else { region.size }),
            "aria-valuemin": num::to_string(region.min_size),
            "aria-valuemax": region.max_size.is_finite().then(|| num::to_string(region.max_size)),
            "aria-valuetext": region.is_collapsed.then(|| t!("Collapsed")),
            "data-dragging": region.is_dragging.then_some("true"),
            onpointerdown: on_pointer_down,
            onpointermove: on_pointer_move,
            onpointerup: move |_| release(true),
            onpointercancel: move |_| release(false),
            onlostpointercapture: move |_| release(false),
            onkeydown: on_key_down,
            ondoubleclick: move |_| region.toggle.call(()),
            class: classes!(
                "relative z-10 flex-none touch-none select-none outline-none",
                "before:absolute after:absolute after:opacity-0 after:transition-opacity after:duration-(--duration-hover) motion-reduce:after:transition-none",
                "hover:after:opacity-100 focus-visible:after:bg-focus focus-visible:after:opacity-100 data-dragging:after:opacity-100",
                "after:bg-hairline",
                if horizontal {
                    "cursor-col-resize self-stretch before:-inset-x-1 before:inset-y-0 after:inset-y-0 after:left-1/2 after:w-0.5 after:-translate-x-1/2"
                } else {
                    "cursor-row-resize w-full before:-inset-y-1 before:inset-x-0 after:inset-x-0 after:top-1/2 after:h-0.5 after:-translate-y-1/2"
                },
                match (has_divider, horizontal) {
                    (true, true) => "w-[0.5px] bg-edge",
                    (true, false) => "h-[0.5px] bg-edge",
                    (false, true) => "w-0",
                    (false, false) => "h-0",
                },
                class,
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn golden(name: &str) -> Vec<serde_json::Value> {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/logic.json");
        let golden: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        golden[name].as_array().filter(|list| !list.is_empty()).unwrap().clone()
    }

    #[test]
    fn 저장된_크기를_골든과_같게_읽는다() {
        for case in golden("saved") {
            let raw = case["raw"].as_str().unwrap();
            let saved = parse_saved_size(raw).map_or(Value::Null, |saved| serde_json::json!({ "size": saved.size, "isCollapsed": saved.is_collapsed }));
            let wanted = case["saved"]
                .as_object()
                .map_or(Value::Null, |saved| serde_json::json!({ "size": saved["size"].as_f64(), "isCollapsed": saved["isCollapsed"] }));
            assert_eq!(saved, wanted, "{raw}");
        }
    }

    #[test]
    fn 화살표는_손잡이가_놓인_쪽으로_넓힌다() {
        let bounds = ResizeBounds { size: 200.0, min_size: 100.0, max_size: 400.0, is_collapsed: false };
        let press = |key: &str, shift, horizontal, sign| resize_key(key, shift, horizontal, sign, bounds);
        assert_eq!(press("ArrowRight", false, true, 1.0), Some(ResizeKey::Step(10.0)));
        assert_eq!(press("ArrowRight", true, true, -1.0), Some(ResizeKey::Step(-50.0)));
        assert_eq!(press("ArrowUp", false, false, 1.0), Some(ResizeKey::Step(-10.0)));
        assert_eq!(press("ArrowUp", false, true, 1.0), None);
        assert_eq!(press("Home", false, true, 1.0), Some(ResizeKey::Step(-100.0)));
        assert_eq!(press("End", false, true, 1.0), Some(ResizeKey::Step(200.0)));
        assert_eq!(press("Home", true, true, 1.0), None);
        assert_eq!(press("Enter", false, true, 1.0), Some(ResizeKey::Toggle));
    }

    #[test]
    fn 접힌_칸은_넓히는_키로만_열린다() {
        let bounds = ResizeBounds { size: 200.0, min_size: 20.0, max_size: f64::INFINITY, is_collapsed: true };
        let press = |key: &str| resize_key(key, false, true, 1.0, bounds);
        assert_eq!(press("ArrowRight"), Some(ResizeKey::Step(40.0)));
        assert_eq!(press("ArrowLeft"), Some(ResizeKey::Stay));
        assert_eq!(press("Home"), Some(ResizeKey::Stay));
        assert_eq!(press("End"), Some(ResizeKey::Stay));
    }
}
