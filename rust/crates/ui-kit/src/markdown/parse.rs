use comrak::nodes::{ListType, Node, NodeValue, Sourcepos, TableAlignment};
use comrak::{Arena, Options};
use indexmap::IndexMap;
use shared_base::t;

use super::autolink::{Piece, bare_end, is_mark, linked};
use super::mask::{Mask, identifier, masked};
use crate::markdown_html::{HtmlElement, HtmlNode, nests_too_deep};

fn element(tag: &'static str, attributes: Vec<(&'static str, String)>, children: Vec<HtmlNode>) -> HtmlNode {
    HtmlNode::Element(HtmlElement { tag, attributes, children })
}

fn text_node(value: impl Into<String>) -> HtmlNode {
    HtmlNode::Text(value.into())
}

fn is_tag(node: &HtmlNode, tag: &str) -> bool {
    matches!(node, HtmlNode::Element(element) if element.tag == tag)
}

fn wrapped(nodes: Vec<HtmlNode>, loose: bool) -> Vec<HtmlNode> {
    let mut out = Vec::with_capacity(nodes.len() * 2 + 1);
    let count = nodes.len();
    if loose {
        out.push(text_node("\n"));
    }
    for (at, node) in nodes.into_iter().enumerate() {
        if at > 0 {
            out.push(text_node("\n"));
        }
        out.push(node);
    }
    if loose && count > 0 {
        out.push(text_node("\n"));
    }
    out
}

