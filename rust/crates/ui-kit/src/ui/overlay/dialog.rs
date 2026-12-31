use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{HtmlDialogElement, HtmlElement};

use super::{focus_quietly, focused, has_attribute, put};
use crate::icons::X;
use crate::ui::button::{Button, ButtonSize, ButtonVariant, IconButton};
use crate::ui::hooks::{emit, merged, use_held, use_latest, use_presence};
use crate::ui::layer::Rule;
use crate::ui::layout::{Length, SpacingStep, attribute, px, rendered, styled};

jskit::string_enum! {
    pub enum DialogPurpose { Required = "required", Form = "form", Info = "info" }
    pub enum DrawerSide { Start = "start", End = "end" }
    pub enum AlertActionVariant { Primary = "primary", Destructive = "destructive" }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DialogPosition {
    pub top: Option<Length>,
    pub bottom: Option<Length>,
    pub start: Option<Length>,
    pub end: Option<Length>,
}

#[derive(Clone, PartialEq)]
struct DialogTitle(String);

#[derive(Clone, Copy)]
struct ModalScope {
    cancel: EventHandler<()>,
}

fn outside_box(element: &HtmlElement, (x, y): (f64, f64)) -> bool {
    let rect = element.rect();
    x < rect.left || x > rect.right || y < rect.top || y > rect.bottom
}

fn has_dismissable_layer() -> bool {
    document().query_selector(":popover-open:not([data-passive-layer])").is_ok_and(|found| found.is_some())
}

pub(crate) fn soon(f: impl FnOnce() + 'static) {
    let _ = Closure::once_into_js(f).dyn_into().map(|f| window().queue_microtask(&f));
}

#[derive(Clone, Copy)]
struct ModalOptions {
    on_open_change: Option<EventHandler<bool>>,
    purpose: DialogPurpose,
    focus_title: bool,
}

fn use_modal(dialog: ElementRef, open: bool, options: ModalOptions) -> EventHandler<MouseEvent> {
    let latest = use_latest(options);
    let mut pressed_backdrop = use_hook(|| CopyValue::new(false));
    let outer = use_hook(try_consume_context::<ModalScope>);
    let cancel = use_callback(move |()| {
        let options = latest.cloned();
        if options.purpose != DialogPurpose::Required {
            emit(options.on_open_change, false);
        }
        if let Some(outer) = outer {
            outer.cancel.call(());
        }
    });
    use_context_provider(|| ModalScope { cancel });

    use_layout(open, move || {
        let node: HtmlDialogElement = dialog.get().filter(|_| open)?.dyn_into().ok()?;
        let previous = focused();
        if !node.open() {
            let _ = node.show_modal();
        }
        let target = node
            .query_html("[data-autofocus]")
            .or_else(|| node.query_html("[autofocus]"))
            .or_else(|| latest.peek().focus_title.then(|| node.query_html("[data-dialog-title]")).flatten());
        if let Some(target) = target {
            focus_quietly(&target);
        }
        let press = listen(&window(), "pointerdown", ListenerOptions { capture: true, passive: None }, {
            let node = node.clone();
            move |event| {
                let mut pressed = pressed_backdrop;
                let on_node = event.target().is_some_and(|target| target == ****node);
                let outside = event.dyn_ref::<web_sys::MouseEvent>().is_some_and(|event| outside_box(&node, client_point(event)));
                pressed.set(on_node && outside && !has_dismissable_layer());
            }
        });
        let cancelled = listen(&node, "cancel", ListenerOptions::default(), move |event| {
            event.prevent_default();
            cancel.call(());
        });
        Some(move || {
            press.detach();
            cancelled.detach();
            for inner in node.query_all_html("dialog[open]").into_iter().rev() {
                if let Ok(inner) = inner.dyn_into::<HtmlDialogElement>() {
                    inner.close();
                }
            }
            if node.open() {
                node.close();
            }
            soon(move || {
                if let Some(previous) = previous.filter(|previous| previous.is_connected() && focused().is_none()) {
                    focus_quietly(&previous);
                }
            });
        })
    });

    use_callback(move |event: MouseEvent| {
        let pressed = pressed_backdrop.replace(false);
        let Some(node) = dialog.get().filter(|_| pressed) else { return };
        let on_node = event.native().and_then(|event| event.target()).is_some_and(|target| target == ***node);
        if !on_node || !outside_box(&node, event.point()) {
            return;
        }
        let options = latest.cloned();
        if options.purpose == DialogPurpose::Info {
            emit(options.on_open_change, false);
        }
    })
}

fn css(length: &Option<Length>) -> String {
    length.as_ref().map_or_else(|| "auto".to_owned(), Length::css)
}

fn rule(name: &'static str, value: impl Into<String>) -> Rule {
    (name, Some(value.into()))
}

pub(crate) fn dialog_place(position: Option<&DialogPosition>) -> Vec<Rule> {
    let Some(position) = position else { return vec![rule("inset", "0"), rule("margin", "auto")] };
    let mut rules = if position.top.is_some() || position.bottom.is_some() {
        vec![rule("inset-block-start", css(&position.top)), rule("inset-block-end", css(&position.bottom)), rule("margin-block", "0")]
    } else {
        vec![rule("inset-block", "0"), rule("margin-block", "auto")]
    };
    rules.extend(if position.start.is_some() || position.end.is_some() {
        vec![rule("inset-inline-start", css(&position.start)), rule("inset-inline-end", css(&position.end)), rule("margin-inline", "0")]
    } else {
        vec![rule("inset-inline", "0"), rule("margin-inline", "auto")]
    });
    rules
}

fn fitted(width: &Length, gap: f64) -> String {
    match width {
        Length::Px(width) => format!("min({}, calc(100vw - {}))", px(*width), px(gap)),
        Length::Css(width) => width.clone(),
    }
}

pub(crate) fn dialog_style(position: Option<&DialogPosition>, width: &Length, max_height: &Length, padding: Option<SpacingStep>) -> Vec<Rule> {
    let mut rules = dialog_place(position);
    put(&mut rules, "width", fitted(width, 32.0));
    put(&mut rules, "max-width", "calc(100vw - 32px)");
    put(&mut rules, "max-height", max_height.css());
    if let Some(padding) = padding {
        put(&mut rules, "padding", px(padding.value() * 4.0));
    }
    rules
}

#[derive(Props, Clone, PartialEq)]
pub struct DialogProps {
    pub is_open: bool,
    pub on_open_change: Option<EventHandler<bool>>,
    #[props(default = DialogPurpose::Info)]
    pub purpose: DialogPurpose,
    #[props(default = Length::Px(400.0), into)]
    pub width: Length,
    #[props(default = Length::Css("75dvh".to_owned()), into)]
    pub max_height: Length,
    pub padding: Option<SpacingStep>,
    pub position: Option<DialogPosition>,
    pub class: Option<String>,
    pub style: Option<String>,
    pub aria_label: Option<String>,
    pub aria_labelledby: Option<String>,
    #[props(extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Option<Element>,
}

#[component]
pub fn Dialog(props: DialogProps) -> Element {
    if !use_presence(props.is_open) {
        return VNode::empty();
    }
    rsx! { OpenDialog { ..props } }
}

#[component]
fn OpenDialog(props: DialogProps) -> Element {
    let DialogProps { is_open, on_open_change, purpose, width, max_height, padding, position, class, style, aria_label, aria_labelledby, attributes, children } =
        props;
    let dialog = use_element();
    let title_id = use_id().to_string();
    let on_click = use_modal(dialog, is_open, ModalOptions { on_open_change, purpose, focus_title: true });
    let body = use_held(children, is_open);
    use_context_provider(|| DialogTitle(title_id.clone()));

    let mut own = Vec::new();
    let named = aria_label.is_some() || has_attribute(&attributes, "aria-label");
    if !has_attribute(&attributes, "aria-labelledby") {
        own.push(attribute("aria-labelledby", aria_labelledby.or((!named).then_some(title_id))));
    }
    if aria_label.is_some() {
        own.push(attribute("aria-label", aria_label));
    }
    let all = merged(merged(attributes, own), styled(dialog_style(position.as_ref(), &width, &max_height, padding), style.as_deref()));
    rsx! {
        dialog {
            onmounted: dialog.mount(),
            "inert": (!is_open).then_some(""),
            class: classes!("ui-modal fixed h-fit flex-col overflow-auto text-ink outline-none open:flex", class),
            onclick: on_click,
            ..all,
            {body}
        }
    }
}

#[component]
pub fn DialogHeader(
    title: Element,
    subtitle: Option<Element>,
    on_open_change: Option<EventHandler<bool>>,
    start_content: Option<Element>,
    end_content: Option<Element>,
    class: Option<String>,
) -> Element {
    let title_id = use_hook(try_consume_context::<DialogTitle>).map(|title| title.0);
    rsx! {
        div { class: classes!("flex min-w-0 items-center gap-2 pt-4 pb-1 ps-5 pe-3", class),
            {start_content}
            div { class: "flex min-w-0 flex-1 flex-col",
                h2 { id: title_id, tabindex: -1, "data-dialog-title": "", class: "truncate text-section font-semibold text-ink outline-none", {title} }
                if let Some(subtitle) = subtitle {
                    div { class: "truncate text-meta text-ink-secondary", {subtitle} }
                }
            }
            {end_content}
            if on_open_change.is_some() {
                IconButton { label: t!("Close"), size: ButtonSize::Sm, icon: rsx! { X { size: 16 } }, on_click: move |_| emit(on_open_change, false) }
            }
        }
    }
}

#[component]
pub fn AlertDialog(
    is_open: bool,
    on_open_change: Option<EventHandler<bool>>,
    title: String,
    description: Option<Element>,
    cancel_label: Option<String>,
    action_label: String,
    #[props(default = AlertActionVariant::Destructive)] action_variant: AlertActionVariant,
    on_action: EventHandler<()>,
    #[props(default = false)] is_action_loading: bool,
    #[props(default = Length::Px(400.0), into)] width: Length,
    class: Option<String>,
) -> Element {
    let title_id = use_id().to_string();
    let description_id = use_id().to_string();
    let destructive = action_variant == AlertActionVariant::Destructive;
    let description = rendered(description);
    rsx! {
        Dialog {
            is_open,
            purpose: DialogPurpose::Form,
            role: "alertdialog",
            width,
            aria_labelledby: title_id.clone(),
            "aria-describedby": description.is_some().then(|| description_id.clone()),
            on_open_change,
            class,
            div { class: "flex flex-col gap-2 p-5",
                h2 { id: "{title_id}", class: "text-section font-semibold text-ink", "{title}" }
                if let Some(description) = description {
                    div { id: "{description_id}", class: "text-body text-ink-secondary", {description} }
                }
                div { class: "mt-3 flex justify-end gap-2",
                    Button {
                        label: cancel_label.unwrap_or_else(|| t!("Cancel")),
                        "data-autofocus": destructive.then_some(""),
                        on_click: move |_| emit(on_open_change, false),
                    }
                    Button {
                        label: action_label,
                        variant: if destructive { ButtonVariant::Destructive } else { ButtonVariant::Primary },
                        is_loading: is_action_loading,
                        "data-autofocus": (!destructive).then_some(""),
                        on_click: move |_| on_action.call(()),
                    }
                }
            }
        }
    }
}

pub(crate) fn drawer_style(end: bool, width: &Length, padding: SpacingStep) -> Vec<Rule> {
    let mut rules = vec![
        rule("inset-block", "0"),
        rule("inset-inline-start", if end { "auto" } else { "0" }),
        rule("inset-inline-end", if end { "0" } else { "auto" }),
        rule("margin", "0"),
        rule("width", fitted(width, 56.0)),
        rule("max-width", "calc(100vw - 56px)"),
        rule("height", "100dvh"),
        rule("max-height", "none"),
        rule("padding", px(padding.value() * 4.0)),
    ];
    if end {
        rules.push(rule("--layer-shift-x", "28px"));
    }
    rules
}

#[derive(Props, Clone, PartialEq)]
pub struct DrawerProps {
    pub is_open: bool,
    pub on_open_change: Option<EventHandler<bool>>,
    #[props(default = DrawerSide::End)]
    pub side: DrawerSide,
    #[props(default = Length::Px(400.0), into)]
    pub width: Length,
    #[props(default = SpacingStep::S4, into)]
    pub padding: SpacingStep,
    pub label: String,
    #[props(default = DialogPurpose::Info)]
    pub purpose: DialogPurpose,
    pub class: Option<String>,
    pub children: Element,
}

#[component]
pub fn Drawer(props: DrawerProps) -> Element {
    if !use_presence(props.is_open) {
        return VNode::empty();
    }
    rsx! { OpenDrawer { ..props } }
}

#[component]
fn OpenDrawer(props: DrawerProps) -> Element {
    let DrawerProps { is_open, on_open_change, side, width, padding, label, purpose, class, children } = props;
    let dialog = use_element();
    let on_click = use_modal(dialog, is_open, ModalOptions { on_open_change, purpose, focus_title: false });
    let body = use_held(children, is_open);
    let end = side == DrawerSide::End;
    let style = styled(drawer_style(end, &width, padding), None);
    rsx! {
        dialog {
            onmounted: dialog.mount(),
            "inert": (!is_open).then_some(""),
            "aria-label": "{label}",
            class: classes!(
                "ui-drawer fixed flex-col overflow-auto border-edge bg-app text-ink shadow-modal outline-none open:flex",
                if end { "border-s-[0.5px]" } else { "border-e-[0.5px]" },
                class,
            ),
            onclick: on_click,
            ..style,
            {body}
        }
    }
}
