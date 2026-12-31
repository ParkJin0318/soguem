use dioxus::core::{DynamicNode, Template, TemplateNode, VPlaceholder};
use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{FocusOptions, HtmlElement};

use crate::kit::{Button, ButtonVariant, Size};
use crate::ui::RiseScope;
use crate::ui::hooks::{emit, use_latest};
use crate::ui::layout::{is_renderable, rendered, use_provided};
use crate::ui::soon;

#[derive(Clone, PartialEq)]
struct Shown {
    open: bool,
    returns: bool,
    back_label: String,
    back_key: bool,
}

#[derive(Clone, Copy)]
struct ShownContext(Signal<Shown>);

#[derive(Clone, Copy)]
struct Stack {
    shown: Signal<Shown>,
    back: CopyValue<Option<EventHandler<()>>>,
    left: CopyValue<Option<HtmlElement>>,
    detail: ElementRef,
}

#[derive(Clone, Copy)]
struct StackParts {
    back: CopyValue<Option<EventHandler<()>>>,
    left: CopyValue<Option<HtmlElement>>,
    detail: ElementRef,
}

fn use_stack() -> Option<Stack> {
    use_hook(|| {
        let ShownContext(shown) = try_consume_context()?;
        let StackParts { back, left, detail } = try_consume_context()?;
        Some(Stack { shown, back, left, detail })
    })
}

fn focus_still(node: &HtmlElement) {
    let options = FocusOptions::new();
    options.set_prevent_scroll(true);
    let _ = node.focus_with_options(&options);
}

fn flag(on: bool) -> Option<&'static str> {
    on.then_some("")
}

const ONE_NODE: Template = Template { roots: &[TemplateNode::Dynamic { id: 0 }], node_paths: &[&[0]], attr_paths: &[] };

fn parted(children: Element) -> (Element, Vec<VNode>) {
    let node = match children {
        Ok(node) if node.template.roots.len() > 2 => node,
        children => return (children, Vec::new()),
    };
    let mut nodes = node.dynamic_nodes.to_vec();
    let mut beside = Vec::new();
    for root in &node.template.roots[2..] {
        let TemplateNode::Dynamic { id } = root else {
            debug_assert!(false, "ListDetail 의 셋째 자식부터는 컴포넌트나 식으로 넘긴다");
            continue;
        };
        let taken = std::mem::replace(&mut nodes[*id], DynamicNode::Placeholder(VPlaceholder::default()));
        beside.push(VNode::new(None, ONE_NODE, Box::new([taken]), Box::new([])));
    }
    (Ok(VNode::new(node.key.clone(), node.template, nodes.into_boxed_slice(), node.dynamic_attrs.clone())), beside)
}

#[component]
pub fn ListDetail(
    open: bool,
    on_back: Option<EventHandler<()>>,
    back_label: Option<String>,
    #[props(default = true)] back_key: bool,
    class: Option<String>,
    rest: Option<Element>,
    children: Element,
) -> Element {
    let root = use_element();
    let back = use_latest(on_back);
    let left = use_hook(|| CopyValue::new(None::<HtmlElement>));
    let detail = use_element();
    let settled = use_hook(|| CopyValue::new(false));
    let shown = Shown { open, returns: on_back.is_some(), back_label: back_label.unwrap_or_else(|| t!("List")), back_key };
    use_provided(shown, ShownContext);
    use_context_provider(|| StackParts { back, left, detail });

    use_layout(open, move || {
        let mut settled = settled;
        if !settled.cloned() {
            settled.set(true);
            return;
        }
        soon(ScopeHandle::current().once(move || {
            let outside = active_element()
                .is_some_and(|active| document().body().is_none_or(|body| body != active) && !root.get().is_some_and(|root| root.contains(Some(&active))));
            if outside {
                return;
            }
            let target = if open { detail.get() } else { left.cloned().filter(|left| left.is_connected()) };
            if let Some(target) = target {
                focus_still(&target);
            }
        }));
    });

    let onkeydown = move |event: KeyboardEvent| {
        if !back_key || !open || on_back.is_none() || event.is_prevented() {
            return;
        }
        let modifiers = event.modifiers();
        if event.code() != Code::BracketLeft || !modifiers.meta() || modifiers.shift() || modifiers.alt() || modifiers.ctrl() {
            return;
        }
        event.prevent_default();
        emit(on_back, ());
    };
    let (columns, beside) = parted(children);
    rsx! {
        div { class: classes!("list-detail", class), "data-open": flag(open), onmounted: root.mount(), onkeydown, {columns} }
        {beside.into_iter().map(Ok::<_, RenderError>)}
        {rest}
    }
}

