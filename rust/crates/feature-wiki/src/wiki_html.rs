use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use jskit::regex::{self, RegexExt};
use jskit::{Result, err, re, text};
use lol_html::html_content::{ContentType, Element};
use lol_html::{HandlerResult, RewriteStrSettings, element, rewrite_str, text as text_in};
use server_data::{WikiIndex, decode_html_entities, sys};
use shared_base::{last_path_component, nfc, path_extension, trim_whitespaces_and_newlines};
use shared_content::wiki::{WikiTarget, href_target, image_media_type};
use shared_protocol::WikiOutlineItem;
use soguem_tools::encode_uri_component;
use url::Url;

use crate::uri::decode_uri_component;
use crate::wiki_files::wiki_image_source;
use crate::wiki_render::view_href;

pub const WIKI_HTML_IMAGE_BUDGET_BYTES: u64 = 16 * 1024 * 1024;

const STYLESHEET_MAX_BYTES: u64 = 1024 * 1024;

const OUTLINE_MAX: usize = 400;

const HEADING_ID_PREFIX: &str = "wiki-heading-";

const OUTLINE_SKIPPED: &str = "nav, aside, footer, template";

const HEADINGS: &str = "h1, h2, h3, h4, h5, h6";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WikiHtmlView {
    pub html: String,
    pub outline: Vec<WikiOutlineItem>,
    pub html_plain: Option<bool>,
}

type Buffer = Rc<RefCell<String>>;

struct View<'a> {
    index: &'a WikiIndex,
    page_id: &'a str,
    own: String,
    source: Option<SelfReference>,
    budget: Cell<u64>,
    titles: RefCell<HashMap<String, Option<String>>>,
    styled: Cell<bool>,
    headings: Cell<usize>,
    skipped: Rc<Cell<usize>>,
    outline: Rc<RefCell<Vec<WikiOutlineItem>>>,
    heading: Rc<RefCell<Option<Buffer>>>,
}

fn at_end(element: &mut Element<'_, '_>, work: impl FnOnce() + 'static) -> bool {
    let Some(handlers) = element.end_tag_handlers() else { return false };
    handlers.push(Box::new(move |_| {
        work();
        Ok(())
    }));
    true
}

fn has_token(element: &Element<'_, '_>, attribute: &str, token: &str) -> bool {
    element.get_attribute(attribute).unwrap_or_default().to_lowercase().split(text::is_space).any(|part| part == token)
}

fn escape_ampersand(value: &str) -> String {
    value.replace('&', "&amp;")
}

