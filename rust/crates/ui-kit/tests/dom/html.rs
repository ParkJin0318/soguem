use std::collections::{BTreeMap, HashMap};

const VOID: [&str; 6] = ["input", "br", "img", "hr", "col", "source"];
const FLAGS: [&str; 8] = ["disabled", "checked", "required", "readonly", "multiple", "inert", "hidden", "open"];

pub struct Tag {
    name: String,
    attributes: BTreeMap<String, String>,
    children: Vec<Node>,
}

pub enum Node {
    Text(String),
    Tag(Tag),
}

fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.find(';').expect("닫히지 않은 문자 참조");
        let name = &rest[1..end];
        out.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            _ => {
                let code = name.strip_prefix('#').expect("모르는 문자 참조");
                let code = code.strip_prefix('x').map_or_else(|| code.parse(), |hex| u32::from_str_radix(hex, 16)).expect("모르는 문자 참조");
                char::from_u32(code).expect("모르는 문자 참조")
            }
        });
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn style(text: &str) -> String {
    let rules: BTreeMap<&str, &str> = text.split(';').filter_map(|rule| rule.split_once(':')).map(|(name, value)| (name.trim(), value.trim())).collect();
    rules.iter().map(|(name, value)| format!("{name}:{value}")).collect::<Vec<_>>().join(";")
}

fn attribute(name: &str, value: String) -> Option<(String, String)> {
    let name = name.to_lowercase();
    let value = match name.as_str() {
        "autofocus" => return None,
        "class" => value.split_whitespace().collect::<Vec<_>>().join(" "),
        "style" => style(&value),
        flag if FLAGS.contains(&flag) => String::new(),
        _ => value,
    };
    (!(value.is_empty() && matches!(name.as_str(), "class" | "style"))).then_some((name, value))
}

impl Tag {
    pub fn new(name: String, attributes: impl IntoIterator<Item = (String, String)>, mut children: Vec<Node>) -> Self {
        let mut attributes: BTreeMap<String, String> = attributes.into_iter().filter_map(|(name, value)| attribute(&name, value)).collect();
        if name == "textarea" {
            children.extend(attributes.remove("value").filter(|text| !text.is_empty()).map(Node::Text));
        }
        Tag { name, attributes, children }
    }

    fn is_preload(&self) -> bool {
        self.name == "link" && self.attributes.get("rel").is_some_and(|rel| rel == "preload")
    }
}

struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    fn until(&mut self, stop: impl Fn(char) -> bool) -> String {
        let end = self.rest.find(stop).unwrap_or(self.rest.len());
        let found = self.rest[..end].to_owned();
        self.rest = &self.rest[end..];
        found
    }

    fn eat(&mut self, text: &str) -> bool {
        self.rest.strip_prefix(text).is_some_and(|rest| {
            self.rest = rest;
            true
        })
    }

    fn attributes(&mut self) -> Vec<(String, String)> {
        let mut attributes = Vec::new();
        loop {
            self.until(|character| !character.is_whitespace());
            if self.rest.starts_with(['>', '/']) {
                return attributes;
            }
            let name = self.until(|character| character == '=' || character == '>' || character == '/' || character.is_whitespace());
            let value = if !self.eat("=") {
                String::new()
            } else if self.eat("\"") {
                let value = self.until(|character| character == '"');
                self.eat("\"");
                unescaped(&value)
            } else {
                self.until(|character| character == '>' || character.is_whitespace())
            };
            attributes.push((name, value));
        }
    }

    fn nodes(&mut self) -> Vec<Node> {
        let mut nodes = Vec::new();
        while !self.rest.is_empty() && !self.rest.starts_with("</") {
            if !self.eat("<") {
                let text = unescaped(&self.until(|character| character == '<'));
                match nodes.last_mut() {
                    Some(Node::Text(last)) => last.push_str(&text),
                    _ => nodes.push(Node::Text(text)),
                }
                continue;
            }
            let name = self.until(|character| character == '>' || character == '/' || character.is_whitespace());
            let attributes = self.attributes();
            let closed = self.eat("/");
            assert!(self.eat(">"), "닫히지 않은 태그 {name}");
            let mut children = Vec::new();
            if !closed && !VOID.contains(&name.as_str()) {
                children = self.nodes();
                assert!(self.eat(&format!("</{name}>")), "짝이 없는 태그 {name}");
            }
            let tag = Tag::new(name, attributes, children);
            if !tag.is_preload() {
                nodes.push(Node::Tag(tag));
            }
        }
        nodes
    }
}

fn print(nodes: &[Node], depth: usize, lines: &mut Vec<String>) {
    let indent = "  ".repeat(depth);
    for node in nodes {
        match node {
            Node::Text(text) => lines.push(format!("{indent}{text:?}")),
            Node::Tag(tag) => {
                lines.push(format!("{indent}<{}>", tag.name));
                lines.extend(tag.attributes.iter().map(|(name, value)| format!("{indent}  @{name}={value}")));
                print(&tag.children, depth + 1, lines);
            }
        }
    }
}

fn id_at(text: &str) -> Option<usize> {
    let run = |rest: &str, allowed: fn(char) -> bool| rest.find(|character| !allowed(character)).unwrap_or(rest.len());
    if let Some(rest) = text.strip_prefix("sg-") {
        let length = run(rest, |character| character.is_ascii_digit());
        return (length > 0).then_some(3 + length);
    }
    let rest = text.strip_prefix("_R_")?;
    let length = run(rest, |character| character.is_ascii_alphanumeric());
    (length > 0 && rest[length..].starts_with('_')).then_some(4 + length)
}

fn numbered(line: &str, ids: &mut HashMap<String, usize>) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(first) = rest.chars().next() {
        if let Some(length) = id_at(rest) {
            let next = ids.len() + 1;
            let number = *ids.entry(rest[..length].to_owned()).or_insert(next);
            out.push_str(&format!("#{number}"));
            rest = &rest[length..];
        } else {
            out.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    out
}

pub fn read(html: &str) -> Vec<Node> {
    let mut reader = Reader { rest: html };
    let nodes = reader.nodes();
    assert!(reader.rest.is_empty(), "남은 글 {}", reader.rest);
    nodes
}

pub fn outline(nodes: &[Node]) -> Vec<String> {
    let mut lines = Vec::new();
    print(nodes, 0, &mut lines);
    let mut ids = HashMap::new();
    lines.iter().map(|line| numbered(line, &mut ids)).collect()
}