fn trim_lines(value: &str) -> String {
    let count = value.split('\n').count();
    let lines = value.split('\n').enumerate().map(|(at, line)| {
        let line = if at > 0 { line.trim_start_matches([' ', '\t']) } else { line };
        if at + 1 < count { line.trim_end_matches([' ', '\t']) } else { line }
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn is_plain_in_address(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '!' | '#' | '$' | '&'..=';' | '=' | '?' | '@' | '_' | '~')
}

pub(crate) fn normalize_uri(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let bytes = value.as_bytes();
    for (at, character) in value.char_indices() {
        let is_escape = character == '%' && bytes.get(at + 1..at + 3).is_some_and(|next| next.iter().all(u8::is_ascii_alphanumeric));
        if is_escape || is_plain_in_address(character) {
            out.push(character);
        } else {
            let mut buffer = [0; 4];
            for byte in character.encode_utf8(&mut buffer).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    out
}

fn is_unfinished(block_type: u8, html: &str) -> bool {
    match block_type {
        1 => {
            let html = html.to_ascii_lowercase();
            ["</pre>", "</script>", "</style>", "</textarea>"].iter().all(|end| !html.contains(end))
        }
        2 => !html.contains("-->"),
        3 => !html.contains("?>"),
        4 => !html.contains('>'),
        5 => !html.contains("]]>"),
        _ => false,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Space,
    Mark,
    Other,
}

enum Inline {
    Text(String),
    Break,
    Node(HtmlNode),
}

fn bare_mail(link: Node<'_>, url: &str) -> Option<String> {
    let label = link.first_child().filter(|only| only.next_sibling().is_none())?;
    let NodeValue::Text(label) = &label.data().value else { return None };
    let scheme = url.strip_suffix(label.as_ref())?;
    let is_mail = scheme == "mailto:" || (scheme.is_empty() && ["mailto:", "xmpp:"].iter().any(|scheme| label.starts_with(scheme)));
    is_mail.then(|| label.to_string())
}

fn push_text(out: &mut Vec<Inline>, value: &str) {
    match out.last_mut() {
        _ if value.is_empty() => {}
        Some(Inline::Text(own)) => own.push_str(value),
        _ => out.push(Inline::Text(value.to_owned())),
    }
}

struct Builder<'a> {
    lines: Vec<&'a str>,
    returns: Vec<bool>,
    mask: Mask,
    definitions: IndexMap<String, Node<'a>>,
    order: Vec<String>,
    counts: IndexMap<String, usize>,
}

impl<'a> Builder<'a> {
    fn collect_definitions(&mut self, node: Node<'a>) {
        for child in node.children() {
            if let NodeValue::FootnoteDefinition(definition) = &child.data().value {
                self.definitions.entry(identifier(&self.mask.unmasked(&definition.name))).or_insert(child);
            }
            self.collect_definitions(child);
        }
    }

    fn blocks(&mut self, parent: Node<'a>) -> Vec<HtmlNode> {
        parent.children().filter_map(|child| self.block(child)).collect()
    }

    fn block(&mut self, node: Node<'a>) -> Option<HtmlNode> {
        let data = node.data();
        Some(match &data.value {
            NodeValue::Paragraph => element("p", Vec::new(), self.inlines(node, false)),
            NodeValue::Heading(heading) => {
                let tag = ["h1", "h2", "h3", "h4", "h5", "h6"][usize::from(heading.level.clamp(1, 6)) - 1];
                element(tag, Vec::new(), self.inlines(node, false))
            }
            NodeValue::ThematicBreak(_) => element("hr", Vec::new(), Vec::new()),
            NodeValue::BlockQuote => element("blockquote", Vec::new(), wrapped(self.blocks(node), true)),
            NodeValue::CodeBlock(code) => {
                let body = self.mask.unmasked(&code.literal);
                let has_return = self.returns.get(data.sourcepos.start.line).is_some_and(|has_return| *has_return);
                let mut body = body.strip_suffix('\n').unwrap_or(&body);
                if code.fenced && !code.closed && self.has_text_after(data.sourcepos.end.line) {
                    body = body.strip_suffix('\n').unwrap_or(body);
                }
                let info = self.mask.unmasked(&code.info);
                let language = info.split([' ', '\t']).find(|language| !language.is_empty()).map(|language| ("class", format!("language-{language}")));
                let body = if body.is_empty() { String::new() } else { format!("{body}\n") };
                let body = body.strip_prefix('\n').filter(|_| code.fenced && !has_return).unwrap_or(&body).to_owned();
                element("pre", Vec::new(), vec![element("code", language.into_iter().collect(), vec![text_node(body)])])
            }
            NodeValue::HtmlBlock(html) if self.mask.is_break(&html.literal) => return None,
            NodeValue::HtmlBlock(html) => {
                let value = self.mask.unmasked(&html.literal);
                let end = data.sourcepos.end.line;
                let runs_out = is_unfinished(html.block_type, &value) && end < self.lines.len() && !self.has_text_after(end);
                HtmlNode::Raw(if runs_out { value } else { value.strip_suffix('\n').unwrap_or(&value).to_owned() })
            }
            NodeValue::List(list) => {
                let is_loose = !list.tight;
                let mut attributes = Vec::new();
                let tag = match list.list_type {
                    ListType::Ordered => "ol",
                    ListType::Bullet => "ul",
                };
                if tag == "ol" && list.start != 1 {
                    attributes.push(("start", list.start.to_string()));
                }
                let items: Vec<HtmlNode> = node.children().map(|item| self.item(item, is_loose)).collect();
                if items.iter().any(|item| matches!(item, HtmlNode::Element(item) if item.attribute("class").is_some())) {
                    attributes.push(("class", "contains-task-list".to_owned()));
                }
                element(tag, attributes, wrapped(items, true))
            }
            NodeValue::Table(table) => {
                let mut rows: Vec<HtmlNode> = node.children().enumerate().map(|(at, row)| self.row(row, at == 0, &table.alignments)).collect();
                let body = rows.split_off(1.min(rows.len()));
                let mut parts = Vec::new();
                if !rows.is_empty() {
                    parts.push(element("thead", Vec::new(), wrapped(rows, true)));
                }
                if !body.is_empty() {
                    parts.push(element("tbody", Vec::new(), wrapped(body, true)));
                }
                element("table", Vec::new(), wrapped(parts, true))
            }
            _ => return None,
        })
    }

    fn row(&mut self, row: Node<'a>, is_head: bool, alignments: &[TableAlignment]) -> HtmlNode {
        let tag = if is_head { "th" } else { "td" };
        let mut cells = row.children();
        let cells = alignments
            .iter()
            .map(|alignment| {
                let align = match alignment {
                    TableAlignment::None => None,
                    TableAlignment::Left => Some("left"),
                    TableAlignment::Center => Some("center"),
                    TableAlignment::Right => Some("right"),
                };
                let children = cells.next().map(|cell| self.inlines(cell, false)).unwrap_or_default();
                element(tag, align.map(|align| ("align", align.to_owned())).into_iter().collect(), children)
            })
            .collect();
        element("tr", Vec::new(), wrapped(cells, true))
    }

    fn item(&mut self, item: Node<'a>, is_loose: bool) -> HtmlNode {
        let data = item.data();
        let mut results = self.blocks(item);
        let mut attributes = Vec::new();
        if let NodeValue::TaskItem(task) = &data.value {
            let has_text = item.first_child().is_some_and(|first| {
                let first = first.data();
                matches!(first.value, NodeValue::Paragraph) && first.sourcepos.start.line == data.sourcepos.start.line
            });
            if has_text {
                if !results.first().is_some_and(|first| is_tag(first, "p")) {
                    results.insert(0, element("p", Vec::new(), Vec::new()));
                }
                if let Some(HtmlNode::Element(paragraph)) = results.first_mut() {
                    let has_return = self.returns.get(data.sourcepos.start.line - 1).is_some_and(|has_return| *has_return);
                    if let Some(HtmlNode::Text(head)) = paragraph.children.first_mut()
                        && head.starts_with('\n')
                        && !has_return
                    {
                        head.remove(0);
                    }
                    if !paragraph.children.is_empty() {
                        paragraph.children.insert(0, text_node(" "));
                    }
                    let mut checkbox = vec![("type", "checkbox".to_owned())];
                    if task.symbol.is_some() {
                        checkbox.push(("checked", String::new()));
                    }
                    checkbox.push(("disabled", String::new()));
                    paragraph.children.insert(0, element("input", checkbox, Vec::new()));
                }
                attributes.push(("class", "task-list-item".to_owned()));
            } else {
                let mark = task.symbol.unwrap_or(' ');
                results.insert(0, element("p", Vec::new(), vec![text_node(format!("[{mark}]"))]));
            }
        }
        let mut children = Vec::new();
        let tail_is_paragraph = results.last().map(|tail| is_tag(tail, "p"));
        for (at, child) in results.into_iter().enumerate() {
            let is_paragraph = is_tag(&child, "p");
            if is_loose || at != 0 || !is_paragraph {
                children.push(text_node("\n"));
            }
            match child {
                HtmlNode::Element(paragraph) if is_paragraph && !is_loose => children.extend(paragraph.children),
                child => children.push(child),
            }
        }
        if tail_is_paragraph.is_some_and(|is_paragraph| is_loose || !is_paragraph) {
            children.push(text_node("\n"));
        }
        element("li", attributes, children)
    }

    fn has_text_after(&self, line: usize) -> bool {
        self.lines.iter().skip(line).any(|line| !line.trim().is_empty())
    }

    fn source_at(&self, line: usize, column: usize) -> Option<&'a str> {
        self.lines.get(line.checked_sub(1)?)?.get(column.checked_sub(1)?..)
    }

    fn kind(&self, character: Option<char>) -> Kind {
        match character {
            None => Kind::Space,
            Some(character) if character.is_whitespace() => Kind::Space,
            Some(character) if character.len_utf16() == 1 && !self.mask.is_filler(character) && is_mark(character) => Kind::Mark,
            Some(_) => Kind::Other,
        }
    }

    fn is_struck(&self, place: Sourcepos) -> bool {
        let sides = |line: usize, column: usize| -> Option<(Kind, Kind)> {
            let after = self.source_at(line, column)?.strip_prefix("~~")?;
            let before = self.lines.get(line - 1)?.get(..column - 1)?;
            Some((self.kind(before.chars().next_back()), self.kind(after.chars().next())))
        };
        let opens =
            sides(place.start.line, place.start.column).is_none_or(|(before, after)| after == Kind::Other || (after == Kind::Mark && before != Kind::Other));
        let closes = place
            .end
            .column
            .checked_sub(1)
            .and_then(|column| sides(place.end.line, column))
            .is_none_or(|(before, after)| before == Kind::Other || (before == Kind::Mark && after != Kind::Other));
        opens && closes
    }

    fn inlines(&mut self, parent: Node<'a>, in_link: bool) -> Vec<HtmlNode> {
        let mut pieces = Vec::new();
        self.collect_inlines(parent, in_link, &mut pieces);
        let mark = {
            let data = parent.data();
            let is_emphasis = matches!(data.value, NodeValue::Emph(_) | NodeValue::Strong(_) | NodeValue::Strikethrough(_));
            let mark = is_emphasis.then(|| self.source_at(data.sourcepos.start.line, data.sourcepos.start.column).and_then(|source| source.chars().next()));
            mark.map(|mark| mark.unwrap_or('*'))
        };
        let count = pieces.len();
        let mut out = Vec::new();
        let mut is_after_break = false;
        for (at, piece) in pieces.into_iter().enumerate() {
            match piece {
                Inline::Text(value) => {
                    let value = self.mask.unmasked(&value);
                    let before = match out.last() {
                        None => mark,
                        Some(_) if is_after_break => Some('\n'),
                        Some(HtmlNode::Element(before)) if matches!(before.tag, "em" | "strong" | "del") => Some('*'),
                        Some(_) => Some('>'),
                    };
                    let links = if in_link { vec![Piece::Text(value)] } else { linked(&value, before, mark.filter(|_| at + 1 == count)) };
                    for link in links {
                        out.push(match link {
                            Piece::Text(value) => {
                                let value = if is_after_break { value.trim_start_matches([' ', '\t', '\n']) } else { &value };
                                text_node(trim_lines(value))
                            }
                            Piece::Link { url, text } => element("a", vec![("href", normalize_uri(&url))], vec![text_node(text)]),
                        });
                        is_after_break = false;
                    }
                }
                Inline::Break => {
                    out.push(element("br", Vec::new(), Vec::new()));
                    out.push(text_node("\n"));
                    is_after_break = true;
                }
                Inline::Node(node) => {
                    out.push(node);
                    is_after_break = false;
                }
            }
        }
        out
    }

    fn collect_inlines(&mut self, parent: Node<'a>, in_link: bool, out: &mut Vec<Inline>) {
        for node in parent.children() {
            let data = node.data();
            match &data.value {
                NodeValue::Text(value) => push_text(out, value),
                NodeValue::SoftBreak => push_text(out, "\n"),
                NodeValue::LineBreak => out.push(Inline::Break),
                NodeValue::Code(code) => {
                    let value = self.mask.unmasked(&code.literal).replace('\n', " ");
                    out.push(Inline::Node(element("code", Vec::new(), vec![text_node(value)])));
                }
                NodeValue::HtmlInline(html) => out.push(Inline::Node(HtmlNode::Raw(self.mask.unmasked(html)))),
                NodeValue::Emph(_) => out.push(Inline::Node(element("em", Vec::new(), self.inlines(node, in_link)))),
                NodeValue::Strong(_) => out.push(Inline::Node(element("strong", Vec::new(), self.inlines(node, in_link)))),
                NodeValue::Strikethrough(_) if self.is_struck(data.sourcepos) => {
                    out.push(Inline::Node(element("del", Vec::new(), self.inlines(node, in_link))));
                }
                NodeValue::Strikethrough(_) => {
                    push_text(out, "~~");
                    self.collect_inlines(node, in_link, out);
                    push_text(out, "~~");
                }
                NodeValue::Link(link) => self.link(node, &link.url, &link.title, data.sourcepos, out),
                NodeValue::Image(image) => {
                    let mut alt = String::new();
                    self.collect_alt(node, &mut alt);
                    let mut attributes = vec![("src", normalize_uri(&self.mask.unmasked(&image.url))), ("alt", alt)];
                    if !image.title.is_empty() {
                        attributes.push(("title", self.mask.unmasked(&image.title)));
                    }
                    out.push(Inline::Node(element("img", attributes, Vec::new())));
                }
                NodeValue::FootnoteReference(reference) => {
                    let reference = self.footnote_reference(&reference.name);
                    out.push(Inline::Node(reference));
                }
                _ => self.collect_inlines(node, in_link, out),
            }
        }
    }

    fn link(&mut self, node: Node<'a>, url: &str, title: &str, place: Sourcepos, out: &mut Vec<Inline>) {
        let source = self.source_at(place.start.line, place.start.column).unwrap_or_default();
        if let Some(raw) = source.strip_prefix('<').and_then(|source| source.split_once('>')).map(|(raw, _)| self.mask.unmasked(raw)) {
            let scheme = if url.starts_with("mailto:") && !raw.starts_with("mailto:") { "mailto:" } else { "" };
            return out.push(Inline::Node(element("a", vec![("href", normalize_uri(&format!("{scheme}{raw}")))], vec![text_node(raw)])));
        }
        if let Some(label) = bare_mail(node, url).filter(|_| title.is_empty() && !source.starts_with('[')) {
            return push_text(out, &label);
        }
        let is_bare = match node.first_child().map(|only| only.data().value.clone()) {
            Some(NodeValue::Text(label)) => {
                title.is_empty()
                    && !label.starts_with('[')
                    && node.first_child().is_some_and(|only| only.next_sibling().is_none())
                    && url.ends_with(label.as_ref())
                    && source.starts_with(label.as_ref())
            }
            _ => false,
        };
        if is_bare && url.get(..4).is_some_and(|scheme| scheme.eq_ignore_ascii_case("ftp:")) {
            return push_text(out, url);
        }
        let mut attributes = Vec::new();
        if is_bare {
            let letters: Vec<(usize, char)> = source.char_indices().filter(|(_, letter)| !self.mask.is_added(*letter)).collect();
            let plain: Vec<char> = letters.iter().map(|(_, letter)| self.mask.original(*letter)).collect();
            let label = url.strip_prefix("http://").filter(|label| source.starts_with(label)).unwrap_or(url);
            let Some(end) = bare_end(&plain) else {
                return push_text(out, label);
            };
            let end = letters[..end].last().map_or(0, |(at, letter)| at + letter.len_utf8());
            let (label, rest) = label.split_at(end.min(label.len()));
            attributes.push(("href", normalize_uri(&self.mask.unmasked(&url[..url.len() - rest.len()]))));
            out.push(Inline::Node(element("a", attributes, vec![text_node(self.mask.unmasked(label))])));
            return push_text(out, rest);
        }
        attributes.push(("href", normalize_uri(&self.mask.unmasked(url))));
        if !title.is_empty() {
            attributes.push(("title", self.mask.unmasked(title)));
        }
        let children = self.inlines(node, true);
        out.push(Inline::Node(element("a", attributes, children)));
    }

    fn collect_alt(&self, node: Node<'a>, out: &mut String) {
        for child in node.children() {
            match &child.data().value {
                NodeValue::Text(value) => out.push_str(&self.mask.unmasked(value)),
                NodeValue::Code(code) => out.push_str(&self.mask.unmasked(&code.literal)),
                NodeValue::HtmlInline(html) => out.push_str(&self.mask.unmasked(html)),
                NodeValue::SoftBreak => out.push('\n'),
                _ => self.collect_alt(child, out),
            }
        }
    }

    fn footnote_reference(&mut self, name: &str) -> HtmlNode {
        let id = identifier(&self.mask.unmasked(name));
        let safe = normalize_uri(&id.to_lowercase());
        let number = match self.order.iter().position(|own| *own == id) {
            Some(at) => at + 1,
            None => {
                self.order.push(id.clone());
                self.order.len()
            }
        };
        let count = self.counts.entry(id).or_insert(0);
        *count += 1;
        let again = if *count > 1 { format!("-{count}") } else { String::new() };
        let link = element(
            "a",
            vec![
                ("href", format!("#fn-{safe}")),
                ("id", format!("fnref-{safe}{again}")),
                ("data-footnote-ref", String::new()),
                ("aria-describedby", "footnote-label".to_owned()),
            ],
            vec![text_node(number.to_string())],
        );
        element("sup", Vec::new(), vec![link])
    }

    fn footnotes(&mut self) -> Option<HtmlNode> {
        let mut contents = Vec::new();
        let mut at = 0;
        while let Some(id) = self.order.get(at).cloned() {
            if let Some(definition) = self.definitions.get(&id).copied() {
                contents.push((at + 1, id, self.blocks(definition)));
            }
            at += 1;
        }
        if contents.is_empty() {
            return None;
        }
        let items = contents.into_iter().map(|(number, id, content)| self.footnote(number, &id, content)).collect();
        Some(element(
            "section",
            vec![("data-footnotes", String::new()), ("class", "footnotes".to_owned())],
            vec![
                element("h2", vec![("class", "sr-only".to_owned()), ("id", "footnote-label".to_owned())], vec![text_node(t!("Footnotes"))]),
                text_node("\n"),
                element("ol", Vec::new(), wrapped(items, true)),
                text_node("\n"),
            ],
        ))
    }

    fn footnote(&self, number: usize, id: &str, mut content: Vec<HtmlNode>) -> HtmlNode {
        let safe = normalize_uri(&id.to_lowercase());
        let mut back = Vec::new();
        for time in 1..=self.counts.get(id).copied().unwrap_or(0) {
            let again = if time > 1 { format!("-{time}") } else { String::new() };
            if !back.is_empty() {
                back.push(text_node(" "));
            }
            let mut arrow = vec![text_node("↩")];
            if time > 1 {
                arrow.push(element("sup", Vec::new(), vec![text_node(time.to_string())]));
            }
            back.push(element(
                "a",
                vec![
                    ("href", format!("#fnref-{safe}{again}")),
                    ("data-footnote-backref", String::new()),
                    ("aria-label", t!("Back to reference {at}", at = format!("{number}{again}"))),
                    ("class", "data-footnote-backref".to_owned()),
                ],
                arrow,
            ));
        }
        match content.last_mut() {
            Some(HtmlNode::Element(tail)) if tail.tag == "p" => {
                match tail.children.last_mut() {
                    Some(HtmlNode::Text(text)) => text.push(' '),
                    _ => tail.children.push(text_node(" ")),
                }
                tail.children.extend(back);
            }
            _ => content.extend(back),
        }
        element("li", vec![("id", format!("fn-{safe}"))], wrapped(content, true))
    }
}

pub(crate) fn parse(written: &str) -> Vec<HtmlNode> {
    if written.trim_matches([' ', '\t', '\n', '\r']).is_empty() {
        return Vec::new();
    }
    let mut options = Options::default();
    options.extension.strikethrough = true;
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    options.extension.footnotes = true;
    options.extension.cjk_friendly_emphasis = true;
    options.parse.leave_footnote_definitions = true;
    let (source, mask) = masked(written, &options);
    let returns = if written.contains('\r') { mask.line_returns(written, &source) } else { Vec::new() };
    let arena = Arena::new();
    let root = comrak::parse_document(&arena, &source, &options);
    if nests_too_deep(root) {
        return vec![element("p", Vec::new(), vec![text_node(written)])];
    }
    let lines = source.split('\n').collect();
    let mut builder = Builder { lines, returns, mask, definitions: IndexMap::new(), order: Vec::new(), counts: IndexMap::new() };
    builder.collect_definitions(root);
    let blocks = builder.blocks(root);
    let mut out = wrapped(blocks, false);
    if let Some(footnotes) = builder.footnotes() {
        out.push(text_node("\n"));
        out.push(footnotes);
    }
    out
}
