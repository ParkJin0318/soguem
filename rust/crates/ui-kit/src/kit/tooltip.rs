use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, MouseEvent as NativeMouseEvent, Node};

use crate::ui::layout::rendered;
use crate::ui::{self, Placement, use_node_ref};

const TOOLTIP_DELAY_MS: u32 = 300;
const TOOLTIP_GROUP_MS: f64 = 200.0;
const STASH: &str = "data-kit-title";

jskit::string_enum! {
    pub enum TooltipSide { Top = "top", Bottom = "bottom" }
}

#[component]
pub fn Tooltip(label: Option<Element>, #[props(default = TooltipSide::Top)] side: TooltipSide, children: Element) -> Element {
    let placement = if side == TooltipSide::Bottom { Placement::Below } else { Placement::Above };
    let content = rendered(label);
    rsx! { ui::Tooltip { is_enabled: content.is_some(), content, placement, delay: i64::from(TOOLTIP_DELAY_MS), {children} } }
}

#[derive(Clone, PartialEq)]
struct Titled {
    target: HtmlElement,
    label: String,
    serial: u64,
}

#[derive(Clone)]
struct TitleWatch {
    current: Option<HtmlElement>,
    visible: bool,
    closed_at: f64,
    serial: u64,
}

fn clock() -> f64 {
    window().performance().map(|performance| performance.now()).unwrap_or_default()
}

fn restore(target: &HtmlElement) {
    if let Some(label) = target.get_attribute(STASH).filter(|_| !target.has_attribute("title")) {
        let _ = target.set_attribute("title", &label);
    }
    let _ = target.remove_attribute(STASH);
}

#[derive(Clone, Copy)]
struct TitleHost {
    watch: CopyValue<TitleWatch>,
    shown: Signal<Option<Titled>>,
    timer: Timer,
}

impl TitleHost {
    fn close(mut self) {
        let mut watch = self.watch.write();
        if watch.visible {
            watch.closed_at = clock();
        }
        watch.visible = false;
        drop(watch);
        if self.shown.peek().is_some() {
            self.shown.set(None);
        }
    }

    fn hide(self) {
        self.timer.clear();
        self.close();
    }

    fn release(mut self) {
        self.timer.clear();
        let current = self.watch.write().current.take();
        if let Some(current) = current {
            restore(&current);
        }
        self.close();
    }

    fn over(mut self, target: Option<HtmlElement>) {
        let Some(target) = target else { return };
        if self.watch.peek().current.as_ref() == Some(&target) {
            return;
        }
        let label = target.get_attribute("title").unwrap_or_default();
        self.release();
        if jskit::text::trim(&label).is_empty() {
            return;
        }
        let _ = target.set_attribute(STASH, &label);
        let _ = target.remove_attribute("title");
        let warm = clock() - self.watch.peek().closed_at < TOOLTIP_GROUP_MS;
        self.watch.write().current = Some(target.clone());
        self.timer.set(if warm { 0 } else { TOOLTIP_DELAY_MS }, move || self.reveal(target, label));
    }

    fn reveal(mut self, target: HtmlElement, label: String) {
        if self.watch.peek().current.as_ref() != Some(&target) || !target.is_connected() {
            return;
        }
        let mut watch = self.watch.write();
        watch.visible = true;
        watch.serial += 1;
        let serial = watch.serial;
        drop(watch);
        self.shown.set(Some(Titled { target, label, serial }));
    }

    fn out(self, next: Option<Node>) {
        let Some(current) = self.watch.peek().current.clone() else { return };
        if !next.is_some_and(|next| current.contains(Some(&next))) {
            self.release();
        }
    }
}

#[component]
pub fn TooltipHost() -> Element {
    let shown = use_signal(|| None::<Titled>);
    let watch = use_hook(|| CopyValue::new(TitleWatch { current: None, visible: false, closed_at: f64::NEG_INFINITY, serial: 0 }));
    let host = TitleHost { watch, shown, timer: use_timer() };
    use_listener(Target::Document, "mouseover", true, move |event| {
        host.over(event.target_element().and_then(|target| target.closest_html("[title]")));
    });
    use_listener(Target::Document, "mouseout", true, move |event| {
        let related = event.dyn_into::<NativeMouseEvent>().ok().and_then(|event| event.related_target());
        host.out(related.and_then(|related| related.dyn_into().ok()));
    });
    use_listener(Target::Document, "mousedown", true, move |_| host.hide());
    use_listener(Target::Document, "keydown", true, move |_| host.hide());
    use_listener(Target::Window, "scroll", true, move |_| host.hide());
    use_listener(Target::Window, "blur", false, move |_| host.release());
    use_mount(move || {
        move || {
            if let Some(current) = host.watch.peek().current.as_ref() {
                restore(current);
            }
        }
    });
    let Some(Titled { target, label, serial }) = shown() else { return VNode::empty() };
    rsx! { TitleTooltip { key: "{serial}", target, label } }
}

#[component]
fn TitleTooltip(target: HtmlElement, label: String) -> Element {
    let anchor = use_node_ref();
    use_hook(|| anchor.set(Some(target)));
    rsx! { ui::Tooltip { anchor_ref: anchor, content: rsx! { "{label}" }, is_open: true, delay: 0 } }
}
