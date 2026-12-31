use ui_base::prelude::*;
use web_sys::HtmlElement;

use super::trigger::{HeldNode, add_anchor_name, mounted_html, use_held_node};
use super::{focus_inside, surface_style, use_open, use_surface};
use crate::ui::hooks::{emit, use_held, use_latest, use_presence};
use crate::ui::layer::{Alignment, AnchorRef, Placement, use_anchor_name, use_node_ref};
use crate::ui::layout::{Length, SpacingStep, attribute, styled};
use crate::ui::motion::RiseScope;

jskit::string_enum! {
    pub enum PopoverRole { Dialog = "dialog", None = "none" }
}

fn dialog_role(role: PopoverRole) -> Option<&'static str> {
    (role == PopoverRole::Dialog).then_some("dialog")
}

#[derive(Clone, PartialEq)]
pub struct PopoverTriggerRenderProps {
    pub reference: EventHandler<MountedEvent>,
    pub on_click: EventHandler<MouseEvent>,
    pub toggle: EventHandler<()>,
    pub aria_haspopup: &'static str,
    pub aria_expanded: bool,
    pub aria_controls: String,
}

impl PopoverTriggerRenderProps {
    pub fn attributes(&self) -> Vec<Attribute> {
        vec![
            attribute("aria-controls", self.aria_controls.clone()),
            attribute("aria-expanded", self.aria_expanded.to_string()),
            attribute("aria-haspopup", self.aria_haspopup.to_owned()),
            onclick(self.on_click),
            onmounted(self.reference),
        ]
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PopoverRenderOptions {
    pub placement: Option<Placement>,
    pub alignment: Option<Alignment>,
    pub class: Option<String>,
    pub width: Option<Length>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PopoverOptions {
    pub on_show: Option<EventHandler<()>>,
    pub on_hide: Option<EventHandler<()>>,
    pub has_light_dismiss: bool,
    pub has_auto_focus: bool,
    pub has_close_button: bool,
    pub close_button_label: Option<String>,
    pub dialog_label: Option<String>,
    pub role: PopoverRole,
    pub padding: Option<SpacingStep>,
}

impl Default for PopoverOptions {
    fn default() -> Self {
        PopoverOptions {
            on_show: None,
            on_hide: None,
            has_light_dismiss: true,
            has_auto_focus: true,
            has_close_button: true,
            close_button_label: None,
            dialog_label: None,
            role: PopoverRole::Dialog,
            padding: None,
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub struct PopoverControl {
    open: Signal<bool>,
    skip_focus: CopyValue<bool>,
    trigger: HeldNode,
}

impl PopoverControl {
    fn set(mut self, next: bool) {
        if *self.open.peek() != next {
            self.open.set(next);
        }
    }

    pub fn is_open(&self) -> bool {
        *self.open.peek()
    }

    pub fn show(&self) {
        self.show_with(false);
    }

    pub fn show_with(&self, skip_auto_focus: bool) {
        let mut skip = self.skip_focus;
        skip.set(skip_auto_focus);
        self.set(true);
    }

    pub fn hide(&self) {
        self.set(false);
    }

    pub fn toggle(&self) {
        self.set(!self.is_open());
    }

    pub fn set_trigger(&self, node: Option<HtmlElement>) {
        self.trigger.set(node);
    }

    pub fn trigger_ref(&self) -> EventHandler<MountedEvent> {
        self.trigger.mount()
    }
}

#[derive(Clone, PartialEq)]
pub struct PopoverHandle {
    pub control: PopoverControl,
    pub is_open: bool,
    pub content_ref: ElementRef,
    pub id: String,
    pub anchor_id: String,
    options: PopoverOptions,
    shown: bool,
    hide: EventHandler<MouseEvent>,
    held: CopyValue<Option<(Element, PopoverRenderOptions)>>,
}

impl PopoverHandle {
    pub fn trigger_attributes(&self) -> Vec<Attribute> {
        let kind = if self.options.role == PopoverRole::Dialog { "dialog" } else { "true" };
        vec![attribute("aria-controls", self.id.clone()), attribute("aria-expanded", self.is_open.to_string()), attribute("aria-haspopup", kind.to_owned())]
    }

    pub fn render(&self, children: Element, render_options: PopoverRenderOptions) -> Element {
        let mut held = self.held;
        if self.is_open {
            held.set(Some((children, render_options)));
        }
        let Some((body, look)) = held.cloned().filter(|_| self.shown) else { return VNode::empty() };
        let role = dialog_role(self.options.role);
        let style = styled(
            surface_style(
                &self.anchor_id,
                look.placement.unwrap_or(Placement::Below),
                look.alignment.unwrap_or(Alignment::Start),
                look.width.as_ref(),
                self.options.padding,
                4.0,
            ),
            None,
        );
        let close = self.options.close_button_label.clone().unwrap_or_else(|| t!("Close"));
        rsx! {
            div {
                onmounted: self.content_ref.mount(),
                "popover": "manual",
                id: "{self.id}",
                "inert": (!self.is_open).then_some(""),
                role,
                "aria-label": role.and(self.options.dialog_label.clone()),
                class: classes!("popover-surface", look.class),
                ..style,
                RiseScope { off: true, {body} }
                if self.options.has_close_button && role.is_some() {
                    button { r#type: "button", "data-fallback-close": "", class: "sr-only", onclick: self.hide, "{close}" }
                }
            }
        }
    }
}

pub fn use_popover(options: PopoverOptions) -> PopoverHandle {
    let open = use_signal(|| false);
    let is_open = open();
    let anchor_id = use_anchor_name();
    let id = use_id().to_string();
    let skip_focus = use_hook(|| CopyValue::new(false));
    let trigger = use_held_node({
        let anchor_id = anchor_id.clone();
        move |node| Box::new(add_anchor_name(node, &anchor_id))
    });
    let control = PopoverControl { open, skip_focus, trigger };

    let dismiss = use_callback(move |()| control.hide());
    let hide = use_callback(move |_: MouseEvent| control.hide());
    let has_auto_focus = options.has_auto_focus;
    let content_ref = use_surface(is_open, options.has_light_dismiss.then_some(dismiss), Some(trigger.node().into()), move |node| {
        if has_auto_focus && !skip_focus.cloned() {
            focus_inside(node);
        }
    });
    let shown = use_presence(is_open);
    let callbacks = use_latest((options.on_show, options.on_hide));
    let mut was = use_hook(|| CopyValue::new(false));
    use_layout(is_open, move || {
        if was.replace(is_open) != is_open {
            let (on_show, on_hide) = callbacks.cloned();
            emit(if is_open { on_show } else { on_hide }, ());
        }
    });
    let held = use_hook(|| CopyValue::new(None));
    PopoverHandle { control, is_open, content_ref, id, anchor_id, options, shown, hide, held }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Anchor,
    Render,
    Element,
}

#[component]
pub fn Popover(
    content: Element,
    children: Option<Element>,
    render_trigger: Option<Callback<PopoverTriggerRenderProps, Element>>,
    anchor_ref: Option<AnchorRef>,
    #[props(default = Placement::Below)] placement: Placement,
    #[props(default = Alignment::Start)] alignment: Alignment,
    is_open: Option<bool>,
    on_open_change: Option<EventHandler<bool>>,
    width: Option<Length>,
    #[props(default = SpacingStep::S3, into)] padding: SpacingStep,
    label: Option<String>,
    #[props(default = PopoverRole::Dialog)] role: PopoverRole,
    #[props(default = true)] has_auto_focus: bool,
    #[props(default = true)] has_light_dismiss: bool,
    #[props(default = true)] has_close_button: bool,
    close_button_label: Option<String>,
    class: Option<String>,
) -> Element {
    let (open, state) = use_open(is_open, on_open_change);
    let anchor_name = use_anchor_name();
    let id = use_id().to_string();
    let anchor = use_node_ref();
    let wrapper = use_element();
    let mode = match (&render_trigger, &anchor_ref, &children) {
        (Some(_), ..) => Mode::Render,
        (None, Some(_), None) => Mode::Anchor,
        _ => Mode::Element,
    };

    let detach = use_hook(|| CopyValue::new(None::<Cleanup>));
    let render_ref = use_callback({
        let name = anchor_name.clone();
        move |event: MountedEvent| {
            let Some(node) = mounted_html(&event) else { return };
            let mut detach = detach;
            let last = detach.write().take();
            if let Some(last) = last {
                last();
            }
            anchor.set(Some(node.clone()));
            detach.set(Some(Box::new(add_anchor_name(&node, &name))));
        }
    });

    use_layout((mode, anchor_ref), {
        let name = anchor_name.clone();
        move || {
            let node = anchor_ref.filter(|_| mode == Mode::Anchor)?.get()?;
            anchor.set(Some(node.clone()));
            let detach = add_anchor_name(&node, &name);
            Some(move || {
                detach();
                anchor.set(None);
            })
        }
    });

    use_layout(mode, {
        let name = anchor_name.clone();
        move || {
            let button = wrapper.get().filter(|_| mode == Mode::Element)?.query_html("button, [role=\"button\"]")?;
            anchor.set(Some(button.clone()));
            let detach = add_anchor_name(&button, &name);
            let click = listen(&button, "click", ListenerOptions::default(), move |_| state.toggle());
            let _ = button.set_attribute("aria-haspopup", "dialog");
            Some(move || {
                detach();
                click.detach();
                for name in ["aria-haspopup", "aria-expanded", "aria-controls"] {
                    let _ = button.remove_attribute(name);
                }
                anchor.set(None);
            })
        }
    });
    use_layout((mode, open), {
        let id = id.clone();
        move || {
            let Some(button) = anchor.get().filter(|_| mode == Mode::Element) else { return };
            let _ = button.set_attribute("aria-expanded", if open { "true" } else { "false" });
            let _ = if open { button.set_attribute("aria-controls", &id) } else { button.remove_attribute("aria-controls") };
        }
    });

    let dismiss = use_callback(move |()| state.set(false));
    let layer = use_surface(open, has_light_dismiss.then_some(dismiss), Some(anchor.into()), move |node| {
        if has_auto_focus {
            focus_inside(node);
        }
    });
    let shown = use_presence(open);
    let body = use_held(content, open);
    let toggle = use_callback(move |()| state.toggle());
    let on_click = use_callback(move |_: MouseEvent| state.toggle());

    let role = dialog_role(role);
    let style = styled(surface_style(&anchor_name, placement, alignment, width.as_ref(), Some(padding), 4.0), None);
    let trigger = match (mode, render_trigger) {
        (Mode::Anchor, _) => None,
        (_, Some(render)) => Some(render.call(PopoverTriggerRenderProps {
            reference: render_ref,
            on_click,
            toggle,
            aria_haspopup: "dialog",
            aria_expanded: open,
            aria_controls: id.clone(),
        })),
        _ => Some(rsx! { span { onmounted: wrapper.mount(), class: "contents", {children} } }),
    };
    rsx! {
        {trigger}
        if shown {
            div {
                onmounted: layer.mount(),
                "popover": "manual",
                id: "{id}",
                "inert": (!open).then_some(""),
                role,
                "aria-label": label,
                class: classes!("popover-surface", class),
                ..style,
                {body}
                if has_close_button && role.is_some() {
                    button {
                        r#type: "button",
                        "data-fallback-close": "",
                        class: "sr-only",
                        onclick: move |_| state.set(false),
                        {close_button_label.unwrap_or_else(|| t!("Close"))}
                    }
                }
            }
        }
    }
}
