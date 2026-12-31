use dioxus::web::WebEventExt;
use jskit::num;
use ui_base::prelude::*;
use ui_base::storage;
use web_sys::HtmlElement;

use super::button::{ButtonSize, ButtonType, IconButton};
use super::hooks::{emit, merged, use_latest, watch_first_paint};
use super::layout::{attribute, is_rtl, parse_saved_size, px, rendered, styled, use_provided};
use crate::icons::{PanelLeftClose, PanelLeftOpen};

#[component]
pub fn AppShell(
    side_nav: Option<Element>,
    class: Option<String>,
    style: Option<String>,
    on_click: Option<EventHandler<MouseEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    use_hook(watch_first_paint);
    let side_nav = rendered(side_nav);
    let has_nav = side_nav.is_some();
    let mut own = styled([], style.as_deref());
    own.extend(on_click.map(onclick));
    own.extend(on_key_down.map(onkeydown));
    own.extend(reference.map(|reference| onmounted(reference.mount())));
    let all = merged(attributes, own);
    rsx! {
        div { class: classes!("flex h-full min-h-0 w-full bg-panel text-ink", class), ..all,
            {side_nav}
            main {
                class: classes!("relative flex min-h-0 min-w-0 flex-1 flex-col overflow-clip bg-app", has_nav.then_some("border-s-[0.5px] border-edge")),
                {children}
            }
        }
    }
}

const DEFAULT_WIDTH: f64 = 280.0;
const RAIL_WIDTH: f64 = 76.0;
const KEY_STEP: f64 = 16.0;

#[derive(Clone, Copy)]
struct SideNavCollapsed(Signal<bool>);

fn use_side_nav_collapsed() -> bool {
    let context = use_hook(try_consume_context::<SideNavCollapsed>);
    context.is_some_and(|context| *context.0.read())
}

#[derive(Clone, Debug, PartialEq)]
pub struct SideNavCollapsible {
    pub is_collapsed: Option<bool>,
    pub default_is_collapsed: bool,
    pub on_collapsed_change: Option<EventHandler<bool>>,
    pub has_button: bool,
    pub button_label: Option<String>,
}

