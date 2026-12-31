use indexmap::{IndexMap, IndexSet};
use jskit::regex::{Regex, RegexExt, js};
use jskit::{re, text};
use shared_content::wiki::{WikiHtmlRules, WikiRules};

use super::html::{Attribute, HtmlHandler, StartTag, attribute_map, scan_html, split_url, unquote};
use crate::js_space::words;
use crate::sys;

#[derive(Clone, Debug, PartialEq)]
pub struct PageLink {
    pub href: String,
    pub rel: Option<String>,
    pub line: i64,
    pub tag: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub path: String,
    pub lang: Option<String>,
    pub charset: Option<String>,
    pub title: String,
    pub meta: IndexMap<String, String>,
    pub links: Vec<PageLink>,
    pub violations: Vec<(i64, String)>,
    pub has_article: bool,
    pub classes: Vec<(i64, String, String)>,
}

const SVG_IN_FIGURE: &str = "<svg> 도표는 <figure> 안에 <figcaption> 과 함께 둔다";

pub(crate) fn sorted<'a>(values: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
    let mut out: Vec<&str> = values.into_iter().collect();
    out.sort_by(|a, b| text::compare(a, b));
    out
}

struct Figure {
    line: i64,
    has_svg: bool,
    has_caption: bool,
}

struct PageHandler<'a> {
    html: &'a WikiHtmlRules,
    paint: Regex,
    svg_classes: IndexSet<&'a str>,
    page: Page,
    in_title: bool,
    svg: usize,
    figures: Vec<Figure>,
}

type Attributes = IndexMap<String, Option<String>>;

fn value<'a>(attrs: &'a Attributes, name: &str) -> Option<&'a str> {
    attrs.get(name)?.as_deref()
}

impl PageHandler<'_> {
    fn violation(&mut self, line: i64, message: String) {
        self.page.violations.push((line, message));
    }

    fn check_paint(&mut self, line: i64, tag: &str, attrs: &Attributes) {
        for name in &self.html.svg.paint_attributes {
            if !attrs.contains_key(name) {
                continue;
            }
            let value = text::trim(value(attrs, name).unwrap_or_default());
            if !self.paint.test(value) {
                self.violation(line, format!("<{tag}> 의 {name}={value} 대신 currentColor·none 을 쓰고 색은 class 로 준다"));
            }
        }
        let used: IndexSet<&str> = words(value(attrs, "class").unwrap_or_default()).collect();
        let bad = sorted(used.into_iter().filter(|name| !self.svg_classes.contains(name)));
        if !bad.is_empty() {
            let known = sorted(self.svg_classes.iter().copied()).join(", ");
            self.violation(line, format!("<{tag}> 의 class {} 은 쓸 수 없다 ({known})", bad.join(" ")));
        }
    }

    fn open(&mut self, tag: &str, list: &[Attribute], line: i64) {
        let attrs = attribute_map(list);
        let in_svg = self.svg > 0;
        let html = self.html;
        match (if in_svg { &html.svg.tags } else { &html.tags }).get(tag) {
            None => self.violation(line, format!("{}허용하지 않는 태그 <{tag}>", if in_svg { "<svg> 안에서 " } else { "" })),
            Some(allowed) => {
                for name in attrs.keys().filter(|name| !allowed.contains(name) && !html.global_attributes.contains(name)) {
                    self.violation(line, format!("<{tag}> 에 허용하지 않는 속성 {name}"));
                }
            }
        }
        if tag == "svg" {
            self.svg += 1;
        }
        if in_svg {
            self.check_paint(line, tag, &attrs);
            return;
        }
        for name in words(value(&attrs, "class").unwrap_or_default()) {
            self.page.classes.push((line, tag.to_owned(), name.to_owned()));
        }
        let given = |name: &str| value(&attrs, name).unwrap_or_default().to_owned();
        let link = |href: String, rel: Option<String>| PageLink { href, rel, line, tag: tag.to_owned() };
        match tag {
            "html" => self.page.lang = value(&attrs, "lang").map(str::to_owned),
            "meta" if attrs.contains_key("charset") => self.page.charset = Some(given("charset").to_lowercase()),
            "meta" if attrs.contains_key("name") => {
                self.page.meta.insert(given("name"), text::trim(&given("content")).to_owned());
            }
            "title" => self.in_title = true,
            "article" => self.page.has_article = true,
            "a" if !given("href").is_empty() => {
                self.page.links.push(link(given("href"), value(&attrs, "rel").map(str::to_owned)));
            }
            "img" => {
                self.page.links.push(link(given("src"), None));
                if given("alt").is_empty() {
                    self.violation(line, "<img> 에 alt 가 없다".to_owned());
                }
            }
            "link" => {
                if value(&attrs, "rel") != Some("stylesheet") {
                    self.violation(line, "<link> 는 rel=stylesheet 만 쓴다".to_owned());
                }
                self.page.links.push(link(given("href"), Some("stylesheet".to_owned())));
            }
            "figure" => self.figures.push(Figure { line, has_svg: false, has_caption: false }),
            "figcaption" => {
                if let Some(figure) = self.figures.last_mut() {
                    figure.has_caption = true;
                }
            }
            "svg" => match self.figures.last_mut() {
                Some(figure) => figure.has_svg = true,
                None => self.violation(line, SVG_IN_FIGURE.to_owned()),
            },
            _ => {}
        }
    }
}

