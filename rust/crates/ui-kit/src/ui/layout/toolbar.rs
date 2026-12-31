use ui_base::prelude::*;
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{EventTarget, HtmlElement, HtmlInputElement, HtmlSelectElement, HtmlTextAreaElement};

use super::node::is_renderable;
use super::{SpacingStep, is_rtl, space};

const TOOLBAR_ITEMS: &str = "button, input, select, textarea, a[href], [tabindex]";
const TOOLBAR_BOUNDARY: &str = "[role=\"toolbar\"], [popover]";

fn toolbar_items(root: &HtmlElement) -> Vec<HtmlElement> {
    root.query_all_html(TOOLBAR_ITEMS)
        .into_iter()
        .filter(|element| {
            let bounded = element.parent_element().and_then(|parent| parent.closest(TOOLBAR_BOUNDARY).ok().flatten());
            bounded.as_ref() == Some(root.as_ref())
                && !element.matches(":disabled").unwrap_or(false)
                && matches!(element.closest("[inert]"), Ok(None))
                && element.get_client_rects().length() > 0
        })
        .collect()
}

fn caret_keeps(target: &EventTarget, forward: bool) -> bool {
    if target.is_instance_of::<HtmlTextAreaElement>() || target.is_instance_of::<HtmlSelectElement>() {
        return true;
    }
    if target.dyn_ref::<HtmlElement>().is_some_and(HtmlElement::is_content_editable) {
        return true;
    }
    let Some(input) = target.dyn_ref::<HtmlInputElement>() else { return false };
    let kind = input.type_();
    if ["checkbox", "radio", "button", "submit", "reset", "range", "color", "file"].contains(&kind.as_str()) {
        return kind == "range";
    }
    let (Ok(Some(start)), Ok(Some(end))) = (input.selection_start(), input.selection_end()) else { return false };
    let edge = if forward { jskit::text::len(&input.value()) as u32 } else { 0 };
    !(start == edge && end == edge)
}

struct Watching {
    observer: web_sys::MutationObserver,
    _notify: Closure<dyn FnMut()>,
}

impl Drop for Watching {
    fn drop(&mut self) {
        self.observer.disconnect();
    }
}

fn watch(root: &HtmlElement, notify: impl FnMut() + 'static) -> Option<Watching> {
    let notify = Closure::<dyn FnMut()>::new(notify);
    let observer = web_sys::MutationObserver::new(notify.as_ref().unchecked_ref()).ok()?;
    let options = web_sys::MutationObserverInit::new();
    options.set_child_list(true);
    options.set_subtree(true);
    options.set_attributes(true);
    let filter: js_sys::Array = ["disabled", "hidden", "inert", "style", "class"].into_iter().map(JsValue::from_str).collect();
    options.set_attribute_filter(&filter);
    observer.observe_with_options(root, &options).ok()?;
    Some(Watching { observer, _notify: notify })
}

jskit::string_enum! {
    pub enum ToolbarSide { Top = "top", Bottom = "bottom", Start = "start", End = "end" }
    pub enum ToolbarSize { Sm = "sm", Md = "md", Lg = "lg" }
}

fn divider_class(side: ToolbarSide) -> &'static str {
    match side {
        ToolbarSide::Top => "border-t-[0.5px]",
        ToolbarSide::Bottom => "border-b-[0.5px]",
        ToolbarSide::Start => "border-s-[0.5px]",
        ToolbarSide::End => "border-e-[0.5px]",
    }
}

fn size_class(size: ToolbarSize) -> &'static str {
    match size {
        ToolbarSize::Sm => "min-h-8 py-0.5",
        ToolbarSize::Md => "min-h-10 py-1",
        ToolbarSize::Lg => "min-h-12 py-1.5",
    }
}

