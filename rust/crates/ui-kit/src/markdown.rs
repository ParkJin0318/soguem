mod autolink;
mod mask;
mod parse;

use std::rc::Rc;

use jskit::text;
use ui_base::prelude::*;
use web_sys::{Element as DomElement, ScrollIntoViewOptions, ScrollLogicalPosition};

use crate::markdown_html::{HtmlElement, HtmlNode, html_plugins, is_void, text_content};
use crate::ui;
use crate::ui::layout::{attribute, tagged};

#[derive(Clone)]
pub struct LinkPress {
    pub href: String,
    pub event: MouseEvent,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CodeSource {
    pub code: String,
    pub language: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ImageSource {
    pub src: String,
    pub alt: String,
    pub title: Option<String>,
}

fn is_whole(tag: &str) -> bool {
    matches!(tag, "code" | "pre")
}

fn words(value: &str) -> Vec<&str> {
    let lead = value.len() - text::trim_start(value).len();
    let (blank, mut rest) = value.split_at(lead);
    let mut out: Vec<&str> = (!blank.is_empty()).then_some(blank).into_iter().collect();
    while !rest.is_empty() {
        let word = rest.find(text::is_space).unwrap_or(rest.len());
        let end = rest[word..].find(|character| !text::is_space(character)).map_or(rest.len(), |space| word + space);
        let (part, next) = rest.split_at(end);
        out.push(part);
        rest = next;
    }
    out
}

fn fade_words(nodes: Vec<HtmlNode>) -> Vec<HtmlNode> {
    let mut out = Vec::new();
    for node in nodes {
        match node {
            HtmlNode::Text(value) if !text::trim(&value).is_empty() => {
                out.extend(words(&value).into_iter().map(|part| {
                    let part_text = HtmlNode::Text(part.to_owned());
                    if text::trim(part).is_empty() {
                        return part_text;
                    }
                    HtmlNode::Element(HtmlElement { tag: "span", attributes: vec![("class", "md-word".to_owned())], children: vec![part_text] })
                }));
            }
            HtmlNode::Element(mut element) if !is_whole(element.tag) => {
                element.children = fade_words(element.children);
                out.push(HtmlNode::Element(element));
            }
            node => out.push(node),
        }
    }
    out
}

fn tree(source: &str, fade_in: bool) -> Vec<HtmlNode> {
    let nodes = html_plugins(parse::parse(source));
    if fade_in { fade_words(nodes) } else { nodes }
}

fn scroll_to_fragment(from: &DomElement, fragment: &str) {
    let Some(root) = from.closest_html(".markdown") else { return };
    let marked = root.query_all_html("[id]");
    let target = [format!("user-content-{fragment}"), fragment.to_owned()].into_iter().find_map(|id| marked.iter().find(|element| element.id() == id));
    if let Some(target) = target {
        let options = ScrollIntoViewOptions::new();
        options.set_block(ScrollLogicalPosition::Center);
        target.scroll_into_view_with_scroll_into_view_options(&options);
    }
}

#[derive(Clone, Copy)]
struct Painter {
    on_link: Option<Callback<LinkPress, bool>>,
    render_code: Option<Callback<CodeSource, Element>>,
    render_image: Option<Callback<ImageSource, Option<Element>>>,
    render_inline_code: Option<Callback<String, Option<Element>>>,
}

const ONLY_BLOCKS: &[&str] = &["table", "tbody", "thead", "tfoot", "tr"];
const BOOLEAN: &[&str] = &["checked", "disabled", "itemscope", "multiple", "open", "readonly", "selected"];
const UNDRAWN: &[&str] = &["compact", "ismap", "nohref", "noshade", "nowrap"];

impl Painter {
    fn nodes(self, nodes: &[HtmlNode]) -> Element {
        let drawn = nodes.iter().map(|node| self.node(node));
        rsx! { {drawn} }
    }

    fn node(self, node: &HtmlNode) -> Element {
        match node {
            HtmlNode::Text(value) => rsx! { "{value}" },
            HtmlNode::Element(element) => self.element(element),
            HtmlNode::Raw(_) => VNode::empty(),
        }
    }

    fn attributes(element: &HtmlElement) -> Vec<Attribute> {
        let is_cell = matches!(element.tag, "td" | "th");
        element
            .attributes
            .iter()
            .filter(|(name, _)| !UNDRAWN.contains(name))
            .map(|(name, value)| match *name {
                "align" if is_cell => attribute("style", format!("text-align:{value}")),
                name if BOOLEAN.contains(&name) => attribute(name, "true".to_owned()),
                name => attribute(name, value.clone()),
            })
            .collect()
    }

    fn element(self, element: &HtmlElement) -> Element {
        match element.tag {
            "img" => self.image(element),
            "a" => self.link(element),
            "pre" => self.nodes(&element.children),
            "code" => self.code(element),
            tag if is_void(tag) => {
                let attributes = Self::attributes(element);
                match tag {
                    "br" => rsx! { br { ..attributes } },
                    "hr" => rsx! { hr { ..attributes } },
                    "source" => rsx! { source { ..attributes } },
                    _ => rsx! { input { ..attributes } },
                }
            }
            tag if ONLY_BLOCKS.contains(&tag) => {
                let drawn = element
                    .children
                    .iter()
                    .filter(|child| !matches!(child, HtmlNode::Text(value) if text::trim(value).is_empty()))
                    .map(|child| self.node(child));
                tagged(tag, Self::attributes(element), rsx! { {drawn} })
            }
            tag => tagged(tag, Self::attributes(element), self.nodes(&element.children)),
        }
    }

    fn image(self, element: &HtmlElement) -> Element {
        let own = |name: &str| element.attribute(name).map(str::to_owned);
        let (src, alt, title) = (own("src"), own("alt"), own("title"));
        let custom = src
            .clone()
            .zip(self.render_image)
            .and_then(|(src, render)| render.call(ImageSource { src, alt: alt.clone().unwrap_or_default(), title: title.clone() }));
        let src = src.filter(|src| !src.is_empty());
        custom.unwrap_or_else(|| rsx! { img { src, alt, title } })
    }

    fn link(self, element: &HtmlElement) -> Element {
        let mut attributes = Self::attributes(element);
        let children = self.nodes(&element.children);
        let Some(href) = element.attribute("href").map(str::to_owned) else {
            attributes.extend([attribute("target", "_blank".to_owned()), attribute("rel", "noreferrer".to_owned())]);
            return tagged("a", attributes, children);
        };
        if !href.starts_with('#') {
            attributes.extend([attribute("target", "_blank".to_owned()), attribute("rel", "noreferrer".to_owned())]);
        }
        let on_link = self.on_link;
        let press = move |event: MouseEvent| {
            if on_link.is_some_and(|on_link| on_link.call(LinkPress { href: href.clone(), event: event.clone() })) {
                event.prevent_default();
            } else if let Some(fragment) = href.strip_prefix('#') {
                event.prevent_default();
                if let Some(from) = event.native_target() {
                    scroll_to_fragment(&from, fragment);
                }
            }
        };
        rsx! { a { onclick: press, ..attributes, {children} } }
    }

    fn code(self, element: &HtmlElement) -> Element {
        let code = text_content(&element.children);
        let language = element
            .attribute("class")
            .and_then(|class| class.split_once("language-"))
            .and_then(|(_, language)| language.split(text::is_space).next())
            .filter(|language| !language.is_empty())
            .map(str::to_owned);
        let is_block = element.children.iter().any(|child| matches!(child, HtmlNode::Text(value) if value.contains('\n')));
        if language.is_none() && !is_block {
            let custom = self.render_inline_code.and_then(|render| render.call(code));
            return custom.unwrap_or_else(|| {
                let children = self.nodes(&element.children);
                rsx! { ui::Code { class: "md-inline-code", {children} } }
            });
        }
        let code = code.strip_suffix('\n').unwrap_or(&code).to_owned();
        match self.render_code {
            Some(render) => render.call(CodeSource { code, language }),
            None => rsx! { pre { class: "md-code selectable", code { "{code}" } } },
        }
    }
}

#[component]
pub fn Markdown(
    #[props(into)] source: String,
    on_link: Option<Callback<LinkPress, bool>>,
    render_code: Option<Callback<CodeSource, Element>>,
    render_image: Option<Callback<ImageSource, Option<Element>>>,
    render_inline_code: Option<Callback<String, Option<Element>>>,
    #[props(default = false)] fade_in: bool,
) -> Element {
    let tree = use_memo(use_reactive!(|(source, fade_in)| Rc::new(tree(&source, fade_in))));
    let painter = Painter { on_link, render_code, render_image, render_inline_code };
    let content = painter.nodes(&tree.read());
    rsx! { div { class: "markdown selectable", {content} } }
}