impl Default for SideNavCollapsible {
    fn default() -> Self {
        SideNavCollapsible { is_collapsed: None, default_is_collapsed: false, on_collapsed_change: None, has_button: true, button_label: None }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SideNavResizable {
    pub auto_save_id: Option<String>,
    pub default_width: f64,
    pub min_width: f64,
    pub max_width: f64,
}

impl Default for SideNavResizable {
    fn default() -> Self {
        SideNavResizable { auto_save_id: None, default_width: DEFAULT_WIDTH, min_width: 180.0, max_width: 480.0 }
    }
}

fn clamp(value: f64, min: f64, max: f64) -> f64 {
    max.min(min.max(num::round(value)))
}

fn read_width(own: Option<&str>, legacy: Option<&str>) -> Option<f64> {
    let own = own.map(num::parse).filter(|own| own.is_finite() && *own > 0.0);
    own.or_else(|| parse_saved_size(legacy?)?.size.filter(|size| *size > 0.0))
}

fn saved_width(id: Option<&str>) -> Option<f64> {
    let id = id?;
    read_width(storage::get(&format!("{id}:width")).as_deref(), storage::get(&format!("astryx-resizable:{id}")).as_deref())
}

fn save_width(id: Option<&str>, width: f64) {
    if let Some(id) = id {
        storage::set(&format!("{id}:width"), &num::to_string(width));
    }
}

fn key_width(key: &str, width: f64, rtl: bool, min: f64, max: f64) -> Option<f64> {
    let next = match key {
        "ArrowRight" => width + if rtl { -KEY_STEP } else { KEY_STEP },
        "ArrowLeft" => width - if rtl { -KEY_STEP } else { KEY_STEP },
        "Home" => min,
        "End" => max,
        _ => return None,
    };
    Some(clamp(next, min, max))
}

fn width_at(handle: &HtmlElement, client_x: f64) -> Option<f64> {
    let nav = handle.parent_element()?;
    let rect = nav.rect();
    Some(if is_rtl(&nav) { rect.right - client_x } else { client_x - rect.left })
}

#[component]
fn SideNavHandle(nav_id: String, width: Signal<f64>, min: f64, max: f64, save_id: Option<String>) -> Element {
    let handle = use_element();
    let mut width = width;
    let mut dragging = use_signal(|| false);
    let mut dragged = use_hook(|| CopyValue::new(None::<f64>));
    let save_id = use_latest(save_id);

    let end = move |event: PointerEvent| {
        let (Some(pointer), Some(element)) = (event.data().try_as_web_event(), handle.get()) else { return };
        if element.has_pointer_capture(pointer.pointer_id()) {
            let _ = element.release_pointer_capture(pointer.pointer_id());
        }
        let last = dragged.write().take();
        if let Some(last) = last {
            dragging.set(false);
            save_width(save_id.peek().as_deref(), last);
        }
    };

    rsx! {
        div {
            onmounted: handle.mount(),
            role: "separator",
            "aria-label": t!("Resize sidebar"),
            "aria-orientation": "vertical",
            "aria-controls": "{nav_id}",
            "aria-valuemin": num::to_string(min),
            "aria-valuemax": num::to_string(max),
            "aria-valuenow": num::to_string(width()),
            tabindex: 0,
            "data-dragging": dragging().then_some(""),
            onpointerdown: move |event: PointerEvent| {
                let (Some(pointer), Some(element)) = (event.data().try_as_web_event(), handle.get()) else { return };
                if pointer.button() != 0 {
                    return;
                }
                event.prevent_default();
                let _ = element.set_pointer_capture(pointer.pointer_id());
                dragged.set(Some(*width.peek()));
                dragging.set(true);
            },
            onpointermove: move |event: PointerEvent| {
                let (Some(pointer), Some(element)) = (event.data().try_as_web_event(), handle.get()) else { return };
                if dragged.peek().is_none() || !element.has_pointer_capture(pointer.pointer_id()) {
                    return;
                }
                let Some(at) = width_at(&element, client_point(&pointer).0) else { return };
                let next = clamp(at, min, max);
                dragged.set(Some(next));
                width.set(next);
            },
            onpointerup: end,
            onpointercancel: end,
            onkeydown: move |event: KeyboardEvent| {
                let rtl = handle.get().is_some_and(|handle| is_rtl(&handle));
                let now = *width.peek();
                let Some(next) = key_width(&event.key().to_string(), now, rtl, min, max) else { return };
                event.prevent_default();
                width.set(next);
                save_width(save_id.peek().as_deref(), next);
            },
            class: classes!(
                "absolute inset-y-0 -end-1.5 z-20 w-3 cursor-col-resize touch-none outline-none",
                "after:absolute after:inset-y-0 after:start-[5px] after:w-0.5 after:transition-colors after:duration-(--duration-hover) motion-reduce:after:transition-none",
                "focus-visible:after:bg-focus data-dragging:after:bg-hairline",
            ),
        }
    }
}

#[component]
pub fn SideNav(
    id: Option<String>,
    header: Option<Element>,
    top_content: Option<Element>,
    footer_icons: Option<Element>,
    collapsible: Option<SideNavCollapsible>,
    resizable: Option<SideNavResizable>,
    data_collapsed: Option<String>,
    class: Option<String>,
    style: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let own_id = use_id();
    let nav_id = id.unwrap_or_else(|| format!("side-nav-{own_id}"));

    let can_collapse = collapsible.is_some();
    let collapse = collapsible.unwrap_or_default();
    let mut own_collapsed = use_signal(|| collapse.default_is_collapsed);
    let collapsed = if can_collapse { collapse.is_collapsed.unwrap_or_else(|| own_collapsed()) } else { data_collapsed.is_some() };
    let toggle = move |_| {
        if collapse.is_collapsed.is_none() {
            own_collapsed.set(!collapsed);
        }
        emit(collapse.on_collapsed_change, !collapsed);
    };
    let shows_toggle = can_collapse && collapse.has_button;

    let width = use_signal(|| {
        let sizing = resizable.clone().unwrap_or_default();
        clamp(saved_width(sizing.auto_save_id.as_deref()).unwrap_or(sizing.default_width), sizing.min_width, sizing.max_width)
    });
    let nav_width = if collapsed {
        RAIL_WIDTH
    } else if resizable.is_none() {
        DEFAULT_WIDTH
    } else {
        width()
    };
    use_provided(collapsed, SideNavCollapsed);

    let has_top = header.is_some() || top_content.is_some();
    let has_bottom = footer_icons.is_some() || shows_toggle;
    let sidebar = attribute("aria-label", t!("Sidebar"));
    let mut own = styled([("width", Some(px(nav_width)))], style.as_deref());
    own.extend(reference.map(|reference| onmounted(reference.mount())));
    let all = merged(merged(vec![sidebar], attributes), own);

    let toggle_icon = if collapsed {
        rsx! { PanelLeftOpen { size: 16, "aria-hidden": "true", class: "rtl:-scale-x-100" } }
    } else {
        rsx! { PanelLeftClose { size: 16, "aria-hidden": "true", class: "rtl:-scale-x-100" } }
    };
    rsx! {
        nav {
            id: "{nav_id}",
            "data-collapsed": collapsed.then_some(""),
            class: classes!("relative flex h-full shrink-0 flex-col bg-panel", class),
            ..all,
            if has_top {
                div { class: classes!("flex shrink-0 flex-col gap-2 p-2", collapsed.then_some("items-center")),
                    {header}
                    if let Some(top_content) = top_content {
                        div { class: classes!("flex flex-col", collapsed.then_some("items-center")), {top_content} }
                    }
                }
            }
            div {
                class: classes!(
                    "flex min-h-0 flex-1 flex-col gap-0.5 overflow-x-hidden overflow-y-auto px-2",
                    if has_top { "pt-1" } else { "pt-2" },
                    if has_bottom { "pb-1" } else { "pb-2" },
                    collapsed.then_some("items-center"),
                ),
                {children}
            }
            if has_bottom {
                div { class: classes!("flex shrink-0 items-center gap-1 px-2 pt-1 pb-2", collapsed.then_some("flex-col-reverse")),
                    if shows_toggle {
                        IconButton {
                            size: ButtonSize::Sm,
                            label: collapse.button_label.unwrap_or_else(|| if collapsed { t!("Expand sidebar") } else { t!("Collapse sidebar") }),
                            icon: toggle_icon,
                            "aria-expanded": (!collapsed).to_string(),
                            "aria-controls": "{nav_id}",
                            on_click: toggle,
                        }
                    }
                    {footer_icons}
                }
            }
            if let Some(sizing) = resizable.filter(|_| !collapsed) {
                SideNavHandle { nav_id: nav_id.clone(), width, min: sizing.min_width, max: sizing.max_width, save_id: sizing.auto_save_id }
            }
        }
    }
}

const PRESS: &str = "[transition:background-color_var(--duration-hover)_ease,scale_var(--duration-press)_var(--ease-settle)] active:scale-[0.98] active:[transition-duration:var(--duration-hover),50ms] motion-reduce:transition-none motion-reduce:active:scale-100 disabled:opacity-50";

#[component]
pub fn SideNavItem(
    label: String,
    icon: Option<Element>,
    #[props(default = false)] is_selected: bool,
    end_content: Option<Element>,
    title: Option<String>,
    aria_label: Option<String>,
    #[props(default = false)] disabled: bool,
    #[props(default = ButtonType::Button)] r#type: ButtonType,
    class: Option<String>,
    on_click: Option<EventHandler<MouseEvent>>,
    on_mouse_down: Option<EventHandler<MouseEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    on_context_menu: Option<EventHandler<MouseEvent>>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let collapsed = use_side_nav_collapsed();
    let icon = rendered(icon);
    let tone = if is_selected { "bg-raised text-ink" } else { "text-ink enabled:hover:bg-hover" };
    let mut own = Vec::new();
    own.extend(on_click.map(onclick));
    own.extend(on_mouse_down.map(onmousedown));
    own.extend(on_key_down.map(onkeydown));
    own.extend(on_context_menu.map(oncontextmenu));
    own.extend(reference.map(|reference| onmounted(reference.mount())));
    let all = merged(attributes, own);
    let current = is_selected.then_some("page");

    if collapsed {
        let Some(icon) = icon else { return VNode::empty() };
        return rsx! {
            button {
                r#type: r#type.as_str(),
                "aria-label": aria_label.unwrap_or_else(|| label.clone()),
                "aria-current": current,
                title: title.unwrap_or_else(|| label.clone()),
                disabled,
                class: classes!(
                    "relative flex size-9 shrink-0 items-center justify-center rounded-xl",
                    PRESS,
                    tone,
                    (!is_selected).then_some("text-ink-secondary"),
                    class,
                ),
                ..all,
                {icon}
            }
        };
    }

    rsx! {
        button {
            r#type: r#type.as_str(),
            "aria-label": aria_label,
            "aria-current": current,
            title,
            disabled,
            class: classes!("flex h-8 w-full min-w-0 shrink-0 items-center gap-2 rounded-xl px-2 text-start text-item", PRESS, tone, class),
            ..all,
            if let Some(icon) = icon {
                span {
                    "aria-hidden": "true",
                    class: classes!("flex size-4 shrink-0 items-center justify-center", if is_selected { "text-ink" } else { "text-ink-secondary" }),
                    {icon}
                }
            }
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if let Some(end_content) = end_content {
                span { class: "ms-auto flex shrink-0 items-center", {end_content} }
            }
        }
    }
}

#[component]
pub fn SideNavSection(
    title: String,
    end_content: Option<Element>,
    #[props(default = false)] is_header_hidden: bool,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let collapsed = use_side_nav_collapsed();
    let title_id = format!("{}-title", use_id());
    let head = rsx! {
        span { id: "{title_id}", class: "min-w-0 flex-1 truncate", "{title}" }
        if let Some(end_content) = end_content {
            span { class: "flex shrink-0 items-center", {end_content} }
        }
    };
    rsx! {
        div {
            role: "group",
            "aria-labelledby": "{title_id}",
            class: classes!(
                "flex flex-col gap-0.5",
                (!is_header_hidden).then_some(if collapsed { "pt-2 first:pt-0" } else { "pt-3 first:pt-0" }),
                collapsed.then_some("items-center"),
                class,
            ),
            ..attributes,
            if is_header_hidden || collapsed {
                div { class: "sr-only", {head} }
            } else {
                div { class: "flex h-7 items-center gap-2 ps-2 pe-1 text-body text-ink-secondary", {head} }
            }
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 너비는_반올림해_범위에_묶는다() {
        assert_eq!(clamp(200.5, 180.0, 480.0), 201.0);
        assert_eq!(clamp(100.0, 180.0, 480.0), 180.0);
        assert_eq!(clamp(900.0, 180.0, 480.0), 480.0);
    }

    #[test]
    fn 글쇠는_방향과_글_방향을_따른다() {
        assert_eq!(key_width("ArrowRight", 280.0, false, 180.0, 480.0), Some(296.0));
        assert_eq!(key_width("ArrowRight", 280.0, true, 180.0, 480.0), Some(264.0));
        assert_eq!(key_width("ArrowLeft", 280.0, false, 180.0, 480.0), Some(264.0));
        assert_eq!(key_width("ArrowLeft", 180.0, false, 180.0, 480.0), Some(180.0));
        assert_eq!(key_width("Home", 280.0, false, 180.0, 480.0), Some(180.0));
        assert_eq!(key_width("End", 280.0, false, 180.0, 480.0), Some(480.0));
        assert_eq!(key_width("a", 280.0, false, 180.0, 480.0), None);
    }

    #[test]
    fn 저장한_너비는_새_자리를_먼저_본다() {
        assert_eq!(read_width(Some("300"), Some("240")), Some(300.0));
        assert_eq!(read_width(Some("나쁨"), Some("240")), Some(240.0));
        assert_eq!(read_width(None, Some("{\"size\":320}")), Some(320.0));
        assert_eq!(read_width(Some("0"), Some("{\"size\":-3}")), None);
        assert_eq!(read_width(None, Some("{")), None);
        assert_eq!(read_width(None, None), None);
    }
}
