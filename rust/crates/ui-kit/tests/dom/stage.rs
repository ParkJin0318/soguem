use std::collections::{BTreeMap, HashMap};

use dioxus::core::{AttributeValue, ElementId, Template, TemplateAttribute, TemplateNode, WriteMutations};
use dioxus::prelude::*;

use crate::html::{Node, Tag};

const FLAGS: [&str; 26] = [
    "allowfullscreen",
    "allowpaymentrequest",
    "async",
    "autofocus",
    "autoplay",
    "checked",
    "controls",
    "default",
    "defer",
    "disabled",
    "formnovalidate",
    "hidden",
    "ismap",
    "itemscope",
    "loop",
    "multiple",
    "muted",
    "nomodule",
    "novalidate",
    "open",
    "playsinline",
    "readonly",
    "required",
    "reversed",
    "selected",
    "truespeed",
];

enum Kind {
    Root,
    Tag { name: String, attributes: BTreeMap<String, String>, styles: BTreeMap<String, String> },
    Text(String),
    Hole,
}

struct Item {
    kind: Kind,
    parent: Option<usize>,
    children: Vec<usize>,
}

pub struct Stage {
    items: Vec<Item>,
    ids: HashMap<usize, usize>,
    stack: Vec<usize>,
}

impl Stage {
    pub fn shown(case: fn() -> Element) -> Vec<Node> {
        let root = Item { kind: Kind::Root, parent: None, children: Vec::new() };
        let mut stage = Stage { items: vec![root], ids: HashMap::from([(0, 0)]), stack: vec![0] };
        VirtualDom::new(case).rebuild(&mut stage);
        stage.nodes(0)
    }

    fn nodes(&self, at: usize) -> Vec<Node> {
        let mut nodes: Vec<Node> = Vec::new();
        for child in &self.items[at].children {
            match &self.items[*child].kind {
                Kind::Root | Kind::Hole => {}
                Kind::Text(text) => match nodes.last_mut() {
                    Some(Node::Text(last)) => last.push_str(text),
                    _ => nodes.push(Node::Text(text.clone())),
                },
                Kind::Tag { name, attributes, styles } => {
                    let style = styles.iter().map(|(name, value)| format!("{name}:{value}")).collect::<Vec<_>>().join(";");
                    let attributes = attributes.iter().map(|(name, value)| (name.clone(), value.clone())).chain([("style".to_owned(), style)]);
                    nodes.push(Node::Tag(Tag::new(name.clone(), attributes, self.nodes(*child))));
                }
            }
        }
        nodes.retain(|node| !matches!(node, Node::Text(text) if text.is_empty()));
        nodes
    }

    fn add(&mut self, kind: Kind) -> usize {
        self.items.push(Item { kind, parent: None, children: Vec::new() });
        self.items.len() - 1
    }

    fn push(&mut self, at: usize, id: ElementId) {
        self.ids.insert(id.0, at);
        self.stack.push(at);
    }

    fn build(&mut self, node: &TemplateNode) -> usize {
        match node {
            TemplateNode::Element { tag, attrs, children, .. } => {
                let at = self.add(Kind::Tag { name: (*tag).to_owned(), attributes: BTreeMap::new(), styles: BTreeMap::new() });
                for attribute in *attrs {
                    if let TemplateAttribute::Static { name, value, namespace } = attribute {
                        self.write(at, name, *namespace, value);
                    }
                }
                let children: Vec<usize> = children.iter().map(|child| self.build(child)).collect();
                self.attach(at, 0, children);
                at
            }
            TemplateNode::Text { text } => self.add(Kind::Text((*text).to_owned())),
            TemplateNode::Dynamic { .. } => self.add(Kind::Hole),
        }
    }

    fn write(&mut self, at: usize, name: &str, namespace: Option<&str>, value: &str) {
        let Kind::Tag { attributes, styles, .. } = &mut self.items[at].kind else { panic!("태그가 아닌 곳에 {name} 을 썼다") };
        if namespace == Some("style") {
            styles.insert(name.to_owned(), value.to_owned());
        } else if name == "style" {
            styles.extend(value.split(';').filter_map(|rule| rule.split_once(':')).map(|(name, value)| (name.trim().to_owned(), value.trim().to_owned())));
        } else if FLAGS.contains(&name) && value != "true" {
            attributes.remove(name);
        } else {
            attributes.insert(name.to_owned(), value.to_owned());
        }
    }

