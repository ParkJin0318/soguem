use std::cell::OnceCell;
use std::path::Path;
use std::rc::Rc;

use indexmap::IndexSet;
use jskit::re;
use jskit::regex::RegexExt;
use jskit::rt::LocalFuture;
use server_data::{WikiGraphFilter, WikiIndex, parse_document};
use shared_base::{deleting_path_extension, nfc, split_omitting_empty, swift_compare, t, trim_whitespaces};
use shared_content::wiki::{
    WIKI_HREF_PREFIX, WikiTarget, code_segments, normalize, normalize_from_root, rendered_url_string, rewrite_destination, stem_key, target_from_rendered,
    wiki_document_format, wiki_file_kind, wikilink_target,
};
use shared_protocol::{WikiLinkResolution, WikiPageRef};

use crate::uri::decode_uri_component;

pub type WikilinkResolver = Box<dyn Fn(&str) -> Option<String>>;

pub fn rewrite_for_view(markdown: &str, page_path: &str, resolve_wikilink: &dyn Fn(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut in_fence = false;
    for (at, line) in markdown.split('\n').enumerate() {
        if at > 0 {
            out.push('\n');
        }
        let fence = trim_whitespaces(line).starts_with("```");
        if fence {
            in_fence = !in_fence;
        }
        if fence || in_fence {
            out.push_str(line);
            continue;
        }
        for (segment, is_code) in code_segments(line) {
            if is_code {
                out.push_str(segment);
            } else {
                out.push_str(&rewrite_segment(segment, page_path, resolve_wikilink));
            }
        }
    }
    out
}

fn rewrite_segment(segment: &str, page_path: &str, resolve_wikilink: &dyn Fn(&str) -> Option<String>) -> String {
    let (held, images) = hold_images(segment, page_path);
    let rewritten = rewrite_wikilinks(&rewrite_links(&held, page_path), resolve_wikilink);
    if images.is_empty() {
        return rewritten;
    }
    re!(r"\u{E000}([0-9]+)\u{E001}")
        .replace_with(&rewritten, |found| found[1].parse::<usize>().ok().and_then(|index| images.get(index)).cloned().unwrap_or_default())
}

const HOLD_OPEN: char = '\u{E000}';
const HOLD_CLOSE: char = '\u{E001}';

const IMAGE_ALT_MAX: usize = 500;
const IMAGE_DESTINATION_MAX: usize = 1000;

fn unit(ch: char) -> u16 {
    ch as u16
}

fn hold_images(segment: &str, page_path: &str) -> (String, Vec<String>) {
    let mut held = Vec::new();
    if !segment.contains("![") || segment.contains([HOLD_OPEN, HOLD_CLOSE]) {
        return (segment.to_owned(), held);
    }
    let units: Vec<u16> = segment.encode_utf16().collect();
    let text = |from: usize, to: usize| String::from_utf16_lossy(&units[from..to]);
    let mut out = String::with_capacity(segment.len());
    let mut index = 0;
    while let Some(found) = units[index..].windows(2).position(|pair| pair == [unit('!'), unit('[')]) {
        let start = index + found;
        let Some(image) = image_at(&units, start) else {
            out.push_str(&text(index, start + 2));
            index = start + 2;
            continue;
        };
        out.push_str(&text(index, start));
        out.push_str(&format!("{HOLD_OPEN}{}{HOLD_CLOSE}", held.len()));
        held.push(match image_destination(&text(image.alt_end + 2, image.end - 1), page_path) {
            Some(destination) => format!("![{}]({destination})", text(start + 2, image.alt_end)),
            None => text(start, image.end),
        });
        index = image.end;
    }
    out.push_str(&text(index, units.len()));
    (out, held)
}

struct ImageSpan {
    alt_end: usize,
    end: usize,
}

fn image_at(units: &[u16], start: usize) -> Option<ImageSpan> {
    let is = |at: usize, ch: char| units.get(at) == Some(&unit(ch));
    let mut depth = 0;
    let mut alt_end = start + 2;
    let alt_limit = units.len().min(alt_end + IMAGE_ALT_MAX + 1);
    while alt_end < alt_limit {
        if is(alt_end, '\\') {
            alt_end += 1;
        } else if is(alt_end, '[') {
            depth += 1;
        } else if is(alt_end, ']') {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
        alt_end += 1;
    }
    if alt_end >= alt_limit || !is(alt_end + 1, '(') {
        return None;
    }
    let open = alt_end + 2;
    let limit = units.len().min(open + IMAGE_DESTINATION_MAX + 1);
    let mut parens = 0;
    let mut quote: Option<u16> = None;
    let mut index = open;
    while index < limit {
        let ch = units[index];
        if ch == unit('\\') {
            index += 1;
        } else if let Some(open_quote) = quote {
            if ch == open_quote {
                quote = None;
            }
        } else if (ch == unit('"') || ch == unit('\'')) && (is(index - 1, ' ') || is(index - 1, '\t')) {
            quote = Some(ch);
        } else if ch == unit('(') {
            parens += 1;
        } else if ch == unit(')') {
            if parens == 0 {
                return Some(ImageSpan { alt_end, end: index + 1 });
            }
            parens -= 1;
        }
        index += 1;
    }
    None
}

fn image_destination(raw: &str, page_path: &str) -> Option<String> {
    let trimmed = trim_whitespaces(raw);
    let (path, title) = if let Some(inner) = trimmed.strip_prefix('<') {
        let (path, title) = inner.split_once('>')?;
        (path, trim_whitespaces(title))
    } else {
        match re!(r#"^([^\n\r\u{2028}\u{2029}]*?)[ \t]+("[^"]*"|'[^']*')$"#).captures(trimmed).ok().flatten() {
            Some(quoted) => (trim_whitespaces(quoted.get(1)?.as_str()), quoted.get(2)?.as_str()),
            None => (trimmed, ""),
        }
    };
    if path.is_empty() || path.starts_with('#') || path.starts_with("//") || re!("^[A-Za-z][A-Za-z0-9+.-]*:").test(path) {
        return None;
    }
    let decoded = decode_uri_component(path).unwrap_or_else(|| path.to_owned());
    let resolved = if decoded.starts_with('/') { normalize_from_root(&decoded) } else { normalize(&decoded, page_path) };
    let href = view_href(&resolved, None);
    Some(if title.is_empty() { href } else { format!("{href} {title}") })
}

fn rewrite_links(segment: &str, page_path: &str) -> String {
    re!(r"(!?)\[[^\]]*\]\(([^)]*)\)").replace_with(segment, |link| {
        let whole = &link[0];
        if &link[1] == "!" {
            return whole.to_owned();
        }
        let destination = &link[2];
        let Some(rewritten) = rewrite_destination(destination, page_path) else { return whole.to_owned() };
        let (url, title) = rewritten.split_at(rewritten.find(' ').unwrap_or(rewritten.len()));
        let before = &whole[..whole.len() - 1 - destination.len()];
        format!("{before}#{}{title})", url.replace('(', "%28"))
    })
}

fn rewrite_wikilinks(segment: &str, resolve: &dyn Fn(&str) -> Option<String>) -> String {
    re!(r"!?\[\[([^\]\n]+)\]\]").replace_with(segment, |link| {
        let inner = link[1].replace("\\|", "|");
        let Some(target) = wikilink_target(&inner) else { return link[0].to_owned() };
        let (body, alias) = match re!(r"\\?\|").find(&inner).ok().flatten() {
            Some(pipe) => (&inner[..pipe.start()], &inner[pipe.end()..]),
            None => (inner.as_str(), ""),
        };
        let (body, alias) = (trim_whitespaces(body), trim_whitespaces(alias));
        let fragment = body.split_once('#').map(|(_, fragment)| fragment).filter(|fragment| !fragment.is_empty() && !fragment.starts_with('^'));
        let path = resolve(&target).unwrap_or_else(|| format!("{target}.md"));
        let label = if alias.is_empty() { body } else { alias }.replace('[', "\\[");
        format!("[{label}]({})", view_href(&path, fragment))
    })
}

pub fn view_href(path: &str, fragment: Option<&str>) -> String {
    format!("#{}", rendered_url_string(path, fragment)).replace('(', "%28").replace(')', "%29")
}

fn graph_neighbours(index: &WikiIndex, source: &str) -> Vec<String> {
    let graph = index.graph(None, false, &WikiGraphFilter::default());
    let key = nfc(source);
    let Some(own) = graph.nodes.iter().position(|node| node.id == key) else { return Vec::new() };
    let own = own as i64;
    graph
        .edges
        .iter()
        .filter_map(|edge| match () {
            () if edge.source == own => Some(edge.target),
            () if edge.target == own => Some(edge.source),
            () => None,
        })
        .map(|at| graph.nodes[at as usize].id.clone())
        .collect()
}

pub fn wikilink_resolver(index: &Rc<WikiIndex>, source: &str) -> WikilinkResolver {
    let neighbours: OnceCell<Vec<String>> = OnceCell::new();
    let index = index.clone();
    let source = source.to_owned();
    let mut source_dirs: Vec<String> = split_omitting_empty(&source, "/").into_iter().map(str::to_owned).collect();
    source_dirs.pop();
    Box::new(move |raw| {
        let target = nfc(raw);
        let page = format!("{target}.md");
        for candidate in [&target, &page, &normalize(&page, &source)] {
            if let Some(page) = index.page(candidate) {
                return Some(page.id);
            }
        }
        let stem = stem_key(&target);
        let rank = |id: &str| {
            let parts = split_omitting_empty(id, "/");
            let folders = parts.len().saturating_sub(1);
            let shared = parts[..folders].iter().zip(&source_dirs).take_while(|(part, dir)| *part == dir).count();
            (std::cmp::Reverse(shared), parts.len())
        };
        neighbours
            .get_or_init(|| graph_neighbours(&index, &source))
            .iter()
            .filter(|id| stem_key(deleting_path_extension(id)) == stem)
            .min_by(|left, right| rank(left).cmp(&rank(right)).then_with(|| swift_compare(left, right)))
            .cloned()
    })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutgoingLinks {
    pub outgoing: Vec<WikiPageRef>,
    pub broken: Vec<String>,
}

pub fn outgoing_links(index: &Rc<WikiIndex>, page_id: &str, text: &str) -> OutgoingLinks {
    let parsed = parse_document(text, page_id);
    let resolve = wikilink_resolver(index, page_id);
    let mut seen = IndexSet::from([nfc(page_id)]);
    let mut broken: IndexSet<String> = IndexSet::new();
    let mut outgoing = Vec::new();
    let mut add_page = |id: String| {
        if seen.contains(&id) {
            return;
        }
        if let Some(page) = index.page(&id) {
            outgoing.push(WikiPageRef { id: page.id, title: page.title });
        }
        seen.insert(id);
    };
    for link in parsed.links {
        if let Some(existing) = index.resolve_existing(&link) {
            add_page(existing);
        } else if !index.file_path(&link).is_some_and(|path| Path::new(&path).exists()) {
            broken.insert(link);
        }
    }
    for target in parsed.wikilinks {
        match resolve(&target) {
            Some(resolved) => add_page(resolved),
            None => {
                broken.insert(target);
            }
        }
    }
    OutgoingLinks { outgoing, broken: broken.into_iter().collect() }
}

pub async fn classify_link(index: &WikiIndex, from: &str, href: &str, refresh: impl FnOnce() -> LocalFuture<()>) -> WikiLinkResolution {
    let Some(WikiTarget { path: target, fragment }) = link_target(from, href) else { return WikiLinkResolution::External };
    let page = |id: String| WikiLinkResolution::Page { id, fragment };
    let broken = || WikiLinkResolution::Broken { message: t!("Link target not found: {path}", path = target.clone()) };
    if let Some(existing) = index.resolve_existing(&target) {
        return page(existing);
    }
    let Some(path) = index.file_path(&target) else { return broken() };
    let Ok(stats) = std::fs::metadata(&path) else { return broken() };
    if stats.is_dir() {
        return WikiLinkResolution::Reveal { path };
    }
    if wiki_file_kind(&path).is_some() {
        return index.page_id(&path).map_or_else(broken, page);
    }
    if wiki_document_format(&path).is_none() {
        return WikiLinkResolution::Open { path };
    }
    refresh().await;
    index.resolve_existing(&target).map_or_else(broken, page)
}

pub fn link_target(from: &str, href: &str) -> Option<WikiTarget> {
    let rendered = if href.starts_with(WIKI_HREF_PREFIX) { &href[1..] } else { href };
    target_from_rendered(rendered).or_else(|| {
        let rewritten = rewrite_destination(href, from)?;
        target_from_rendered(rewritten.split([' ', '\t']).next()?)
    })
}
