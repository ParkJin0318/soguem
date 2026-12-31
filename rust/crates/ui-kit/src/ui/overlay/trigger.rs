use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dioxus::core::{DynamicNode, Template, TemplateAttribute, TemplateNode, VNode, use_drop};
use dioxus::web::WebEventExt;
use ui_base::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::HtmlElement;

use crate::ui::hooks::merged;
use crate::ui::layer::{NodeRef, use_node_ref};
use crate::ui::layout::is_text;

fn names_in(list: &str) -> Vec<String> {
    list.split(',').map(str::trim).filter(|part| !part.is_empty() && *part != "none").map(str::to_owned).collect()
}

pub(crate) fn with_name(list: &str, name: &str) -> Option<String> {
    let mut names = names_in(list);
    if names.iter().any(|own| own == name) {
        return None;
    }
    names.push(name.to_owned());
    Some(names.join(", "))
}

pub(crate) fn without_name(list: &str, name: &str) -> Option<String> {
    let rest: Vec<String> = names_in(list).into_iter().filter(|own| own != name).collect();
    (!rest.is_empty()).then(|| rest.join(", "))
}

fn anchor_names(node: &HtmlElement) -> String {
    node.style().get_property_value("anchor-name").unwrap_or_default()
}

pub(crate) fn add_anchor_name(node: &HtmlElement, name: &str) -> impl FnOnce() + 'static + use<> {
    if let Some(names) = with_name(&anchor_names(node), name) {
        node.set_style("anchor-name", &names);
    }
    let (node, name) = (node.clone(), name.to_owned());
    move || match without_name(&anchor_names(&node), &name) {
        Some(rest) => node.set_style("anchor-name", &rest),
        None => node.remove_style("anchor-name"),
    }
}

pub(crate) fn mounted_html(event: &MountedEvent) -> Option<HtmlElement> {
    event.data().try_as_web_event()?.dyn_into().ok()
}

type Attach = Rc<dyn Fn(&HtmlElement) -> Cleanup>;

#[derive(Clone, Copy, PartialEq)]
pub struct HeldNode {
    node: NodeRef,
    attach: CopyValue<Attach>,
    detach: CopyValue<Option<Cleanup>>,
    mount: EventHandler<MountedEvent>,
}

impl HeldNode {
    pub fn get(&self) -> Option<HtmlElement> {
        self.node.get()
    }

    pub fn node(&self) -> NodeRef {
        self.node
    }

    pub fn mount(&self) -> EventHandler<MountedEvent> {
        self.mount
    }

    pub fn set(&self, next: Option<HtmlElement>) {
        hold(self.node, self.attach, self.detach, next);
    }

    pub fn release(&self, node: &HtmlElement) {
        if self.node.get().as_ref() == Some(node) {
            self.set(None);
        }
    }
}

fn hold(node: NodeRef, attach: CopyValue<Attach>, mut detach: CopyValue<Option<Cleanup>>, next: Option<HtmlElement>) {
    if node.get() == next {
        return;
    }
    let last = detach.write().take();
    if let Some(last) = last {
        last();
    }
    node.set(next.clone());
    if let Some(next) = next {
        let attach = attach.peek().clone();
        detach.set(Some(attach(&next)));
    }
}

pub(crate) fn use_held_node(attach: impl Fn(&HtmlElement) -> Cleanup + 'static) -> HeldNode {
    let node = use_node_ref();
    let held = use_hook(|| {
        let attach = CopyValue::new(Rc::new(attach) as Attach);
        let detach = CopyValue::new(None);
        let mount = EventHandler::new(move |event: MountedEvent| hold(node, attach, detach, mounted_html(&event)));
        HeldNode { node, attach, detach, mount }
    });
    use_drop(move || held.set(None));
    held
}

fn sole(node: &VNode) -> VNode {
    let mut node = node.clone();
    loop {
        let [TemplateNode::Dynamic { id }] = node.template.roots else { return node };
        let DynamicNode::Fragment(nodes) = &node.dynamic_nodes[*id] else { return node };
        let [only] = nodes.as_slice() else { return node };
        let only = only.clone();
        node = only;
    }
}

fn same_slot(slot: &TemplateAttribute) -> TemplateAttribute {
    match *slot {
        TemplateAttribute::Static { name, value, namespace } => TemplateAttribute::Static { name, value, namespace },
        TemplateAttribute::Dynamic { id } => TemplateAttribute::Dynamic { id },
    }
}

fn with_slot(template: Template) -> Option<Template> {
    thread_local! {
        static TEMPLATES: RefCell<HashMap<(usize, usize), Template>> = RefCell::new(HashMap::new());
    }
    let [TemplateNode::Element { tag, namespace, attrs, children }] = template.roots else { return None };
    let key = (template.roots.as_ptr() as usize, template.attr_paths.as_ptr() as usize);
    Some(TEMPLATES.with_borrow_mut(|templates| {
        *templates.entry(key).or_insert_with(|| {
            let mut slots: Vec<TemplateAttribute> = attrs.iter().map(same_slot).collect();
            slots.push(TemplateAttribute::Dynamic { id: template.attr_paths.len() });
            let mut paths = template.attr_paths.to_vec();
            paths.push(&[0]);
            Template {
                roots: Box::leak(Box::new([TemplateNode::Element { tag, namespace: *namespace, attrs: Box::leak(slots.into_boxed_slice()), children }])),
                node_paths: template.node_paths,
                attr_paths: Box::leak(paths.into_boxed_slice()),
            }
        })
    }))
}

