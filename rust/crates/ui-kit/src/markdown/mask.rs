use std::collections::BTreeMap;

use comrak::nodes::{Node, NodeValue};
use comrak::{Arena, Options};

const JOINTS: [char; 4] = ['\u{16EB}', '\u{16EC}', '\u{16ED}', '\u{104A}'];
const TILDES: [char; 4] = ['\u{FE45}', '\u{FE46}', '\u{303D}', '\u{3030}'];
const FILLERS: [char; 4] = ['\u{FE31}', '\u{FE32}', '\u{FE33}', '\u{FE34}'];

pub(super) fn identifier(label: &str) -> String {
    let words: Vec<&str> = label.split([' ', '\t', '\n', '\r']).filter(|word| !word.is_empty()).collect();
    words.join(" ").to_lowercase().to_uppercase()
}

pub(super) struct Mask {
    tilde: Option<char>,
    joint: Option<char>,
    filler: Option<char>,
}

impl Mask {
    pub(super) fn is_filler(&self, letter: char) -> bool {
        self.filler == Some(letter)
    }

    pub(super) fn is_added(&self, letter: char) -> bool {
        self.joint == Some(letter) || self.is_filler(letter)
    }

    pub(super) fn original(&self, letter: char) -> char {
        if self.tilde == Some(letter) { '~' } else { letter }
    }

    pub(super) fn is_break(&self, html: &str) -> bool {
        self.joint.is_some_and(|joint| html.trim() == block_break(joint))
    }

    pub(super) fn unmasked(&self, value: &str) -> String {
        let mut value = value.to_owned();
        if let Some(tilde) = self.tilde {
            value = value.replace(tilde, "~");
        }
        if let Some(filler) = self.filler {
            value = value.replace(filler, "");
        }
        if let Some(joint) = self.joint {
            let added = format!("{}\n", block_break(joint));
            while let Some(at) = value.find(&added) {
                let line = value[..at].trim_end_matches([' ', '\t']).len();
                value.replace_range(line..at + added.len(), "");
            }
            for added in ["|", " ", "\\", ""] {
                value = value.replace(&format!("{joint}{added}"), "");
            }
        }
        value
    }

    pub(super) fn line_returns(&self, written: &str, source: &str) -> Vec<bool> {
        let mut ends = jskit::re!(r"\r\n?|\n").find_iter(written).flatten();
        let added = self.joint.map(block_break);
        let is_added = |line: &str| added.as_ref().is_some_and(|added| line.ends_with(added));
        source.split('\n').map(|line| !is_added(line) && ends.next().is_some_and(|end| end.as_str() != "\n")).collect()
    }
}

fn block_break(joint: char) -> String {
    format!("<!--{joint}-->")
}

