use comrak::nodes::{Node, NodeValue};

#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(String),
    Html(String),
    Code(String),
    Break,
    SoftBreak,
    Span { tag: &'static str, children: Vec<Inline> },
    Link { url: String, title: String, children: Vec<Inline> },
    BareLink { url: String, label: String },
}

#[derive(Debug, PartialEq)]
pub enum Linked<'a> {
    Text(&'a str),
    Address { url: String, label: &'a str },
}

const MOST_REJOINED: usize = 100;

fn push_text(out: &mut Vec<Inline>, text: &str) {
    match out.last_mut() {
        _ if text.is_empty() => {}
        Some(Inline::Text(last)) => last.push_str(text),
        _ => out.push(Inline::Text(text.to_owned())),
    }
}

fn bare_label<'a>(node: Node<'a>, url: &str) -> Option<String> {
    let only = node.first_child().filter(|only| only.next_sibling().is_none())?;
    if only.data().sourcepos.start != node.data().sourcepos.start {
        return None;
    }
    match &only.data().value {
        NodeValue::Text(label) => {
            let before = url.strip_suffix(label.as_ref())?;
            matches!(before, "" | "http://" | "mailto:").then(|| label.to_string())
        }
        _ => None,
    }
}

pub fn inlines<'a>(parent: Node<'a>) -> Vec<Inline> {
    let mut out = Vec::new();
    for node in parent.children() {
        match &node.data().value {
            NodeValue::Text(text) => push_text(&mut out, text),
            NodeValue::SoftBreak => out.push(Inline::SoftBreak),
            NodeValue::LineBreak => out.push(Inline::Break),
            NodeValue::Code(code) => out.push(Inline::Code(code.literal.clone())),
            NodeValue::HtmlInline(html) => out.push(Inline::Html(html.clone())),
            NodeValue::Emph(_) => out.push(Inline::Span { tag: "em", children: inlines(node) }),
            NodeValue::Strong(_) => out.push(Inline::Span { tag: "strong", children: inlines(node) }),
            NodeValue::Link(link) => match bare_label(node, &link.url) {
                Some(label) if label.starts_with("mailto:") || label.starts_with("xmpp:") => push_text(&mut out, &label),
                Some(label) => out.push(Inline::BareLink { url: link.url.clone(), label }),
                None => out.push(Inline::Link { url: link.url.clone(), title: link.title.clone(), children: inlines(node) }),
            },
            NodeValue::Image(_) => out.push(Inline::Html(String::new())),
            _ => out.extend(inlines(node)),
        }
    }
    struck(rejoined(out))
}

fn runs(text: &str, marker: char) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for (at, _) in text.match_indices(marker) {
        match out.last_mut() {
            Some((start, length)) if *start + *length == at => *length += 1,
            _ => out.push((at, 1)),
        }
    }
    out
}

fn is_blank(item: Option<&Inline>) -> bool {
    match item {
        None | Some(Inline::Break | Inline::SoftBreak) => true,
        Some(Inline::Text(text)) => text.is_empty(),
        Some(_) => false,
    }
}

fn opens(items: &[Inline], item: usize, text: &str, after: usize) -> bool {
    match text[after..].chars().next() {
        Some(next) => !next.is_whitespace(),
        None => !is_blank(items.get(item + 1)),
    }
}

fn wrapped_in(marker: char, length: usize, children: Vec<Inline>) -> Option<Inline> {
    match (marker, length) {
        ('*', 1) => Some(Inline::Span { tag: "em", children }),
        ('*', 2) => Some(Inline::Span { tag: "strong", children }),
        ('*', 3) => Some(Inline::Span { tag: "em", children: vec![Inline::Span { tag: "strong", children }] }),
        ('~', 1 | 2) => Some(Inline::Span { tag: "del", children }),
        _ => None,
    }
}

fn rejoined(items: Vec<Inline>) -> Vec<Inline> {
    let mut out: Vec<Inline> = Vec::new();
    let mut joined = 0;
    for item in items {
        let Inline::BareLink { url, label } = &item else {
            match item {
                Inline::Text(text) => push_text(&mut out, &text),
                other => out.push(other),
            }
            continue;
        };
        let closed = ['*', '~'].into_iter().filter(|_| joined < MOST_REJOINED).find_map(|marker| {
            let (at, length) = *runs(label, marker).first()?;
            if !label[..at].chars().next_back()?.is_alphanumeric() {
                return None;
            }
            let (from, start) = (0..out.len()).rev().find_map(|from| {
                let Inline::Text(text) = &out[from] else { return None };
                let found = runs(text, marker).into_iter().rev().find(|(_, own)| *own == length)?;
                let next = text[found.0 + length..].chars().next();
                next.is_none_or(|next| !next.is_whitespace()).then_some((from, found.0))
            })?;
            Some((marker, at, length, from, start))
        });
        let Some((marker, at, length, from, start)) = closed else {
            out.push(item);
            continue;
        };
        joined += 1;
        let mut inner = out.split_off(from + 1);
        let Some(Inline::Text(opening)) = out.pop() else { return out };
        let kept = url.len() - (label.len() - at);
        inner.push(Inline::BareLink { url: url[..kept].to_owned(), label: label[..at].to_owned() });
        if start + length < opening.len() {
            inner.insert(0, Inline::Text(opening[start + length..].to_owned()));
        }
        push_text(&mut out, &opening[..start]);
        out.extend(wrapped_in(marker, length, inner));
        push_text(&mut out, &label[at + length..]);
    }
    out
}

