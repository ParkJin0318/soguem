use std::cell::{Cell, RefCell};
use std::sync::LazyLock;

use comrak::arena_tree::NodeEdge;
use comrak::nodes::Node;
use fancy_regex::Regex;
use html5ever::buffer_queue::BufferQueue;
use html5ever::interface::{ElemName, ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{Tag, TagKind, Token, TokenSink, TokenSinkResult, Tokenizer, TokenizerOpts};
use html5ever::tree_builder::{TreeBuilder, TreeBuilderOpts};
use html5ever::{Attribute, LocalName, Namespace, QualName, local_name, ns};

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HtmlNode {
    Element(HtmlElement),
    Text(String),
    Raw(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct HtmlElement {
    pub tag: &'static str,
    pub attributes: Vec<(&'static str, String)>,
    pub children: Vec<HtmlNode>,
}

impl HtmlElement {
    pub fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(own, _)| *own == name).map(|(_, value)| value.as_str())
    }
}

const DEEPEST: usize = 200;

pub fn nests_too_deep(root: Node<'_>) -> bool {
    let mut depth = 0_usize;
    root.traverse().any(|edge| {
        match edge {
            NodeEdge::Start(_) => depth += 1,
            NodeEdge::End(_) => depth -= 1,
        }
        depth > DEEPEST
    })
}

pub(crate) fn text_content(nodes: &[HtmlNode]) -> String {
    let mut out = String::new();
    for node in nodes {
        match node {
            HtmlNode::Text(text) => out.push_str(text),
            HtmlNode::Element(element) => out.push_str(&text_content(&element.children)),
            HtmlNode::Raw(_) => {}
        }
    }
    out
}

const TAGS: &[&str] = &[
    "a",
    "b",
    "blockquote",
    "br",
    "code",
    "dd",
    "del",
    "details",
    "div",
    "dl",
    "dt",
    "em",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "i",
    "img",
    "input",
    "ins",
    "kbd",
    "li",
    "ol",
    "p",
    "picture",
    "pre",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "section",
    "source",
    "span",
    "strike",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "tfoot",
    "th",
    "thead",
    "tr",
    "tt",
    "ul",
    "var",
];

const VOID: &[&str] = &["br", "hr", "img", "input", "source"];

const EVERYWHERE: &[&str] = &[
    "abbr",
    "accept",
    "accept-charset",
    "accesskey",
    "action",
    "align",
    "alt",
    "axis",
    "border",
    "cellpadding",
    "cellspacing",
    "char",
    "charoff",
    "charset",
    "checked",
    "clear",
    "colspan",
    "color",
    "cols",
    "compact",
    "coords",
    "datetime",
    "dir",
    "enctype",
    "frame",
    "hspace",
    "headers",
    "height",
    "hreflang",
    "for",
    "id",
    "ismap",
    "itemprop",
    "label",
    "lang",
    "maxlength",
    "media",
    "method",
    "multiple",
    "name",
    "nohref",
    "noshade",
    "nowrap",
    "open",
    "prompt",
    "readonly",
    "rev",
    "rowspan",
    "rows",
    "rules",
    "scope",
    "selected",
    "shape",
    "size",
    "span",
    "start",
    "summary",
    "tabindex",
    "title",
    "usemap",
    "valign",
    "value",
    "width",
];

const ARIA: &[&str] = &["aria-describedby", "aria-label", "aria-labelledby"];
const NONE: &[&str] = &[];

const CLOBBER: &[&str] = &["aria-describedby", "aria-labelledby", "id", "name"];
const CLOBBER_PREFIX: &str = "user-content-";

pub(crate) fn is_void(tag: &str) -> bool {
    VOID.contains(&tag)
}

fn known(names: &[&'static str], name: &str) -> Option<&'static str> {
    names.iter().find(|known| **known == name).copied()
}

fn specific(tag: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match tag {
        "a" => (ARIA, &["data-footnote-backref", "data-footnote-ref", "href"]),
        "blockquote" | "del" | "ins" | "q" => (NONE, &["cite"]),
        "div" => (NONE, &["itemscope", "itemtype"]),
        "dl" | "ol" | "summary" | "table" | "ul" => (ARIA, NONE),
        "img" => (ARIA, &["longdesc", "src"]),
        "input" => (NONE, &["disabled", "type"]),
        "section" => (NONE, &["data-footnotes"]),
        "source" => (NONE, &["srcset"]),
        _ => (NONE, NONE),
    }
}

fn is_allowed_class(tag: &str, class: &str) -> bool {
    match tag {
        "a" => class == "data-footnote-backref",
        "code" => class.strip_prefix("language-").is_some_and(|language| !language.is_empty()),
        "h2" => class == "sr-only",
        "li" => class == "task-list-item",
        "ol" | "ul" => class == "contains-task-list",
        "section" => class == "footnotes",
        _ => false,
    }
}

fn is_safe_address(name: &str, value: &str) -> bool {
    let protocols: &[&str] = match name {
        "cite" | "longdesc" | "src" => &["http", "https"],
        "href" => &["http", "https", "irc", "ircs", "mailto", "xmpp"],
        _ => return true,
    };
    match value.find(':') {
        None => true,
        Some(colon) => value[..colon].contains(['?', '#', '/']) || protocols.contains(&&value[..colon]),
    }
}

fn sanitized_attribute(tag: &str, name: &str, value: &str) -> Option<(&'static str, String)> {
    if name == "class" {
        let classes: Vec<&str> = value.split_ascii_whitespace().filter(|class| is_allowed_class(tag, class)).collect();
        return (!classes.is_empty()).then(|| ("class", classes.join(" ")));
    }
    let (aria, own) = specific(tag);
    let name = known(own, name).or_else(|| known(aria, name)).or_else(|| known(EVERYWHERE, name))?;
    if !is_safe_address(name, value) || (tag == "input" && name == "type" && value != "checkbox") {
        return None;
    }
    if !CLOBBER.contains(&name) {
        return Some((name, value.to_owned()));
    }
    let value = match name {
        "id" | "name" => format!("{CLOBBER_PREFIX}{value}"),
        _ => value.split_ascii_whitespace().map(|id| format!("{CLOBBER_PREFIX}{id}")).collect::<Vec<_>>().join(" "),
    };
    Some((name, value))
}

static MARKUP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<!--[\s\S]*?(?:-->|$)|</?([A-Za-z][A-Za-z0-9-]*)|<[!?]").expect("markup pattern"));

pub fn allowed_html(value: &str) -> Option<String> {
    let mut kept = 0;
    let mut html = String::with_capacity(value.len());
    let mut last = 0;
    for found in MARKUP.captures_iter(value).flatten() {
        let Some(whole) = found.get(0) else { continue };
        let markup = whole.as_str();
        let allowed = markup.starts_with("<!--") || found.get(1).is_some_and(|name| name.as_str() != "input" && TAGS.contains(&name.as_str()));
        html.push_str(&value[last..whole.start()]);
        if allowed {
            kept += 1;
            html.push_str(markup);
        } else {
            html.push_str("&lt;");
            html.push_str(&markup[1..]);
        }
        last = whole.end();
    }
    html.push_str(&value[last..]);
    (kept > 0).then_some(html)
}

fn keep_allowed(nodes: &mut [HtmlNode]) {
    for node in nodes {
        match node {
            HtmlNode::Element(element) => keep_allowed(&mut element.children),
            HtmlNode::Raw(value) => {
                *node = match allowed_html(value) {
                    Some(html) => HtmlNode::Raw(html),
                    None => HtmlNode::Text(std::mem::take(value)),
                };
            }
            HtmlNode::Text(_) => {}
        }
    }
}

enum Content {
    Document,
    Element(QualName, Vec<(LocalName, String)>),
    Text(String),
    Unseen,
}

struct Slot {
    parent: Option<usize>,
    children: Vec<usize>,
    content: Content,
}

struct Dom(RefCell<Vec<Slot>>);

#[derive(Debug)]
struct Name(QualName);

impl ElemName for Name {
    fn ns(&self) -> &Namespace {
        &self.0.ns
    }

    fn local_name(&self) -> &LocalName {
        &self.0.local
    }
}

impl Dom {
    fn new() -> Self {
        Self(RefCell::new(vec![Slot { parent: None, children: Vec::new(), content: Content::Document }]))
    }

    fn add(&self, content: Content) -> usize {
        let mut slots = self.0.borrow_mut();
        slots.push(Slot { parent: None, children: Vec::new(), content });
        slots.len() - 1
    }

    fn detach(&self, node: usize) {
        let mut slots = self.0.borrow_mut();
        if let Some(parent) = slots[node].parent.take() {
            slots[parent].children.retain(|child| *child != node);
        }
    }

    fn insert(&self, parent: usize, at: usize, child: NodeOrText<usize>) {
        let node = match child {
            NodeOrText::AppendNode(node) => {
                self.detach(node);
                node
            }
            NodeOrText::AppendText(text) => {
                let mut slots = self.0.borrow_mut();
                let before = at.checked_sub(1).map(|before| slots[parent].children[before]);
                if let Some(Content::Text(own)) = before.map(|before| &mut slots[before].content) {
                    own.push_str(&text);
                    return;
                }
                drop(slots);
                self.add(Content::Text(text.to_string()))
            }
        };
        let mut slots = self.0.borrow_mut();
        let at = at.min(slots[parent].children.len());
        slots[parent].children.insert(at, node);
        slots[node].parent = Some(parent);
    }

    fn parent(&self, node: usize) -> Option<usize> {
        self.0.borrow()[node].parent
    }

    fn len(&self, node: usize) -> usize {
        self.0.borrow()[node].children.len()
    }
}

impl TreeSink for Dom {
    type Handle = usize;
    type Output = Self;
    type ElemName<'a> = Name;

    fn finish(self) -> Self {
        self
    }

    fn parse_error(&self, _: std::borrow::Cow<'static, str>) {}

    fn get_document(&self) -> usize {
        0
    }

    fn elem_name<'a>(&'a self, target: &'a usize) -> Name {
        match &self.0.borrow()[*target].content {
            Content::Element(name, _) => Name(name.clone()),
            _ => Name(QualName::new(None, ns!(), local_name!(""))),
        }
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, _: ElementFlags) -> usize {
        let attributes = attrs.into_iter().map(|attribute| (attribute.name.local, attribute.value.to_string())).collect();
        self.add(Content::Element(name, attributes))
    }

    fn create_comment(&self, _: StrTendril) -> usize {
        self.add(Content::Unseen)
    }

    fn create_pi(&self, _: StrTendril, _: StrTendril) -> usize {
        self.add(Content::Unseen)
    }

    fn append(&self, parent: &usize, child: NodeOrText<usize>) {
        if let NodeOrText::AppendNode(node) = &child {
            self.detach(*node);
        }
        self.insert(*parent, self.len(*parent), child);
    }

    fn append_based_on_parent_node(&self, element: &usize, prev_element: &usize, child: NodeOrText<usize>) {
        if self.parent(*element).is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, target: &usize) -> usize {
        *target
    }

    fn same_node(&self, x: &usize, y: &usize) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &usize, new_node: NodeOrText<usize>) {
        if let NodeOrText::AppendNode(node) = &new_node {
            self.detach(*node);
        }
        let Some(parent) = self.parent(*sibling) else { return };
        let at = self.0.borrow()[parent].children.iter().position(|child| child == sibling);
        self.insert(parent, at.unwrap_or_else(|| self.len(parent)), new_node);
    }

    fn add_attrs_if_missing(&self, target: &usize, attrs: Vec<Attribute>) {
        if let Content::Element(_, own) = &mut self.0.borrow_mut()[*target].content {
            for attribute in attrs {
                if own.iter().all(|(name, _)| *name != attribute.name.local) {
                    own.push((attribute.name.local, attribute.value.to_string()));
                }
            }
        }
    }

    fn remove_from_parent(&self, target: &usize) {
        self.detach(*target);
    }

    fn reparent_children(&self, node: &usize, new_parent: &usize) {
        let mut slots = self.0.borrow_mut();
        let children = std::mem::take(&mut slots[*node].children);
        for child in &children {
            slots[*child].parent = Some(*new_parent);
        }
        slots[*new_parent].children.extend(children);
    }
}

struct Forward<'a> {
    builder: &'a TreeBuilder<usize, Dom>,
    is_over: Cell<bool>,
}

impl TokenSink for Forward<'_> {
    type Handle = usize;

    fn process_token(&self, token: Token, line_number: u64) -> TokenSinkResult<usize> {
        match token {
            Token::EOFToken => TokenSinkResult::Continue,
            Token::CommentToken(_) if self.is_over.get() => TokenSinkResult::Continue,
            token => self.builder.process_token(token, line_number),
        }
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.builder.adjusted_current_node_present_but_not_in_html_namespace()
    }
}

fn feed(builder: &TreeBuilder<usize, Dom>, nodes: &[HtmlNode]) {
    let send = |token: Token| {
        let _ = builder.process_token(token, 1);
    };
    for node in nodes {
        match node {
            HtmlNode::Text(text) if text.is_empty() => {}
            HtmlNode::Text(text) => send(Token::CharacterTokens(StrTendril::from(text.as_str()))),
            HtmlNode::Element(element) => {
                let tag = |kind: TagKind, attrs: Vec<Attribute>| Tag {
                    kind,
                    name: LocalName::from(element.tag),
                    self_closing: false,
                    attrs,
                    had_duplicate_attributes: false,
                };
                let attributes = element
                    .attributes
                    .iter()
                    .map(|(name, value)| Attribute { name: QualName::new(None, ns!(), LocalName::from(*name)), value: StrTendril::from(value.as_str()) })
                    .collect();
                send(Token::TagToken(tag(TagKind::StartTag, attributes)));
                feed(builder, &element.children);
                if !is_void(element.tag) {
                    send(Token::TagToken(tag(TagKind::EndTag, Vec::new())));
                }
            }
            HtmlNode::Raw(html) => {
                let tokenizer =
                    Tokenizer::new(Forward { builder, is_over: Cell::new(false) }, TokenizerOpts { discard_bom: false, ..TokenizerOpts::default() });
                let queue = BufferQueue::default();
                let html = html.strip_suffix('<').or_else(|| html.strip_suffix("</")).unwrap_or(html);
                queue.push_back(StrTendril::from(html));
                let _ = tokenizer.feed(&queue);
                tokenizer.sink.is_over.set(true);
                tokenizer.end();
            }
        }
    }
}

fn reparsed(nodes: &[HtmlNode]) -> Vec<Slot> {
    let dom = Dom::new();
    let context = dom.add(Content::Element(QualName::new(None, ns!(html), local_name!("template")), Vec::new()));
    let builder = TreeBuilder::new_for_fragment(dom, context, None, TreeBuilderOpts::default());
    feed(&builder, nodes);
    builder.sink.0.into_inner()
}

fn text_under(slots: &[Slot], node: usize) -> String {
    let mut out = String::new();
    let mut waiting = vec![node];
    while let Some(node) = waiting.pop() {
        match &slots[node].content {
            Content::Text(text) => out.push_str(text),
            Content::Element(name, _) if name.local == local_name!("script") => {}
            Content::Element(..) => waiting.extend(slots[node].children.iter().rev()),
            Content::Document | Content::Unseen => {}
        }
    }
    out
}

fn sanitized(slots: &[Slot], node: usize, stack: &mut Vec<String>, out: &mut Vec<HtmlNode>) {
    if stack.len() >= DEEPEST {
        out.push(HtmlNode::Text(text_under(slots, node)));
        return;
    }
    for child in &slots[node].children {
        match &slots[*child].content {
            Content::Text(text) => out.push(HtmlNode::Text(text.clone())),
            Content::Element(name, attributes) => {
                let name: &str = &name.local;
                let in_table = !matches!(name, "tbody" | "td" | "th" | "thead" | "tfoot" | "tr") || stack.iter().any(|tag| tag == "table");
                stack.push(name.to_owned());
                let mut children = Vec::new();
                sanitized(slots, *child, stack, &mut children);
                stack.pop();
                match known(TAGS, name).filter(|_| in_table) {
                    Some(tag) => {
                        let mut safe: Vec<_> = attributes.iter().filter_map(|(name, value)| sanitized_attribute(tag, name, value)).collect();
                        if tag == "input" {
                            for (name, value) in [("disabled", ""), ("type", "checkbox")] {
                                if safe.iter().all(|(own, _)| *own != name) {
                                    safe.push((name, value.to_owned()));
                                }
                            }
                        }
                        out.push(HtmlNode::Element(HtmlElement { tag, attributes: safe, children }));
                    }
                    None if name == "script" => {}
                    None => out.extend(children),
                }
            }
            Content::Document | Content::Unseen => {}
        }
    }
}

pub(crate) fn html_plugins(mut nodes: Vec<HtmlNode>) -> Vec<HtmlNode> {
    keep_allowed(&mut nodes);
    let slots = reparsed(&nodes);
    let mut out = Vec::new();
    if let Some(root) = slots[0].children.first() {
        sanitized(&slots, *root, &mut Vec::new(), &mut out);
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub enum ParsedHtml {
    Element { tag: String, attributes: Vec<(String, String)>, children: Vec<ParsedHtml> },
    Text(String),
}

#[cfg(not(target_arch = "wasm32"))]
fn parsed_children(slots: &[Slot], node: usize) -> Vec<ParsedHtml> {
    let mut out = Vec::new();
    for child in &slots[node].children {
        match &slots[*child].content {
            Content::Text(text) => out.push(ParsedHtml::Text(text.clone())),
            Content::Element(name, attributes) => out.push(ParsedHtml::Element {
                tag: name.local.to_string(),
                attributes: attributes.iter().map(|(name, value)| (name.to_string(), value.clone())).collect(),
                children: parsed_children(slots, *child),
            }),
            Content::Document | Content::Unseen => {}
        }
    }
    out
}

#[cfg(not(target_arch = "wasm32"))]
fn child_named(slots: &[Slot], node: usize, tag: &str) -> Option<usize> {
    slots[node].children.iter().copied().find(|child| matches!(&slots[*child].content, Content::Element(name, _) if &*name.local == tag))
}

#[cfg(not(target_arch = "wasm32"))]
pub fn parsed_html(html: &str) -> Vec<ParsedHtml> {
    use html5ever::tendril::TendrilSink;
    use html5ever::{ParseOpts, parse_document};
    let tree_builder = TreeBuilderOpts { scripting_enabled: false, ..TreeBuilderOpts::default() };
    let slots = parse_document(Dom::new(), ParseOpts { tree_builder, ..ParseOpts::default() }).one(html).0.into_inner();
    let body = child_named(&slots, 0, "html").and_then(|root| child_named(&slots, root, "body"));
    body.map(|body| parsed_children(&slots, body)).unwrap_or_default()
}

#[cfg(target_arch = "wasm32")]
fn parsed_children(parent: &web_sys::Node) -> Vec<ParsedHtml> {
    use wasm_bindgen::JsCast;
    let mut out = Vec::new();
    let mut next = parent.first_child();
    while let Some(node) = next {
        next = node.next_sibling();
        if let Some(element) = node.dyn_ref::<web_sys::Element>() {
            let own = element.attributes();
            let attributes = (0..own.length()).filter_map(|index| own.item(index)).map(|attribute| (attribute.name(), attribute.value())).collect();
            let children = match node.dyn_ref::<web_sys::HtmlTemplateElement>() {
                Some(template) => parsed_children(&template.content()),
                None => parsed_children(&node),
            };
            out.push(ParsedHtml::Element { tag: element.local_name(), attributes, children });
        } else if matches!(node.node_type(), web_sys::Node::TEXT_NODE | web_sys::Node::CDATA_SECTION_NODE) {
            out.push(ParsedHtml::Text(node.node_value().unwrap_or_default()));
        }
    }
    out
}

#[cfg(target_arch = "wasm32")]
pub fn parsed_html(html: &str) -> Vec<ParsedHtml> {
    let page = web_sys::DomParser::new().and_then(|parser| parser.parse_from_string(html, web_sys::SupportedType::TextHtml));
    page.ok().and_then(|page| page.body()).map(|body| parsed_children(&body)).unwrap_or_default()
}