fn use_turns(open: bool, on: Option<String>) -> i64 {
    let mut held = use_hook(|| CopyValue::new((open, on.clone(), 0)));
    let (was_open, was_on, turn) = held.cloned();
    if was_open == open && was_on == on {
        return turn;
    }
    let turn = if was_open && open { turn + 1 } else { 0 };
    held.set((open, on, turn));
    turn
}

fn use_returned(shown: bool) -> bool {
    let mut held = use_hook(|| CopyValue::new((shown, false)));
    if held.cloned().0 != shown {
        held.set((shown, shown));
    }
    held.cloned().1
}

#[component]
pub fn ListColumn(
    label: Option<String>,
    class: Option<String>,
    on_focus: Option<EventHandler<FocusEvent>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let stack = use_stack();
    let open = stack.is_some_and(|stack| (stack.shown)().open);
    let back = use_returned(!open);
    let class = classes!("list-column", class);
    let Some(stack) = stack else {
        return rsx! {
            div { class, onfocusin: move |event| emit(on_focus, event), ..attributes, RiseScope { {children} } }
        };
    };
    let remember = move |event: FocusEvent| {
        let mut left = stack.left;
        left.set(event.native_target().map(JsCast::unchecked_into));
        emit(on_focus, event);
    };
    rsx! {
        div {
            role: "region",
            "aria-label": label.unwrap_or_else(|| t!("List")),
            class,
            "data-shown": "{!open}",
            "data-back": flag(back),
            "inert": flag(open),
            onfocusin: remember,
            ..attributes,
            RiseScope { {children} }
        }
    }
}

#[component]
pub fn DetailColumn(
    bar: Option<Element>,
    #[props(into)] swap: Option<String>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let stack = use_stack();
    let open = stack.is_none_or(|stack| (stack.shown)().open);
    let turn = use_turns(open, swap);
    let class = classes!("detail-column", class);
    let scope = rsx! { RiseScope { on: "{open}:{turn}", {children} } };
    let Some(stack) = stack else {
        return rsx! { div { class, ..attributes, {scope} } };
    };
    let swapped = match turn {
        0 => None,
        turn if turn % 2 == 1 => Some("once"),
        _ => Some("again"),
    };
    rsx! {
        div {
            onmounted: stack.detail.mount(),
            tabindex: -1,
            class,
            "data-shown": "{open}",
            "data-swap": swapped,
            "inert": flag(!open),
            ..attributes,
            if let Some(bar) = bar { {bar} } else { DetailBar {} }
            {scope}
        }
    }
}

#[component]
pub fn DetailBar(actions: Option<Element>, children: Element) -> Element {
    let stack = use_stack();
    if !stack.is_some_and(|stack| (stack.shown)().returns) {
        return rsx! {};
    }
    rsx! {
        div { class: "detail-bar",
            BackButton {}
            if is_renderable(&children) {
                div { class: "detail-bar-trail", {children} }
            }
            if let Some(actions) = rendered(actions) {
                div { class: "detail-bar-actions", {actions} }
            }
        }
    }
}

#[component]
pub fn BackButton(class: Option<String>) -> Element {
    let Some(stack) = use_stack() else { return rsx! {} };
    let Shown { returns, back_label, back_key, .. } = (stack.shown)();
    if !returns {
        return rsx! {};
    }
    rsx! {
        Button {
            variant: ButtonVariant::Ghost,
            size: Size::Sm,
            class: classes!("back-button", class),
            aria_label: t!("Back to {backLabel}", backLabel = back_label.clone()),
            title: if back_key { t!("Back to the list. (⌘[)") } else { t!("Back to the list.") },
            on_click: move |_| emit(stack.back.cloned(), ()),
            ui_base::icons::ArrowLeft { size: 16 }
            "{back_label}"
        }
    }
}