impl HtmlHandler for PageHandler<'_> {
    fn start(&mut self, tag: &StartTag) {
        self.open(&tag.name, &tag.attrs, tag.line);
        if tag.self_closing && tag.name == "svg" {
            self.svg -= 1;
        }
    }

    fn end(&mut self, name: &str, _line: i64) {
        match name {
            "title" => self.in_title = false,
            "svg" => self.svg = self.svg.saturating_sub(1),
            "figure" if self.svg == 0 => {
                if let Some(figure) = self.figures.pop()
                    && figure.has_svg
                    && !figure.has_caption
                {
                    self.violation(figure.line, SVG_IN_FIGURE.to_owned());
                }
            }
            _ => {}
        }
    }

    fn data(&mut self, text: &str) {
        if self.in_title {
            self.page.title.push_str(text);
        }
    }
}

pub fn parse_page(path: &str, text: &str, rules: &WikiRules) -> Page {
    let html = &rules.html;
    let mut handler = PageHandler {
        html,
        paint: js(&html.svg.paint, "i"),
        svg_classes: html.svg.classes.iter().map(String::as_str).collect(),
        page: Page { path: path.to_owned(), ..Page::default() },
        in_title: false,
        svg: 0,
        figures: Vec::new(),
    };
    scan_html(text, &mut handler);
    let mut page = handler.page;
    page.title = text::trim(&page.title).to_owned();
    page
}

pub fn css_classes(css: &str) -> IndexSet<String> {
    let mut out = IndexSet::new();
    let css = re!(r"/\*[\s\S]*?\*/").replace_all(css, "");
    for block in re!(r"([^{}]+)\{").captures_iter(&css).map_while(Result::ok) {
        for selector in block[1].split(',').map(text::trim) {
            if selector.is_empty() || selector.starts_with('@') || selector.starts_with("svg") {
                continue;
            }
            for found in re!(r"\.(-?[_a-zA-Z][A-Za-z0-9_\-]*)").captures_iter(selector).map_while(Result::ok) {
                out.insert(found[1].to_owned());
            }
        }
    }
    out
}

pub fn wiki_target(wiki_dir: &str, page_path: &str, href: &str, rules: &WikiRules) -> Option<String> {
    let url = split_url(href);
    if !url.scheme.is_empty() || !url.netloc.is_empty() || url.path.is_empty() || url.path.starts_with('/') {
        return None;
    }
    let target = sys::relative(wiki_dir, &sys::resolve(&[&sys::dirname(page_path), &unquote(&url.path)]));
    let (folder, name) = target.split_once('/')?;
    let inside = !name.contains('/') && name.ends_with(".html") && rules.types.values().any(|known| known == folder);
    inside.then_some(target)
}
