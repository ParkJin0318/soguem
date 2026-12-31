use comrak::nodes::{ListType, Node, NodeList, NodeTable, NodeValue, TableAlignment};
use comrak::{Arena, Options};
use ui_kit::nests_too_deep;

use super::inline::{Inline, Linked, inlines, linked};

const PLAIN_IN_ADDRESS: &str = ";,/?:@&=+$-_.!~*'()#%";

fn escape(value: &str, out: &mut String) {
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
}

fn clean_url(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        if character.is_ascii_alphanumeric() || PLAIN_IN_ADDRESS.contains(character) {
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

fn is_entity(rest: &str) -> bool {
    let Some((name, _)) = rest.split_once(';') else { return false };
    match name.strip_prefix('#') {
        Some(number) => match number.strip_prefix(['x', 'X']) {
            Some(hex) => (1..=6).contains(&hex.len()) && hex.bytes().all(|byte| byte.is_ascii_hexdigit()),
            None => (1..=7).contains(&number.len()) && number.bytes().all(|byte| byte.is_ascii_digit()),
        },
        None => !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'),
    }
}

fn escape_raw(value: &str, out: &mut String) {
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        escape(&rest[..at], out);
        rest = &rest[at + 1..];
        out.push_str(if is_entity(rest) { "&" } else { "&amp;" });
    }
    escape(rest, out);
}

fn is_unfinished_tag(html: &str, source: &str) -> bool {
    let html = html.trim();
    let name = html.strip_prefix('<').map(|rest| rest.strip_prefix('/').unwrap_or(rest));
    source.ends_with(html) && name.is_some_and(|name| !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric()))
}

fn has_lone_bar<'a>(table: Node<'a>) -> bool {
    table.next_sibling().is_some_and(|next| {
        matches!(next.data().value, NodeValue::Paragraph)
            && next.data().sourcepos.start.line == table.data().sourcepos.end.line + 1
            && inlines(next) == [Inline::Text("|".to_owned())]
    })
}

fn starts_tag(html: &str, name: &str) -> bool {
    html.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name))
}

struct Writer<'s> {
    source: &'s str,
    out: String,
    in_raw_link: bool,
}