    fn attach(&mut self, parent: usize, index: usize, children: Vec<usize>) {
        for child in &children {
            self.items[*child].parent = Some(parent);
        }
        self.items[parent].children.splice(index..index, children);
    }

    fn popped(&mut self, count: usize) -> Vec<usize> {
        self.stack.split_off(self.stack.len() - count)
    }

    fn found(&self, path: &[u8]) -> usize {
        path.iter().fold(*self.stack.last().expect("쌓인 노드"), |at, step| self.items[at].children[usize::from(*step)])
    }

    fn place(&self, at: usize) -> (usize, usize) {
        let parent = self.items[at].parent.expect("붙어 있는 노드");
        (parent, self.items[parent].children.iter().position(|child| *child == at).expect("부모의 자식"))
    }

    fn swap(&mut self, at: usize, nodes: Vec<usize>) {
        let (parent, index) = self.place(at);
        self.items[parent].children.remove(index);
        self.attach(parent, index, nodes);
    }
}

impl WriteMutations for Stage {
    fn append_children(&mut self, id: ElementId, m: usize) {
        let nodes = self.popped(m);
        let parent = self.ids[&id.0];
        self.attach(parent, self.items[parent].children.len(), nodes);
    }

    fn assign_node_id(&mut self, path: &'static [u8], id: ElementId) {
        self.ids.insert(id.0, self.found(path));
    }

    fn create_placeholder(&mut self, id: ElementId) {
        let at = self.add(Kind::Hole);
        self.push(at, id);
    }

    fn create_text_node(&mut self, value: &str, id: ElementId) {
        let at = self.add(Kind::Text(value.to_owned()));
        self.push(at, id);
    }

    fn load_template(&mut self, template: Template, index: usize, id: ElementId) {
        let at = self.build(&template.roots[index]);
        self.push(at, id);
    }

    fn replace_node_with(&mut self, id: ElementId, m: usize) {
        let nodes = self.popped(m);
        self.swap(self.ids[&id.0], nodes);
    }

    fn replace_placeholder_with_nodes(&mut self, path: &'static [u8], m: usize) {
        let nodes = self.popped(m);
        self.swap(self.found(path), nodes);
    }

    fn insert_nodes_after(&mut self, id: ElementId, m: usize) {
        let nodes = self.popped(m);
        let (parent, index) = self.place(self.ids[&id.0]);
        self.attach(parent, index + 1, nodes);
    }

    fn insert_nodes_before(&mut self, id: ElementId, m: usize) {
        let nodes = self.popped(m);
        let (parent, index) = self.place(self.ids[&id.0]);
        self.attach(parent, index, nodes);
    }

    fn set_attribute(&mut self, name: &'static str, ns: Option<&'static str>, value: &AttributeValue, id: ElementId) {
        let at = self.ids[&id.0];
        match value {
            AttributeValue::Text(text) => self.write(at, name, ns, text),
            AttributeValue::Float(number) => self.write(at, name, ns, &number.to_string()),
            AttributeValue::Int(number) => self.write(at, name, ns, &number.to_string()),
            AttributeValue::Bool(on) => self.write(at, name, ns, &on.to_string()),
            AttributeValue::None => {
                if let Kind::Tag { attributes, styles, .. } = &mut self.items[at].kind {
                    if ns == Some("style") {
                        styles.remove(name)
                    } else {
                        attributes.remove(name)
                    };
                }
            }
            _ => panic!("화면이 쓸 수 없는 값 {name}"),
        }
    }

    fn set_node_text(&mut self, value: &str, id: ElementId) {
        self.items[self.ids[&id.0]].kind = Kind::Text(value.to_owned());
    }

    fn create_event_listener(&mut self, _name: &'static str, _id: ElementId) {}

    fn remove_event_listener(&mut self, _name: &'static str, _id: ElementId) {}

    fn remove_node(&mut self, id: ElementId) {
        self.swap(self.ids[&id.0], Vec::new());
    }

    fn push_root(&mut self, id: ElementId) {
        self.stack.push(self.ids[&id.0]);
    }
}