fn first_struck(items: &[Inline]) -> Option<(Vec<Inline>, Vec<Inline>)> {
    let marks: Vec<(usize, usize, usize)> = items
        .iter()
        .enumerate()
        .filter_map(|(at, item)| match item {
            Inline::Text(text) => Some(runs(text, '~').into_iter().map(move |(start, length)| (at, start, length))),
            _ => None,
        })
        .flatten()
        .collect();
    let text_of = |item: usize| match &items[item] {
        Inline::Text(text) => text.as_str(),
        _ => "",
    };
    let closes = |item: usize, start: usize| match text_of(item)[..start].chars().next_back() {
        Some(before) => !before.is_whitespace(),
        None => item > 0 && !is_blank(items.get(item - 1)),
    };
    let ((first, start), (last, end), length) = marks.iter().enumerate().find_map(|(at, (item, start, length))| {
        if *length > 2 || !opens(items, *item, text_of(*item), start + length) {
            return None;
        }
        let end = marks[at + 1..].iter().find(|(other, from, own)| own == length && closes(*other, *from))?;
        Some(((*item, *start), (end.0, end.1), *length))
    })?;
    let (opening, closing) = (text_of(first), text_of(last));
    let mut done: Vec<Inline> = items[..first].to_vec();
    push_text(&mut done, &opening[..start]);
    let mut inner = Vec::new();
    if first == last {
        push_text(&mut inner, &opening[start + length..end]);
    } else {
        push_text(&mut inner, &opening[start + length..]);
        inner.extend_from_slice(&items[first + 1..last]);
        push_text(&mut inner, &closing[..end]);
    }
    done.extend(wrapped_in('~', length, struck(inner)));
    let mut rest = Vec::new();
    push_text(&mut rest, &closing[end + length..]);
    rest.extend_from_slice(&items[last + 1..]);
    Some((done, rest))
}

fn struck(mut items: Vec<Inline>) -> Vec<Inline> {
    let mut out = Vec::new();
    while let Some((done, rest)) = first_struck(&items) {
        out.extend(done);
        items = rest;
    }
    out.extend(items);
    out
}

fn is_special(byte: u8) -> bool {
    b"?!.,:;*_'\"~)".contains(&byte)
}

fn trimmed_once(address: &str) -> usize {
    let bytes = address.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'(' => match address[at..].find(')') {
                Some(end) => at += end + 1,
                None => return at,
            },
            b'&' => {
                let name = address[at + 1..].strip_suffix(';').unwrap_or_default();
                if !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
                    return at;
                }
                at += 1;
            }
            byte if is_special(byte) => {
                let end = bytes[at..].iter().position(|byte| !is_special(*byte)).map_or(bytes.len(), |length| at + length);
                if end == bytes.len() {
                    return if end - at > 1 { end - 1 } else { at };
                }
                at = end;
            }
            _ => at += 1,
        }
    }
    at
}

fn trimmed(mut address: &str) -> &str {
    loop {
        let length = trimmed_once(address);
        if length == address.len() {
            return address;
        }
        address = &address[..length];
    }
}

fn web_address(rest: &str) -> Option<&str> {
    let scheme = ["https://", "http://", "ftp://", "www."].into_iter().find(|scheme| rest.starts_with(scheme))?;
    let first = rest[scheme.len()..].bytes().next()?;
    if !first.is_ascii_alphanumeric() && first != b'-' {
        return None;
    }
    let end = rest.find(|letter: char| letter.is_whitespace() || letter == '<').unwrap_or(rest.len());
    Some(trimmed(&rest[..end])).filter(|address| !address.is_empty())
}

fn is_domain(domain: &str) -> bool {
    let is_label = |label: &str| label.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    let mut labels = domain.split('.');
    let has_first = labels.next().is_some_and(|label| !label.is_empty() && is_label(label));
    let rest: Vec<&str> = labels.collect();
    has_first && !rest.is_empty() && rest.iter().all(|label| is_label(label) && label.bytes().next_back().is_some_and(|byte| byte.is_ascii_alphanumeric()))
}

fn mail_address(rest: &str) -> Option<&str> {
    let bytes = rest.as_bytes();
    let at = bytes.iter().position(|byte| !byte.is_ascii_alphanumeric() && !b"._+-".contains(byte))?;
    if at == 0 || bytes[at] != b'@' {
        return None;
    }
    let tail = &bytes[at + 1..];
    let length = tail.iter().position(|byte| !byte.is_ascii_alphanumeric() && !b".-_".contains(byte)).unwrap_or(tail.len());
    (1..=length)
        .rev()
        .map(|length| at + 1 + length)
        .find(|end| !matches!(bytes.get(*end), Some(b'-' | b'_')) && is_domain(&rest[at + 1..*end]))
        .map(|end| &rest[..end])
}

fn may_precede_mail(before: Option<char>) -> bool {
    before.is_none_or(|before| !before.is_ascii_alphanumeric() && !".!#$%&'*+/=?_`{|}~-".contains(before))
}

pub fn linked(text: &str) -> Vec<Linked<'_>> {
    let mut out = Vec::new();
    let (mut done, mut at) = (0, 0);
    let mut before = None;
    while let Some(letter) = text[at..].chars().next() {
        let rest = &text[at..];
        let found = web_address(rest)
            .map(|label| (label, if label.starts_with("www.") { "http://" } else { "" }))
            .or_else(|| mail_address(rest).filter(|_| may_precede_mail(before)).map(|label| (label, "mailto:")));
        let Some((label, scheme)) = found else {
            before = Some(letter);
            at += letter.len_utf8();
            continue;
        };
        if done < at {
            out.push(Linked::Text(&text[done..at]));
        }
        out.push(Linked::Address { url: format!("{scheme}{label}"), label });
        at += label.len();
        done = at;
        before = None;
    }
    if done < text.len() {
        out.push(Linked::Text(&text[done..]));
    }
    out
}