pub fn element_with(child: &Element, attributes: Vec<Attribute>) -> Option<Element> {
    let node = sole(child.as_ref().ok()?);
    if !matches!(node.template.roots, [TemplateNode::Element { .. }]) {
        return None;
    }
    let mut slots: Vec<Box<[Attribute]>> = node.dynamic_attrs.to_vec();
    let mut rest = Vec::new();
    for attribute in attributes {
        let own = slots
            .iter_mut()
            .zip(node.template.attr_paths)
            .find(|(slot, path)| **path == [0] && slot.iter().any(|own| own.name == attribute.name && own.namespace == attribute.namespace));
        match own {
            Some((slot, _)) => *slot = merged(std::mem::take(slot).into_vec(), [attribute]).into_boxed_slice(),
            None => rest.push(attribute),
        }
    }
    let template = with_slot(node.template)?;
    slots.push(merged(Vec::new(), rest).into_boxed_slice());
    Some(Ok(VNode::new(node.key.clone(), template, node.dynamic_nodes.clone(), slots.into_boxed_slice())))
}

pub(crate) fn use_trigger_child(children: Element, interaction: HeldNode, position: HeldNode) -> Element {
    let wrapper = use_element();
    let own = use_hook(|| {
        EventHandler::new(move |event: MountedEvent| {
            let node = mounted_html(&event);
            interaction.set(node.clone());
            position.set(node);
        })
    });
    let direct = element_with(&children, vec![onmounted(own)]);
    let is_direct = direct.is_some();
    use_layout(is_direct, move || {
        let node = wrapper.get().filter(|_| !is_direct)?;
        let first = node.first_element_child().and_then(|first| first.dyn_into::<HtmlElement>().ok());
        position.set(Some(first.unwrap_or_else(|| node.clone())));
        interaction.set(Some(node));
        Some(move || {
            interaction.set(None);
            position.set(None);
        })
    });
    if let Some(direct) = direct {
        return direct;
    }
    let text = is_text(&children);
    rsx! {
        span { onmounted: wrapper.mount(), class: "contents",
            if text {
                span { tabindex: 0, {children} }
            } else {
                {children}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[component]
    fn Mark() -> Element {
        rsx! { i {} }
    }

    fn mark() -> Attribute {
        Attribute { name: "data-mark", value: dioxus::core::AttributeValue::Text("1".to_owned()), namespace: None, volatile: false }
    }

    #[test]
    fn 닻_이름은_있던_이름_뒤에_붙고_제_것만_뗀다() {
        assert_eq!(with_name("", "--a").as_deref(), Some("--a"));
        assert_eq!(with_name("none", "--a").as_deref(), Some("--a"));
        assert_eq!(with_name("--b", "--a").as_deref(), Some("--b, --a"));
        assert_eq!(with_name("--b, --a", "--a"), None);
        assert_eq!(without_name("--b, --a", "--a").as_deref(), Some("--b"));
        assert_eq!(without_name("--a", "--a"), None);
    }

    #[test]
    fn 요소_하나에만_속성을_덧댄다() {
        let name = "값";
        let made = element_with(&rsx! { b { class: "x", title: "{name}", "글" } }, vec![mark()]).unwrap().unwrap();
        assert_eq!(made.template.attr_paths.last(), Some(&&[0u8][..]));
        assert_eq!(made.dynamic_attrs.last().unwrap()[0].name, "data-mark");
        let inner = rsx! { b {} };
        assert!(element_with(&rsx! { {inner} }, vec![mark()]).is_some());
        assert!(element_with(&rsx! { "글" }, vec![mark()]).is_none());
        assert!(element_with(&rsx! { Mark {} }, vec![mark()]).is_none());
        assert!(element_with(&rsx! { b {} b {} }, vec![mark()]).is_none());
    }

    #[test]
    fn 덧댄_틀은_다시_그려도_같다() {
        let draw = |title: &str| element_with(&rsx! { b { title: "{title}" } }, vec![mark()]).unwrap().unwrap();
        assert!(draw("하나").template == draw("둘").template);
    }

    #[test]
    fn 이미_있는_속성은_그_자리에서_바뀐다() {
        let old = "0";
        let made = element_with(&rsx! { b { "data-mark": "{old}" } }, vec![mark()]).unwrap().unwrap();
        assert_eq!(made.dynamic_attrs[0][0].value, dioxus::core::AttributeValue::Text("1".to_owned()));
        assert!(made.dynamic_attrs.last().unwrap().is_empty());
    }
}