fn with_address_ends(source: &str, joint: char) -> String {
    let address = jskit::re!(r"(?i)(?<!\]\()(?<!<)(?:https?://|www\.)(?:[^\s<\]]|\](?![(\[]))*(?=[^\S \t\n]|\][(\[])");
    let entity =
        jskit::re!(r#"(?i)(?<!\]\()(?<!\]:)(?<!\]: )(?<!<)(?:https?://|www\.)[^\s<]+?(?=&[a-z]+;(?:[!"')*,.:;?_~]|&[a-z]+;)*(?:\s|<|$|\](?:[(\[\s]|$)))"#);
    [entity, address].into_iter().fold(source.to_owned(), |source, end| {
        let mut out = String::with_capacity(source.len());
        let mut last = 0;
        for found in end.find_iter(&source).flatten() {
            out.push_str(&source[last..found.end()]);
            out.extend([joint, ' ']);
            last = found.end();
        }
        out.push_str(&source[last..]);
        out
    })
}

fn with_joints(source: &str, joint: char) -> String {
    let mut defined = Vec::new();
    for found in jskit::re!(r"(?m)^[ \t>]*\[\^([^\[\]\s]+)\]:").captures_iter(source).flatten() {
        defined.extend(found.get(1).map(|label| identifier(label.as_str())));
    }
    let mut out = String::with_capacity(source.len());
    let mut last = 0;
    for found in jskit::re!(
        r"(?m)\[\^([^\[\]\s]+)\](?=\()|^[ \t>]*\|(?=[ \t]*$)|\]:[ \t]*<(?=>)|\]\((?:<[^<>\n]*>|[^\s<>]+)[ \t\n]+\([^()\\]*(?=\([^()\\]*\)[ \t\n]*\))"
    )
    .captures_iter(source)
    .flatten()
    {
        let Some(whole) = found.get(0) else { continue };
        if found.get(1).is_some_and(|label| !defined.contains(&identifier(label.as_str()))) {
            continue;
        }
        out.push_str(&source[last..whole.end()]);
        out.push(joint);
        if whole.as_str().ends_with('|') {
            out.push('|');
        } else if source[whole.end()..].starts_with('(') && found.get(1).is_none() {
            out.push('\\');
        }
        last = whole.end();
    }
    out.push_str(&source[last..]);
    out
}

fn with_definition_ends(source: &str, joint: char) -> String {
    let definition = jskit::re!(
        r#"(?m)(?:^[ \t>]*(?:(?:[-+*]|\d{1,9}[.)])[ \t]+)*\[(?!\^)(?:\\.|[^\[\]\\\n])+\]:[ \t]*[^\s<][^\s]*(?:[ \t]+(?:"[^"\n]*"|'[^'\n]*'|\([^()\n]*\)))?[ \t]*\n)+(?=([ \t>]*)(?:-[- \t]*-[ \t]*$|[^\n]*\|[^\n]*\n[ \t>]*(?=[-: \t]*\|)\|?[ \t]*:?-+:?[ \t]*(?:\||$)[-:| \t]*$))"#
    );
    let mut out = String::with_capacity(source.len());
    let mut last = 0;
    for found in definition.captures_iter(source).flatten() {
        let (Some(whole), Some(indent)) = (found.get(0), found.get(1)) else { continue };
        let before = source[..whole.start()].trim_end_matches('\n').len();
        let before = if before + 1 < whole.start() { "" } else { source[..before].rsplit('\n').next().unwrap_or_default() };
        let before = before.trim_start_matches([' ', '\t', '>']);
        if !before.is_empty() && !["#", "|", "---", "***", "```"].iter().any(|start| before.starts_with(start)) {
            continue;
        }
        out.push_str(&source[last..whole.end()]);
        out.push_str(&format!("{}{}\n", indent.as_str(), block_break(joint)));
        last = whole.end();
    }
    out.push_str(&source[last..]);
    out
}

fn lazy_tag(paragraph: Node<'_>, lines: &[&str], tag: &str, joint: char) -> Option<String> {
    let mut containers: Vec<Node<'_>> = paragraph.ancestors().skip(1).collect();
    containers.reverse();
    let mut prefix = String::new();
    let indent = tag.len() - tag.trim_start_matches(' ').len();
    let (mut is_lazy, mut own) = (false, 0);
    let pad = |prefix: &mut String, width: usize| prefix.extend(std::iter::repeat_n(' ', width.saturating_sub(prefix.len())));
    for container in containers {
        let data = container.data();
        let place = data.sourcepos.start;
        match data.value {
            NodeValue::BlockQuote => {
                pad(&mut prefix, place.column - 1);
                prefix.push('>');
                is_lazy = true;
            }
            NodeValue::Item(_) | NodeValue::TaskItem(_) => {
                let item = lines.get(place.line - 1)?.get(place.column - 1..)?;
                let marker = item.trim_start_matches(|letter: char| letter.is_ascii_digit()).get(1..)?;
                let gap = marker.len() - marker.trim_start_matches(' ').len();
                let gap = if gap > 4 || marker.trim().is_empty() { 1 } else { gap };
                pad(&mut prefix, place.column - 1 + item.len() - marker.len() + gap);
            }
            NodeValue::FootnoteDefinition(_) => pad(&mut prefix, place.column + 3),
            _ => continue,
        }
        is_lazy |= indent < prefix.len();
        if !is_lazy {
            own = prefix.len();
        }
    }
    if prefix.ends_with('>') {
        prefix.push(' ');
    }
    is_lazy.then(|| format!("{prefix}{}\n{prefix}{}", block_break(joint), &tag[own..]))
}

fn with_lazy_tags(source: String, joint: char, options: &Options<'_>) -> String {
    let tag = jskit::re!(
        r#"(?mi)(?<=[^\n]\n)^ {0,3}<(?!/?(?:address|article|aside|base|basefont|blockquote|body|caption|center|col|colgroup|dd|details|dialog|dir|div|dl|dt|fieldset|figcaption|figure|footer|form|frame|frameset|h[1-6]|head|header|hr|html|iframe|legend|li|link|main|menu|menuitem|nav|noframes|ol|optgroup|option|p|param|search|section|summary|table|tbody|td|tfoot|th|thead|title|tr|track|ul)[\s/>])(?!(?:pre|script|style|textarea)[\s>])(?:/[a-zA-Z][a-zA-Z0-9-]*[ \t]*|[a-zA-Z][a-zA-Z0-9-]*(?:[ \t]+[a-zA-Z_:][\w.:-]*(?:[ \t]*=[ \t]*(?:[^\s"'=<>`]+|'[^'\n]*'|"[^"\n]*"))?)*[ \t]*/?)>[ \t]*(?=\n)"#
    );
    let mut plain = String::with_capacity(source.len());
    let mut last = 0;
    for found in tag.find_iter(&source).flatten() {
        plain.push_str(&source[last..found.start()]);
        plain.push(joint);
        last = found.start();
    }
    if last == 0 {
        return source;
    }
    plain.push_str(&source[last..]);
    let lines: Vec<&str> = source.split('\n').collect();
    let plain_lines: Vec<&str> = plain.split('\n').collect();
    let arena = Arena::new();
    let mut lazy = BTreeMap::new();
    for node in comrak::parse_document(&arena, &plain, options).descendants() {
        let data = node.data();
        if !matches!(data.value, NodeValue::Paragraph) {
            continue;
        }
        let place = data.sourcepos;
        let Some(at) = (place.start.line - 1..place.end.line).find(|at| plain_lines.get(*at).is_some_and(|line| line.starts_with(joint))) else { continue };
        lazy.extend(lazy_tag(node, &lines, lines[at], joint).map(|tag| (at, tag)));
    }
    let lines = lines.into_iter().enumerate().map(|(at, line)| lazy.get(&at).map_or(line, String::as_str));
    lines.collect::<Vec<_>>().join("\n")
}

fn is_astral(letter: char) -> bool {
    letter.len_utf16() == 2
}

pub(super) fn masked(source: &str, options: &Options<'_>) -> (String, Mask) {
    let mut source = source.replace("\r\n", "\n").replace('\r', "\n");
    if jskit::re!(r"\]:[ \t]*<[^<>\n]*>$").is_match(&source).unwrap_or(false) {
        source.push('\n');
    }
    let joint = JOINTS.into_iter().find(|joint| !source.contains(*joint));
    let source = joint.map_or(source.clone(), |joint| with_definition_ends(&with_joints(&with_address_ends(&source, joint), joint), joint));
    let Some(tilde) = TILDES.into_iter().find(|tilde| !source.contains(*tilde)).filter(|_| source.contains('~')) else {
        return (joint.map_or(source.clone(), |joint| with_lazy_tags(source, joint, options)), Mask { tilde: None, joint, filler: None });
    };
    let filler = FILLERS.into_iter().find(|filler| !source.contains(*filler));
    let mut out = String::with_capacity(source.len());
    let mut slashes = 0;
    let mut can_fence = true;
    let mut rest = source.chars().peekable();
    while let Some(character) = rest.next() {
        if character == '\\' {
            slashes += 1;
            can_fence = false;
            out.push(character);
            continue;
        }
        let is_escaped = slashes % 2 == 1;
        slashes = 0;
        if character != '~' {
            can_fence = match character {
                '\n' => true,
                ' ' | '\t' => can_fence || out.ends_with("]:"),
                '>' | '-' | '+' | '*' | '.' | ')' | '0'..='9' => can_fence,
                _ => false,
            };
            out.push(character);
            continue;
        }
        let mut run = 1;
        while rest.next_if_eq(&'~').is_some() {
            run += 1;
        }
        if is_escaped {
            out.push('~');
            run -= 1;
        }
        let ends_address = run == 1
            && out.ends_with(['*', '_'])
            && rest.peek().is_none_or(|next| next.is_whitespace())
            && out.rsplit(char::is_whitespace).next().is_some_and(|word| word.contains("://") || word.contains("www."));
        if !ends_address && (run == 1 || (run > 2 && !can_fence)) {
            out.extend(std::iter::repeat_n(tilde, run));
        } else {
            out.extend(filler.filter(|_| run == 2 && out.ends_with(is_astral)));
            out.extend(std::iter::repeat_n('~', run));
            out.extend(filler.filter(|_| run == 2 && rest.peek().is_some_and(|next| is_astral(*next))));
        }
        can_fence = false;
    }
    let out = joint.map_or(out.clone(), |joint| with_lazy_tags(out, joint, options));
    (out, Mask { tilde: Some(tilde), joint, filler })
}
