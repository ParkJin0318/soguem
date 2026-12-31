use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{EventTarget, HtmlElement};

use super::surface_style;
use super::trigger::{HeldNode, add_anchor_name, mounted_html, use_held_node, use_trigger_child};
use crate::ui::hooks::{emit, use_latest, use_presence};
use crate::ui::layer::{Alignment, AnchorRef, NodeRef, Placement, floating_style, use_anchor_name, use_layer};
use crate::ui::layout::{rendered, styled};

#[derive(Clone, Copy)]
struct HoverOptions {
    delay: i64,
    hide_delay: i64,
    is_open: Option<bool>,
    is_enabled: bool,
    on_open_change: Option<EventHandler<bool>>,
    on_show: Option<EventHandler<()>>,
    on_hide: Option<EventHandler<()>>,
    opens_on_focus: fn(&HtmlElement) -> bool,
    closes_on_press: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Hover {
    shown: Signal<bool>,
    now: CopyValue<bool>,
    options: CopyValue<HoverOptions>,
    card: CopyValue<Option<ElementRef>>,
    timer: Timer,
}

fn related(event: &web_sys::Event) -> Option<EventTarget> {
    match event.dyn_ref::<web_sys::MouseEvent>() {
        Some(event) => event.related_target(),
        None => event.dyn_ref::<web_sys::FocusEvent>()?.related_target(),
    }
}

impl Hover {
    fn set(mut self, next: bool) {
        self.timer.clear();
        let options = self.options.cloned();
        if options.is_open.is_none() && *self.shown.peek() != next {
            self.shown.set(next);
        }
        if self.now.cloned() == next {
            return;
        }
        self.now.set(next);
        emit(options.on_open_change, next);
        emit(if next { options.on_show } else { options.on_hide }, ());
    }

    fn schedule(self, next: bool, node: Option<HtmlElement>) {
        self.timer.clear();
        let options = self.options.cloned();
        let wait = if next { options.delay } else { options.hide_delay };
        if wait <= 0 {
            self.set(next);
            return;
        }
        self.timer.set(u32::try_from(wait).unwrap_or(u32::MAX), move || {
            if next && node.is_some_and(|node| !node.is_connected()) {
                return;
            }
            self.set(next);
        });
    }

    fn in_card(self, target: Option<&EventTarget>) -> bool {
        self.card.cloned().is_some_and(|card| card.contains(target))
    }

    fn attach(self, node: &HtmlElement) -> Cleanup {
        let inside = {
            let node = node.clone();
            move |event: &web_sys::Event| {
                let related = related(event);
                node.contains_target(related.as_ref()) || self.in_card(related.as_ref())
            }
        };
        let on = |event, f: Box<dyn Fn(web_sys::Event)>| listen(node, event, ListenerOptions::default(), f);
        let listeners = [
            on("pointerover", {
                let (inside, node) = (inside.clone(), node.clone());
                Box::new(move |event| {
                    if self.options.peek().is_enabled && !inside(&event) {
                        self.schedule(true, Some(node.clone()));
                    }
                })
            }),
            on("pointerout", {
                let inside = inside.clone();
                Box::new(move |event| {
                    if !inside(&event) {
                        self.schedule(false, None);
                    }
                })
            }),
            on("focusin", {
                let node = node.clone();
                Box::new(move |event| {
                    let options = self.options.cloned();
                    let target = event.target().and_then(|target| target.dyn_into::<HtmlElement>().ok());
                    if options.is_enabled && target.is_some_and(|target| (options.opens_on_focus)(&target)) {
                        self.schedule(true, Some(node.clone()));
                    }
                })
            }),
            on(
                "focusout",
                Box::new(move |event| {
                    if !inside(&event) {
                        self.set(false);
                    }
                }),
            ),
            on(
                "pointerdown",
                Box::new(move |_| {
                    if self.options.peek().closes_on_press {
                        self.set(false);
                    }
                }),
            ),
            on(
                "keydown",
                Box::new(move |event| {
                    let escape = event.dyn_ref::<web_sys::KeyboardEvent>().is_some_and(|event| event.key() == "Escape");
                    if escape && self.now.cloned() {
                        self.set(false);
                    }
                }),
            ),
        ];
        Box::new(move || {
            self.timer.clear();
            drop(listeners);
        })
    }