impl View<'_> {
    fn target(&self, element: &Element<'_, '_>, attribute: &str) -> Option<WikiTarget> {
        href_target(&decode_html_entities(&element.get_attribute(attribute).unwrap_or_default()), self.page_id)
    }

    fn title_of(&self, path: &str) -> Option<String> {
        self.titles.borrow_mut().entry(path.to_owned()).or_insert_with(|| link_title(self.index, path)).clone()
    }

    fn skip(&self, element: &mut Element<'_, '_>) {
        let skipped = self.skipped.clone();
        if at_end(element, move || skipped.set(skipped.get().saturating_sub(1))) {
            self.skipped.set(self.skipped.get() + 1);
        }
    }

    fn link(&self, element: &mut Element<'_, '_>) {
        if !has_token(element, "rel", "stylesheet") {
            return;
        }
        self.styled.set(true);
        let css = self.target(element, "href").and_then(|sheet| stylesheet(self.index, &sheet.path));
        if let Some(css) = css {
            let css = re!("</[sS][tT][yY][lL][eE]").replace_all(&css, "<\\/style");
            element.replace(&format!("<style>{css}</style>"), ContentType::Html);
        }
    }

    fn image(&self, element: &mut Element<'_, '_>) -> Option<()> {
        let image = self.target(element, "src").filter(|image| image_media_type(&image.path).is_some())?;
        let size = std::fs::metadata(self.index.file_path(&image.path)?).ok()?.len();
        let budget = self.budget.get().checked_sub(size)?;
        let source = wiki_image_source(self.index, &image.path).ok()?;
        self.budget.set(budget);
        element.set_attribute("src", &source).ok()?;
        element.remove_attribute("srcset");
        Some(())
    }

    fn anchor(&self, element: &mut Element<'_, '_>) -> HandlerResult {
        let Some(link) = self.target(element, "href") else {
            let raw = decode_html_entities(&element.get_attribute("href").unwrap_or_default());
            if let Some(inside) = self.source.as_ref().and_then(|source| section_of(source, &raw)) {
                element.set_attribute("href", &format!("#{}", encode_uri_component(&inside)))?;
            }
            return Ok(());
        };
        if nfc(&link.path) == self.own {
            element.set_attribute("href", &format!("#{}", encode_uri_component(link.fragment.as_deref().unwrap_or_default())))?;
            return Ok(());
        }
        element.set_attribute("href", &view_href(&link.path, link.fragment.as_deref()))?;
        match self.title_of(&link.path) {
            None => element.set_attribute("data-link-missing", &escape_ampersand(&link.path))?,
            Some(title) => element.set_attribute("data-link-title", &escape_ampersand(&title))?,
        }
        Ok(())
    }

    fn open_heading(&self, element: &mut Element<'_, '_>) -> HandlerResult {
        self.headings.set(self.headings.get() + 1);
        if self.skipped.get() > 0 || self.outline.borrow().len() >= OUTLINE_MAX {
            return Ok(());
        }
        let level = i64::from(element.tag_name().as_bytes()[1] - b'0');
        let mut anchor = decode_html_entities(&element.get_attribute("id").unwrap_or_default());
        if anchor.is_empty() {
            anchor = format!("{HEADING_ID_PREFIX}{}", self.headings.get());
            element.set_attribute("id", &anchor)?;
        }
        let buffer = Buffer::default();
        let (heading, outline, own) = (self.heading.clone(), self.outline.clone(), buffer.clone());
        let entered = at_end(element, move || {
            if heading.borrow().as_ref().is_some_and(|open| Rc::ptr_eq(open, &own)) {
                heading.take();
            }
            let decoded = decode_html_entities(&own.borrow());
            let spaced = re!(r"(?-u:\s)+").replace_all(&decoded, " ");
            let text = trim_whitespaces_and_newlines(&spaced);
            if !text.is_empty() {
                outline.borrow_mut().push(WikiOutlineItem { level, text: text.to_owned(), anchor });
            }
        });
        if entered {
            self.heading.replace(Some(buffer));
        }
        Ok(())
    }
}

pub fn html_for_view(index: &WikiIndex, page_id: &str, html: &str) -> Result<WikiHtmlView> {
    let view = View {
        index,
        page_id,
        own: nfc(page_id),
        source: self_reference(html)?,
        budget: Cell::new(WIKI_HTML_IMAGE_BUDGET_BYTES),
        titles: RefCell::default(),
        styled: Cell::default(),
        headings: Cell::default(),
        skipped: Rc::default(),
        outline: Rc::default(),
        heading: Rc::default(),
    };
    let handlers = vec![
        element!("style", |_| {
            view.styled.set(true);
            Ok(())
        }),
        element!(OUTLINE_SKIPPED, |element| {
            view.skip(element);
            Ok(())
        }),
        element!("link[href]", |element| {
            view.link(element);
            Ok(())
        }),
        element!("img[src]", |element| {
            view.image(element);
            Ok(())
        }),
        element!("a[href]", |element| view.anchor(element)),
        element!(HEADINGS, |element| view.open_heading(element)),
        text_in!(HEADINGS, |chunk| {
            if let Some(heading) = &*view.heading.borrow() {
                heading.borrow_mut().push_str(chunk.as_str());
            }
            Ok(())
        }),
    ];
    let html = rewrite(html, handlers)?;
    let outline = view.outline.take();
    Ok(WikiHtmlView { html, outline, html_plain: (!view.styled.get()).then_some(true) })
}

