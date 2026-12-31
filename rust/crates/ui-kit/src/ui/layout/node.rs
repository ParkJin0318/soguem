use std::cell::RefCell;
use std::collections::HashMap;

use dioxus::core::{Attribute, AttributeValue, DynamicNode, Template, TemplateAttribute, TemplateNode, VNode};
use dioxus::prelude::*;
use jskit::num;

pub(crate) fn taken(attributes: &mut Vec<Attribute>, name: &str) -> Option<String> {
    let at = attributes.iter().position(|attribute| attribute.name == name)?;
    match attributes.remove(at).value {
        AttributeValue::Text(text) => Some(text),
        AttributeValue::Bool(on) => Some(on.to_string()),
        AttributeValue::Int(value) => Some(value.to_string()),
        AttributeValue::Float(value) => Some(num::to_string(value)),
        _ => None,
    }
}

pub(crate) fn tagged(tag: &'static str, mut attributes: Vec<Attribute>, children: Element) -> Element {
    thread_local! {
        static TEMPLATES: RefCell<HashMap<&'static str, Template>> = RefCell::new(HashMap::new());
    }
    let template = TEMPLATES.with_borrow_mut(|templates| {
        *templates.entry(tag).or_insert_with(|| Template {
            roots: Box::leak(Box::new([TemplateNode::Element {
                tag,
                namespace: None,
                attrs: &[TemplateAttribute::Dynamic { id: 0 }],
                children: &[TemplateNode::Dynamic { id: 0 }],
            }])),
            node_paths: &[&[0, 0]],
            attr_paths: &[&[0]],
        })
    });
    attributes.sort_by_key(|attribute| attribute.name);
    attributes.dedup_by(|next, kept| {
        let same = next.name == kept.name && next.namespace == kept.namespace && !matches!(next.value, AttributeValue::Listener(_));
        if same && !matches!(next.value, AttributeValue::None) {
            std::mem::swap(next, kept);
        }
        same
    });
    let children = DynamicNode::Fragment(vec![children?]);
    Ok(VNode::new(None, template, Box::new([children]), Box::new([attributes.into_boxed_slice()])))
}

pub(crate) fn attribute(name: &'static str, value: impl Into<Option<String>>) -> Attribute {
    Attribute { name, value: value.into().map_or(AttributeValue::None, AttributeValue::Text), namespace: None, volatile: false }
}

pub(crate) fn use_provided<T: Clone + PartialEq + 'static, C: Clone + 'static>(value: T, context: fn(Signal<T>) -> C) {
    let initial = value.clone();
    let mut held = use_hook(|| Signal::new(initial));
    use_context_provider(|| context(held));
    if *held.peek() != value {
        held.set(value);
    }
}

pub(crate) fn is_text(element: &Element) -> bool {
    element.as_ref().is_ok_and(node_is_text)
}

fn node_is_text(node: &VNode) -> bool {
    !node.template.roots.is_empty()
        && node.template.roots.iter().all(|root| match root {
            TemplateNode::Text { .. } => true,
            TemplateNode::Element { .. } => false,
            TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
                DynamicNode::Text(_) => true,
                DynamicNode::Fragment(nodes) => !nodes.is_empty() && nodes.iter().all(node_is_text),
                _ => false,
            },
        })
}

pub(crate) fn is_renderable(element: &Element) -> bool {
    element.as_ref().is_ok_and(node_is_renderable)
}

fn node_is_renderable(node: &VNode) -> bool {
    node.template.roots.iter().any(|root| match root {
        TemplateNode::Text { text } => !text.is_empty(),
        TemplateNode::Element { .. } => true,
        TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
            DynamicNode::Text(text) => !text.value.is_empty(),
            DynamicNode::Component(_) => true,
            DynamicNode::Placeholder(_) => false,
            DynamicNode::Fragment(nodes) => nodes.iter().any(node_is_renderable),
        },
    })
}

pub(crate) fn rendered(element: Option<Element>) -> Option<Element> {
    element.filter(is_renderable)
}

pub(crate) fn text_of(element: &Element) -> String {
    let mut out = String::new();
    if let Ok(node) = element {
        collect(node, node.template.roots, &mut out);
    }
    out
}

fn collect(node: &VNode, templates: &[TemplateNode], out: &mut String) {
    for template in templates {
        match template {
            TemplateNode::Text { text } => out.push_str(text),
            TemplateNode::Element { children, .. } => collect(node, children, out),
            TemplateNode::Dynamic { id } => match &node.dynamic_nodes[*id] {
                DynamicNode::Text(text) => out.push_str(&text.value),
                DynamicNode::Fragment(nodes) => {
                    for each in nodes {
                        collect(each, each.template.roots, out);
                    }
                }
                _ => {}
            },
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

    #[test]
    fn 글만_있는_마디를_가린다() {
        let name = "값";
        assert!(is_text(&rsx! { "글" }));
        assert!(is_text(&rsx! { "{name}" }));
        let inner = rsx! { "{name}" };
        assert!(is_text(&rsx! { {inner} }));
        assert!(!is_text(&rsx! { span { "글" } }));
        assert!(!is_text(&rsx! { Mark {} }));
    }

    #[test]
    fn 그릴_것이_없는_마디를_가린다() {
        let (no, empty) = (false, "");
        assert!(!is_renderable(&rsx! {}));
        assert!(!is_renderable(&VNode::empty()));
        assert!(!is_renderable(&rsx! { "{empty}" }));
        assert!(!is_renderable(&rsx! { if no { span {} } }));
        assert!(is_renderable(&rsx! { if !no { span {} } }));
        assert!(is_renderable(&rsx! { Mark {} }));
        assert!(rendered(Some(rsx! {})).is_none());
    }

    #[test]
    fn 받은_속성에서_하나를_꺼낸다() {
        let mut attributes = vec![attribute("role", "img".to_owned()), attribute("aria-label", "이름".to_owned()), attribute("title", None)];
        assert_eq!(taken(&mut attributes, "aria-label").as_deref(), Some("이름"));
        assert_eq!(taken(&mut attributes, "aria-label"), None);
        assert_eq!(taken(&mut attributes, "title"), None);
        assert_eq!(attributes.len(), 1);
    }

    #[test]
    fn 마디의_글을_모은다() {
        let count = 3;
        assert_eq!(text_of(&rsx! { p { "남은 " b { "{count}" } "건" } }), "남은 3건");
    }
}