impl Writer<'_> {
    fn blocks<'a>(&mut self, parent: Node<'a>, is_tight: bool) {
        let mut has_bar = false;
        for node in parent.children() {
            if !has_bar {
                self.block(node, is_tight);
            }
            has_bar = !has_bar && matches!(node.data().value, NodeValue::Table(_)) && has_lone_bar(node);
        }
    }

    fn block<'a>(&mut self, node: Node<'a>, is_tight: bool) {
        match &node.data().value {
            NodeValue::Paragraph if is_tight => self.inlines(&inlines(node)),
            NodeValue::Paragraph => self.wrapped("p", node),
            NodeValue::Heading(heading) => self.wrapped(["h1", "h2", "h3", "h4", "h5", "h6"][usize::from(heading.level.clamp(1, 6)) - 1], node),
            NodeValue::BlockQuote => {
                self.out.push_str("<blockquote>\n");
                self.blocks(node, false);
                self.out.push_str("</blockquote>\n");
            }
            NodeValue::ThematicBreak(_) => self.out.push_str("<hr>\n"),
            NodeValue::CodeBlock(code) => {
                let is_top = node.parent().is_none_or(|parent| matches!(parent.data().value, NodeValue::Document));
                let literal = if code.closed || is_top {
                    let literal = code.literal.strip_suffix('\n').unwrap_or(&code.literal);
                    literal.strip_suffix('\n').unwrap_or(literal)
                } else {
                    code.literal.trim_end_matches('\n')
                };
                self.code_block(&code.info, literal);
            }
            NodeValue::HtmlBlock(html) if is_unfinished_tag(&html.literal, self.source) => {
                self.out.push_str("<p>");
                escape(html.literal.trim(), &mut self.out);
                self.out.push_str("</p>\n");
            }
            NodeValue::HtmlBlock(html) => self.out.push_str(&html.literal),
            NodeValue::List(list) => self.list(node, list),
            NodeValue::Table(table) => self.table(node, table),
            _ => self.blocks(node, is_tight),
        }
    }

    fn wrapped<'a>(&mut self, tag: &str, node: Node<'a>) {
        self.out.push_str(&format!("<{tag}>"));
        self.inlines(&inlines(node));
        self.out.push_str(&format!("</{tag}>\n"));
    }

    fn code_block(&mut self, info: &str, literal: &str) {
        self.out.push_str("<pre><code");
        if let Some(language) = info.split(char::is_whitespace).next().filter(|language| !language.is_empty()) {
            self.out.push_str(" class=\"language-");
            escape(language, &mut self.out);
            self.out.push('"');
        }
        self.out.push('>');
        escape(literal, &mut self.out);
        self.out.push_str("\n</code></pre>\n");
    }

    fn list<'a>(&mut self, node: Node<'a>, list: &NodeList) {
        let tag = match list.list_type {
            ListType::Ordered => "ol",
            ListType::Bullet => "ul",
        };
        self.out.push_str(&format!("<{tag}"));
        if list.list_type == ListType::Ordered && list.start != 1 {
            self.out.push_str(&format!(" start=\"{}\"", list.start));
        }
        self.out.push_str(">\n");
        for item in node.children() {
            self.out.push_str("<li>");
            if let NodeValue::TaskItem(task) = &item.data().value {
                let line = item.data().sourcepos.start.line;
                if item.first_child().is_some_and(|first| first.data().sourcepos.start.line == line) {
                    self.out.push(' ');
                } else {
                    self.out.push_str(&format!("[{}]\n", task.symbol.unwrap_or(' ')));
                }
            }
            self.blocks(item, list.tight);
            self.out.push_str("</li>\n");
        }
        self.out.push_str(&format!("</{tag}>\n"));
    }

    fn table<'a>(&mut self, node: Node<'a>, table: &NodeTable) {
        self.out.push_str("<table>\n");
        let mut has_body = false;
        for row in node.children() {
            let is_header = matches!(&row.data().value, NodeValue::TableRow(row) if row.header);
            if is_header {
                self.out.push_str("<thead>\n");
            } else if !has_body {
                has_body = true;
                self.out.push_str("<tbody>");
            }
            self.out.push_str("<tr>\n");
            for (at, cell) in row.children().enumerate() {
                let tag = if is_header { "th" } else { "td" };
                let align = match table.alignments.get(at) {
                    Some(TableAlignment::Left) => " align=\"left\"",
                    Some(TableAlignment::Center) => " align=\"center\"",
                    Some(TableAlignment::Right) => " align=\"right\"",
                    _ => "",
                };
                self.out.push_str(&format!("<{tag}{align}>"));
                self.inlines(&inlines(cell));
                self.out.push_str(&format!("</{tag}>\n"));
            }
            self.out.push_str("</tr>\n");
            if is_header {
                self.out.push_str("</thead>\n");
            }
        }
        if has_lone_bar(node) {
            self.out.push_str(if has_body { "<tr>\n" } else { "<tbody><tr>\n" });
            self.out.push_str(&"<td></td>\n".repeat(table.num_columns));
            self.out.push_str("</tr>\n");
            has_body = true;
        }
        self.out.push_str(if has_body { "</tbody></table>\n" } else { "</table>\n" });
    }

    fn inlines(&mut self, items: &[Inline]) {
        for item in items {
            self.inline(item);
        }
    }

    fn link(&mut self, url: &str, title: &str) {
        self.out.push_str("<a href=\"");
        self.out.push_str(url);
        if !title.is_empty() {
            self.out.push_str("\" title=\"");
            escape(title, &mut self.out);
        }
        self.out.push_str("\">");
    }

    fn bare_link(&mut self, url: &str, label: &str) {
        if self.in_raw_link {
            escape_raw(label, &mut self.out);
            return;
        }
        let mut href = String::new();
        escape_raw(&clean_url(url), &mut href);
        self.link(&href, "");
        escape_raw(label, &mut self.out);
        self.out.push_str("</a>");
    }

    fn text(&mut self, text: &str) {
        for piece in linked(text) {
            match piece {
                Linked::Text(text) => escape(text, &mut self.out),
                Linked::Address { url, label } => self.bare_link(&url, label),
            }
        }
    }

    fn inline(&mut self, item: &Inline) {
        match item {
            Inline::Text(text) => self.text(text),
            Inline::SoftBreak => self.out.push('\n'),
            Inline::Break => self.out.push_str("<br>"),
            Inline::Code(code) => {
                self.out.push_str("<code>");
                escape(code, &mut self.out);
                self.out.push_str("</code>");
            }
            Inline::Html(html) => {
                if starts_tag(html, "<a ") {
                    self.in_raw_link = true;
                } else if starts_tag(html, "</a>") {
                    self.in_raw_link = false;
                }
                self.out.push_str(html);
            }
            Inline::Span { tag, children } => {
                self.out.push_str(&format!("<{tag}>"));
                self.inlines(children);
                self.out.push_str(&format!("</{tag}>"));
            }
            Inline::BareLink { url, label } => self.bare_link(url, label),
            Inline::Link { url, title, children } => {
                let mut href = String::new();
                escape(&clean_url(url), &mut href);
                self.link(&href, title);
                let was_in_link = std::mem::replace(&mut self.in_raw_link, true);
                self.inlines(children);
                self.in_raw_link = was_in_link;
                self.out.push_str("</a>");
            }
        }
    }
}

pub fn parse(source: &str) -> String {
    let mut options = Options::default();
    options.extension.table = true;
    options.extension.autolink = true;
    options.extension.tasklist = true;
    let arena = Arena::new();
    let root = comrak::parse_document(&arena, source, &options);
    let mut writer = Writer { source, out: String::new(), in_raw_link: false };
    if nests_too_deep(root) {
        writer.out.push_str("<p>");
        escape(source, &mut writer.out);
        writer.out.push_str("</p>\n");
        return writer.out;
    }
    writer.blocks(root, false);
    writer.out
}