type Handlers<'h> = Vec<(std::borrow::Cow<'h, lol_html::Selector>, lol_html::ElementContentHandlers<'h>)>;

fn rewrite<'h>(html: &str, handlers: Handlers<'h>) -> Result<String> {
    let settings = handlers.into_iter().fold(RewriteStrSettings::new().with_strict(false), RewriteStrSettings::append_element_content_handler);
    rewrite_str(html, settings).map_err(|error| err!("{error}"))
}

struct SelfReference {
    page: String,
    root: String,
    ids: HashSet<String>,
}

fn self_reference(html: &str) -> Result<Option<SelfReference>> {
    if !regex::js(r#"<meta[^>]+name\s*=\s*["']?url["'\s>]|rel\s*=\s*["']?canonical"#, "i").test(html) {
        return Ok(None);
    }
    let page: RefCell<Option<String>> = RefCell::default();
    let mut ids = HashSet::new();
    let remember = |element: &Element<'_, '_>, attribute: &str| {
        let mut page = page.borrow_mut();
        if page.is_none() {
            *page = element.get_attribute(attribute).and_then(|raw| page_key(&decode_html_entities(&raw)));
        }
    };
    let handlers = vec![
        element!("meta[name][content]", |element| {
            if text::trim(&element.get_attribute("name").unwrap_or_default()).to_lowercase() == "url" {
                remember(element, "content");
            }
            Ok(())
        }),
        element!("link[rel][href]", |element| {
            if has_token(element, "rel", "canonical") {
                remember(element, "href");
            }
            Ok(())
        }),
        element!("[id], a[name]", |element| {
            if let Some(id) = element.get_attribute("id").or_else(|| element.get_attribute("name")) {
                ids.insert(decode_html_entities(&id));
            }
            Ok(())
        }),
    ];
    rewrite(html, handlers)?;
    Ok(page.take().map(|page| SelfReference { root: page.split('/').next().unwrap_or_default().to_owned(), page, ids }))
}

fn page_key(url: &str) -> Option<String> {
    let parsed = Url::parse(text::trim(url)).ok().filter(|url| matches!(url.scheme(), "https" | "http"))?;
    let port = parsed.port().map(|port| format!(":{port}")).unwrap_or_default();
    let path = parsed.path().strip_suffix('/').unwrap_or(parsed.path());
    let search = parsed.query().filter(|query| !query.is_empty()).map(|query| format!("?{query}")).unwrap_or_default();
    Some(format!("{}{port}{path}{search}", parsed.host_str()?))
}

fn section_of(own: &SelfReference, href: &str) -> Option<String> {
    let (page, raw) = href.split_once('#')?;
    let page = page_key(page)?;
    if page != own.page && page != own.root {
        return None;
    }
    let section = decode_uri_component(raw);
    [section.as_deref(), Some(raw)].into_iter().flatten().find(|section| own.ids.contains(*section)).map(str::to_owned)
}

fn link_title(index: &WikiIndex, path: &str) -> Option<String> {
    if let Some(existing) = index.resolve_existing(path) {
        return Some(index.page(&existing).map_or_else(|| last_path_component(&existing).to_owned(), |page| page.title));
    }
    index.file_path(path).filter(|file| Path::new(file).exists()).map(|_| last_path_component(path).to_owned())
}

fn stylesheet(index: &WikiIndex, id: &str) -> Option<String> {
    if path_extension(id).to_lowercase() != "css" {
        return None;
    }
    let path = index.file_path(id)?;
    if std::fs::metadata(&path).ok()?.len() > STYLESHEET_MAX_BYTES {
        return None;
    }
    sys::read_text(&path).ok()
}