#[component]
pub fn Toolbar(
    label: String,
    start_content: Option<Element>,
    end_content: Option<Element>,
    #[props(default = ToolbarSize::Md)] size: ToolbarSize,
    #[props(default = SpacingStep::S1, into)] gap: SpacingStep,
    #[props(default)] dividers: Vec<ToolbarSide>,
    class: Option<String>,
    on_focus: Option<EventHandler<FocusEvent>>,
    on_key_down: Option<EventHandler<KeyboardEvent>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let root = use_element();
    let mut stop = use_hook(|| CopyValue::new(None::<HtmlElement>));
    let mut watching = use_hook(|| CopyValue::new(None::<Watching>));

    let mut sync = move |preferred: Option<HtmlElement>| {
        let Some(element) = root.get() else { return };
        let items = toolbar_items(&element);
        let Some(first) = items.first() else { return };
        let current =
            preferred.filter(|item| items.contains(item)).or_else(|| stop.peek().clone().filter(|item| items.contains(item))).unwrap_or_else(|| first.clone());
        for item in &items {
            item.set_tab_index(if *item == current { 0 } else { -1 });
        }
        stop.set(Some(current));
    };

    use_layout((), move || {
        sync(None);
        if let Some(element) = root.get() {
            watching.set(watch(&element, move || sync(None)));
        }
    });

    let focused = move |event: FocusEvent| {
        if let Some(on_focus) = on_focus {
            on_focus.call(event.clone());
        }
        let target = event.native().and_then(|event| event.target_html());
        if let Some(target) = target.filter(|target| root.get().as_ref() != Some(target)) {
            sync(Some(target));
        }
    };

    let pressed = move |event: KeyboardEvent| {
        if let Some(on_key_down) = on_key_down {
            on_key_down.call(event.clone());
        }
        let keys = event.modifiers();
        if event.is_prevented() || keys.alt() || keys.ctrl() || keys.meta() {
            return;
        }
        let target = event.native().and_then(|event| event.target_html());
        let (Some(element), Some(target)) = (root.get(), target) else { return };
        if target != element && target.closest(TOOLBAR_BOUNDARY).ok().flatten().as_ref() != Some(element.as_ref()) {
            return;
        }
        let rtl = is_rtl(&element);
        let key = event.key().to_string();
        let forward = key == if rtl { "ArrowLeft" } else { "ArrowRight" };
        let backward = key == if rtl { "ArrowRight" } else { "ArrowLeft" };
        let (home, end) = (key == "Home", key == "End");
        if !(forward || backward || home || end) || caret_keeps(&target, forward || end) {
            return;
        }
        let items = toolbar_items(&element);
        if items.is_empty() {
            return;
        }
        let count = items.len() as i64;
        let at = items.iter().position(|item| *item == target).map_or(-1, |at| at as i64);
        let next = if home {
            0
        } else if end {
            count - 1
        } else {
            (at + if forward { 1 } else { -1 } + count) % count
        };
        let Some(next) = usize::try_from(next).ok().and_then(|next| items.get(next)) else { return };
        event.prevent_default();
        sync(Some(next.clone()));
        let _ = next.focus();
    };

    let has_start = start_content.is_some() || is_renderable(&children);
    rsx! {
        div {
            onmounted: root.mount(),
            role: "toolbar",
            "aria-label": label,
            "aria-orientation": "horizontal",
            onfocusin: focused,
            onkeydown: pressed,
            class: classes!(
                "flex min-w-0 items-center px-2",
                space::gap(gap),
                size_class(size),
                (!dividers.is_empty()).then_some("border-edge"),
                dividers.iter().copied().map(divider_class).collect::<Vec<_>>().join(" "),
                class,
            ),
            ..attributes,
            if has_start {
                div { class: classes!("flex min-w-0 flex-1 items-center", space::gap(gap)),
                    {start_content}
                    {children}
                }
            }
            if let Some(end_content) = end_content {
                div { class: classes!("flex flex-none items-center", space::gap(gap), (!has_start).then_some("ms-auto")), {end_content} }
            }
        }
    }
}