    fn card_over(self) {
        if self.now.cloned() {
            self.timer.clear();
        }
    }

    fn card_out(self, event: Option<web_sys::Event>, trigger: Option<HtmlElement>) {
        let target = event.as_ref().and_then(related);
        if trigger.is_some_and(|trigger| trigger.contains_target(target.as_ref())) || self.in_card(target.as_ref()) {
            return;
        }
        self.schedule(false, None);
    }
}

fn use_hover(options: HoverOptions) -> (bool, Hover) {
    let shown = use_signal(|| false);
    let open = options.is_open.unwrap_or_else(|| shown());
    let hover = Hover { shown, now: use_latest(open), options: use_latest(options), card: use_hook(|| CopyValue::new(None)), timer: use_timer() };
    (open, hover)
}

pub(crate) fn described_with(list: &str, id: &str) -> Option<String> {
    let mut ids: Vec<&str> = list.split(' ').filter(|part| !part.is_empty()).collect();
    if ids.contains(&id) {
        return None;
    }
    ids.push(id);
    Some(ids.join(" "))
}

pub(crate) fn described_without(list: &str, id: &str) -> Option<String> {
    let rest: Vec<&str> = list.split(' ').filter(|part| !part.is_empty() && *part != id).collect();
    (!rest.is_empty()).then(|| rest.join(" "))
}

fn use_described_by(element: NodeRef, id: &str, open: bool) {
    const NAME: &str = "aria-describedby";
    let id = id.to_owned();
    use_layout((id.clone(), open), move || {
        let node = element.get().filter(|_| open)?;
        let ids = described_with(&node.get_attribute(NAME).unwrap_or_default(), &id)?;
        let _ = node.set_attribute(NAME, &ids);
        Some(move || {
            let _ = match described_without(&node.get_attribute(NAME).unwrap_or_default(), &id) {
                Some(rest) => node.set_attribute(NAME, &rest),
                None => node.remove_attribute(NAME),
            };
        })
    });
}

fn focus_is_visible(target: &HtmlElement) -> bool {
    target.matches(":focus-visible").unwrap_or(false)
}

fn use_held_pair(anchor_name: &str, hover: Hover) -> (HeldNode, HeldNode, EventHandler<MountedEvent>) {
    let name = anchor_name.to_owned();
    let position = use_held_node(move |node| Box::new(add_anchor_name(node, &name)));
    let interaction = use_held_node(move |node| hover.attach(node));
    let reference = use_hook(|| {
        EventHandler::new(move |event: MountedEvent| {
            let node = mounted_html(&event);
            position.set(node.clone());
            interaction.set(node);
        })
    });
    (position, interaction, reference)
}

#[derive(Clone, Debug, PartialEq)]
pub struct TooltipOptions {
    pub placement: Placement,
    pub alignment: Alignment,
    pub delay: i64,
    pub hide_delay: i64,
    pub is_open: Option<bool>,
    pub is_enabled: bool,
    pub on_open_change: Option<EventHandler<bool>>,
}

impl Default for TooltipOptions {
    fn default() -> Self {
        TooltipOptions {
            placement: Placement::Above,
            alignment: Alignment::Center,
            delay: 200,
            hide_delay: 0,
            is_open: None,
            is_enabled: true,
            on_open_change: None,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct TooltipHandle {
    pub reference: EventHandler<MountedEvent>,
    pub position_ref: HeldNode,
    pub interaction_ref: HeldNode,
    pub anchor_id: String,
    pub described_by: String,
    pub is_open: bool,
    placement: Placement,
    alignment: Alignment,
    layer: ElementRef,
    hover: Hover,
}

impl TooltipHandle {
    pub fn show(&self) {
        self.hover.set(true);
    }

    pub fn hide(&self) {
        self.hover.set(false);
    }

    pub fn render_tooltip(&self, content: Option<Element>) -> Element {
        let Some(content) = rendered(content).filter(|_| self.is_open) else { return VNode::empty() };
        let style = styled(floating_style(&self.anchor_id, self.placement, self.alignment, 6.0), None);
        rsx! {
            div {
                onmounted: self.layer.mount(),
                "popover": "manual",
                role: "tooltip",
                id: "{self.described_by}",
                "data-passive-layer": "",
                class: "ui-tooltip animate-fade-in motion-reduce:animate-none",
                ..style,
                {content}
            }
        }
    }
}

pub fn use_tooltip(options: TooltipOptions) -> TooltipHandle {
    let id = use_id().to_string();
    let anchor_name = use_anchor_name();
    let (open, hover) = use_hover(HoverOptions {
        delay: options.delay,
        hide_delay: options.hide_delay,
        is_open: options.is_open,
        is_enabled: options.is_enabled,
        on_open_change: options.on_open_change,
        on_show: None,
        on_hide: None,
        opens_on_focus: focus_is_visible,
        closes_on_press: true,
    });
    let (position_ref, interaction_ref, reference) = use_held_pair(&anchor_name, hover);
    let layer = use_layer(open, None, Some(position_ref.node().into()));
    use_described_by(interaction_ref.node(), &id, open);
    TooltipHandle {
        reference,
        position_ref,
        interaction_ref,
        anchor_id: anchor_name,
        described_by: id,
        is_open: open,
        placement: options.placement,
        alignment: options.alignment,
        layer,
        hover,
    }
}

#[component]
pub fn Tooltip(
    content: Option<Element>,
    #[props(default = Placement::Above)] placement: Placement,
    #[props(default = Alignment::Center)] alignment: Alignment,
    #[props(default = 200)] delay: i64,
    #[props(default = 0)] hide_delay: i64,
    anchor_ref: Option<AnchorRef>,
    is_open: Option<bool>,
    #[props(default = true)] is_enabled: bool,
    on_open_change: Option<EventHandler<bool>>,
    children: Option<Element>,
) -> Element {
    let tooltip = use_tooltip(TooltipOptions { placement, alignment, delay, hide_delay, is_open, is_enabled, on_open_change });
    let (position, interaction) = (tooltip.position_ref, tooltip.interaction_ref);
    use_layout(anchor_ref, move || {
        let node = anchor_ref?.get()?;
        position.set(Some(node.clone()));
        interaction.set(Some(node.clone()));
        Some(move || {
            position.release(&node);
            interaction.release(&node);
        })
    });
    let children = children.unwrap_or_else(VNode::empty);
    rsx! {
        if anchor_ref.is_some() {
            {children}
        } else {
            TriggerChild { interaction, position, {children} }
        }
        {tooltip.render_tooltip(content)}
    }
}

#[component]
fn TriggerChild(interaction: HeldNode, position: HeldNode, children: Element) -> Element {
    use_trigger_child(children, interaction, position)
}

#[derive(Clone, Debug, PartialEq)]
pub struct HoverCardOptions {
    pub placement: Placement,
    pub alignment: Alignment,
    pub delay: i64,
    pub hide_delay: i64,
    pub is_open: Option<bool>,
    pub is_enabled: bool,
    pub on_open_change: Option<EventHandler<bool>>,
    pub label: Option<String>,
    pub on_show: Option<EventHandler<()>>,
    pub on_hide: Option<EventHandler<()>>,
}

impl Default for HoverCardOptions {
    fn default() -> Self {
        HoverCardOptions {
            placement: Placement::Above,
            alignment: Alignment::Center,
            delay: 300,
            hide_delay: 200,
            is_open: None,
            is_enabled: true,
            on_open_change: None,
            label: None,
            on_show: None,
            on_hide: None,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct HoverCardHandle {
    pub reference: EventHandler<MountedEvent>,
    pub position_ref: HeldNode,
    pub interaction_ref: HeldNode,
    pub anchor_id: String,
    pub described_by: String,
    pub is_open: bool,
    placement: Placement,
    alignment: Alignment,
    label: Option<String>,
    layer: ElementRef,
    hover: Hover,
    shown: bool,
    held: CopyValue<Option<Element>>,
}

impl HoverCardHandle {
    pub fn show(&self) {
        self.hover.set(true);
    }

    pub fn hide(&self) {
        self.hover.set(false);
    }

    pub fn render_hover_card(&self, children: Option<Element>, class: Option<&str>) -> Element {
        let mut held = self.held;
        if self.is_open {
            held.set(rendered(children));
        }
        let Some(body) = held.cloned().filter(|_| self.shown) else { return VNode::empty() };
        let (hover, interaction) = (self.hover, self.interaction_ref);
        let style = styled(surface_style(&self.anchor_id, self.placement, self.alignment, None, None, 6.0), None);
        rsx! {
            div {
                onmounted: self.layer.mount(),
                "popover": "manual",
                id: "{self.described_by}",
                "inert": (!self.is_open).then_some(""),
                role: if self.label.is_none() { "group" } else { "dialog" },
                "aria-label": self.label.clone(),
                class: classes!("popover-surface p-3", class),
                onpointerover: move |_| hover.card_over(),
                onpointerout: move |event: PointerEvent| hover.card_out(event.native(), interaction.get()),
                ..style,
                {body}
            }
        }
    }
}

pub fn use_hover_card(options: HoverCardOptions) -> HoverCardHandle {
    let id = use_id().to_string();
    let anchor_name = use_anchor_name();
    let (open, mut hover) = use_hover(HoverOptions {
        delay: options.delay,
        hide_delay: options.hide_delay,
        is_open: options.is_open,
        is_enabled: options.is_enabled,
        on_open_change: options.on_open_change,
        on_show: options.on_show,
        on_hide: options.on_hide,
        opens_on_focus: |_| true,
        closes_on_press: false,
    });
    let (position_ref, interaction_ref, reference) = use_held_pair(&anchor_name, hover);
    let dismiss = use_callback(move |()| hover.set(false));
    let dismissable = options.is_open.is_none() || options.on_open_change.is_some();
    let layer = use_layer(open, dismissable.then_some(dismiss), Some(interaction_ref.node().into()));
    hover.card.set(Some(layer));
    use_described_by(interaction_ref.node(), &id, open);
    HoverCardHandle {
        reference,
        position_ref,
        interaction_ref,
        anchor_id: anchor_name,
        described_by: id,
        is_open: open,
        placement: options.placement,
        alignment: options.alignment,
        label: options.label,
        layer,
        hover,
        shown: use_presence(open),
        held: use_hook(|| CopyValue::new(None)),
    }
}

#[component]
pub fn HoverCard(
    content: Option<Element>,
    #[props(default = Placement::Above)] placement: Placement,
    #[props(default = Alignment::Center)] alignment: Alignment,
    #[props(default = 300)] delay: i64,
    #[props(default = 200)] hide_delay: i64,
    is_open: Option<bool>,
    #[props(default = true)] is_enabled: bool,
    on_open_change: Option<EventHandler<bool>>,
    label: Option<String>,
    class: Option<String>,
    children: Element,
) -> Element {
    let card =
        use_hover_card(HoverCardOptions { placement, alignment, delay, hide_delay, is_open, is_enabled, on_open_change, label, on_show: None, on_hide: None });
    rsx! {
        TriggerChild { interaction: card.interaction_ref, position: card.position_ref, {children} }
        {card.render_hover_card(content, class.as_deref())}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 설명_id_는_한_번만_붙고_제_것만_뗀다() {
        assert_eq!(described_with("", "a").as_deref(), Some("a"));
        assert_eq!(described_with("b  c", "a").as_deref(), Some("b c a"));
        assert_eq!(described_with("a b", "a"), None);
        assert_eq!(described_without("a b", "a").as_deref(), Some("b"));
        assert_eq!(described_without("a", "a"), None);
    }
}
