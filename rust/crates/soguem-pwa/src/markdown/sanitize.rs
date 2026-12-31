use ui_kit::markdown_html::{ParsedHtml, parsed_html};

const TAGS: &[&str] = &[
    "a",
    "abbr",
    "acronym",
    "address",
    "area",
    "article",
    "aside",
    "audio",
    "b",
    "bdi",
    "bdo",
    "big",
    "blink",
    "blockquote",
    "body",
    "br",
    "canvas",
    "caption",
    "center",
    "cite",
    "code",
    "col",
    "colgroup",
    "content",
    "data",
    "datalist",
    "dd",
    "decorator",
    "del",
    "details",
    "dfn",
    "dialog",
    "dir",
    "div",
    "dl",
    "dt",
    "element",
    "em",
    "fieldset",
    "figcaption",
    "figure",
    "font",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "header",
    "hgroup",
    "hr",
    "html",
    "i",
    "ins",
    "kbd",
    "label",
    "legend",
    "li",
    "main",
    "map",
    "mark",
    "marquee",
    "menu",
    "menuitem",
    "meter",
    "nav",
    "nobr",
    "ol",
    "optgroup",
    "option",
    "output",
    "p",
    "picture",
    "pre",
    "progress",
    "q",
    "rp",
    "rt",
    "ruby",
    "s",
    "samp",
    "search",
    "section",
    "select",
    "shadow",
    "slot",
    "small",
    "source",
    "spacer",
    "span",
    "strike",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "template",
    "textarea",
    "tfoot",
    "th",
    "thead",
    "time",
    "tr",
    "track",
    "tt",
    "u",
    "ul",
    "var",
    "video",
    "wbr",
];

const DROPPED_WITH_CONTENT: &[&str] = &[
    "annotation-xml",
    "audio",
    "colgroup",
    "desc",
    "foreignobject",
    "head",
    "iframe",
    "math",
    "mi",
    "mn",
    "mo",
    "ms",
    "mtext",
    "noembed",
    "noframes",
    "noscript",
    "plaintext",
    "script",
    "selectedcontent",
    "style",
    "svg",
    "template",
    "thead",
    "title",
    "video",
    "xmp",
];

const ATTRIBUTES: &[&str] = &[
    "accept",
    "action",
    "align",
    "alt",
    "autocapitalize",
    "autocomplete",
    "autopictureinpicture",
    "autoplay",
    "background",
    "bgcolor",
    "border",
    "capture",
    "cellpadding",
    "cellspacing",
    "checked",
    "cite",
    "class",
    "clear",
    "color",
    "cols",
    "colspan",
    "command",
    "commandfor",
    "controls",
    "controlslist",
    "coords",
    "crossorigin",
    "datetime",
    "decoding",
    "default",
    "dir",
    "disabled",
    "disablepictureinpicture",
    "disableremoteplayback",
    "download",
    "draggable",
    "enctype",
    "enterkeyhint",
    "exportparts",
    "face",
    "for",
    "headers",
    "height",
    "hidden",
    "high",
    "href",
    "hreflang",
    "id",
    "inert",
    "inputmode",
    "integrity",
    "ismap",
    "kind",
    "label",
    "lang",
    "list",
    "loading",
    "loop",
    "low",
    "max",
    "maxlength",
    "media",
    "method",
    "min",
    "minlength",
    "multiple",
    "muted",
    "name",
    "nonce",
    "noshade",
    "novalidate",
    "nowrap",
    "open",
    "optimum",
    "part",
    "pattern",
    "placeholder",
    "playsinline",
    "popover",
    "popovertarget",
    "popovertargetaction",
    "poster",
    "preload",
    "pubdate",
    "radiogroup",
    "readonly",
    "rel",
    "required",
    "rev",
    "reversed",
    "role",
    "rows",
    "rowspan",
    "spellcheck",
    "scope",
    "selected",
    "shape",
    "size",
    "sizes",
    "slot",
    "span",
    "srclang",
    "start",
    "src",
    "srcset",
    "step",
    "summary",
    "tabindex",
    "title",
    "translate",
    "type",
    "usemap",
    "valign",
    "value",
    "width",
    "wrap",
    "xmlns",
];

const NEVER_AN_ADDRESS: &[&str] = &["alt", "class", "for", "id", "label", "name", "pattern", "placeholder", "role", "summary", "title", "value", "xmlns"];

const SCHEMES: &[&str] = &["ftp", "ftps", "http", "https", "mailto", "tel", "callto", "sms", "cid", "xmpp", "matrix"];

const BREAKOUT_TAGS: &[&str] = &["style", "script", "title", "xmp", "textarea", "noscript", "iframe", "noembed", "noframes"];

const VOID: &[&str] = &["area", "br", "col", "hr", "source", "track", "wbr"];

fn is_space(character: char) -> bool {
    matches!(character, '\u{0}'..='\u{20}' | '\u{A0}' | '\u{1680}' | '\u{180E}' | '\u{2000}'..='\u{2029}' | '\u{205F}' | '\u{3000}')
}

fn is_allowed_address(value: &str) -> bool {
    let letters: String = value.chars().filter(|character| !is_space(*character)).collect();
    if letters.split_once(':').is_some_and(|(scheme, _)| SCHEMES.iter().any(|own| scheme.eq_ignore_ascii_case(own))) {
        return true;
    }
    match letters.chars().next() {
        None => false,
        Some(first) if !first.is_ascii_alphabetic() => true,
        Some(_) => !letters.trim_start_matches(|letter: char| letter.is_ascii_alphabetic() || matches!(letter, '+' | '.' | '-')).starts_with(':'),
    }
}

fn is_word(character: char) -> bool {
    character.is_ascii_alphanumeric() || character == '_'
}

fn is_data_name(name: &str) -> bool {
    name.strip_prefix("data-")
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|letter| is_word(letter) || matches!(letter, '-' | '.') || letter >= '\u{B7}'))
}

fn is_aria_name(name: &str) -> bool {
    name.strip_prefix("aria-").is_some_and(|rest| !rest.is_empty() && rest.chars().all(|letter| is_word(letter) || letter == '-'))
}

fn breaks_out(value: &str) -> bool {
    if ["-->", "--!>", "]>"].iter().any(|end| value.contains(end)) {
        return true;
    }
    value.match_indices("</").any(|(at, _)| {
        let rest = &value[at + 2..];
        BREAKOUT_TAGS.iter().any(|tag| rest.get(..tag.len()).is_some_and(|start| start.eq_ignore_ascii_case(tag)))
    })
}

fn is_allowed_attribute(tag: &str, name: &str, value: &str, is_taken: &dyn Fn(&str) -> bool) -> bool {
    if breaks_out(value) || name == "patchsrc" || (name == "for" && !matches!(tag, "label" | "output")) {
        return false;
    }
    if matches!(name, "id" | "name") && is_taken(value) {
        return false;
    }
    if is_data_name(name) || is_aria_name(name) {
        return true;
    }
    if !ATTRIBUTES.contains(&name) {
        return false;
    }
    NEVER_AN_ADDRESS.contains(&name)
        || value.is_empty()
        || is_allowed_address(value)
        || (matches!(name, "src" | "href") && matches!(tag, "audio" | "video" | "source" | "track") && value.starts_with("data:"))
}

fn escape(value: &str, in_attribute: bool, out: &mut String) {
    for character in value.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '\u{A0}' => out.push_str("&nbsp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if in_attribute => out.push_str("&quot;"),
            other => out.push(other),
        }
    }
}

fn set(attributes: &mut Vec<(String, String)>, name: &str, value: &str) {
    match attributes.iter_mut().find(|(own, _)| own == name) {
        Some((_, own)) => *own = value.to_owned(),
        None => attributes.push((name.to_owned(), value.to_owned())),
    }
}

fn write(nodes: Vec<ParsedHtml>, is_taken: &dyn Fn(&str) -> bool, out: &mut String) {
    for node in nodes {
        match node {
            ParsedHtml::Text(text) => escape(&text, false, out),
            ParsedHtml::Element { tag, children, .. } if !TAGS.contains(&tag.as_str()) => {
                if !DROPPED_WITH_CONTENT.contains(&tag.as_str()) {
                    write(children, is_taken, out);
                }
            }
            ParsedHtml::Element { tag, attributes, children } => {
                let is_named = attributes.iter().any(|(name, _)| name == "is");
                let mut kept: Vec<(String, String)> = attributes
                    .into_iter()
                    .map(|(name, value)| if name == "value" { (name, value) } else { (name, jskit::text::trim(&value).to_owned()) })
                    .filter(|(name, value)| is_allowed_attribute(&tag, name, value, is_taken))
                    .collect();
                if is_named {
                    set(&mut kept, "is", "");
                }
                if tag == "a" {
                    set(&mut kept, "target", "_blank");
                    set(&mut kept, "rel", "noopener noreferrer");
                }
                out.push('<');
                out.push_str(&tag);
                for (name, value) in &kept {
                    out.push(' ');
                    out.push_str(name);
                    out.push_str("=\"");
                    escape(value, true, out);
                    out.push('"');
                }
                out.push('>');
                if !VOID.contains(&tag.as_str()) {
                    write(children, is_taken, out);
                    out.push_str("</");
                    out.push_str(&tag);
                    out.push('>');
                }
            }
        }
    }
}

pub fn sanitize(html: &str, is_taken: &dyn Fn(&str) -> bool) -> String {
    let mut out = String::with_capacity(html.len());
    write(parsed_html(html), is_taken, &mut out);
    out
}
