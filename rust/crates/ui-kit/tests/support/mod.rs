#![allow(dead_code)]

use std::rc::Rc;

use dioxus::prelude::*;
use shared_base::locales::{UI_CATALOGS, load_catalogs};
use shared_base::{Locale, set_locale};
use ui_kit::Markdown;

const BOOLEAN: [&str; 6] = ["checked", "data-footnote-backref", "disabled", "itemscope", "multiple", "open"];

type Render = Rc<dyn Fn() -> Element>;

pub fn korean() {
    load_catalogs(&[Locale::Ko], UI_CATALOGS).expect("한국어 문구");
    set_locale(Locale::Ko);
}

pub fn drawn(render: impl Fn() -> Element + 'static) -> String {
    fn root(render: Render) -> Element {
        render()
    }
    let render: Render = Rc::new(render);
    let mut dom = VirtualDom::new_with_props(root, render);
    dom.rebuild_in_place();
    dioxus_ssr::render(&dom)
}

pub fn markdown(source: &str, fade_in: bool) -> String {
    let source = source.to_owned();
    drawn(move || {
        let source = source.clone();
        rsx! { Markdown { source, fade_in } }
    })
}

fn unescaped(value: &str) -> String {
    const ENTITIES: [(&str, char); 10] = [
        ("&lt;", '<'),
        ("&gt;", '>'),
        ("&quot;", '"'),
        ("&amp;", '&'),
        ("&#x27;", '\''),
        ("&#39;", '\''),
        ("&#34;", '"'),
        ("&#38;", '&'),
        ("&#60;", '<'),
        ("&#62;", '>'),
    ];
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let (length, character) =
            ENTITIES.iter().find(|(entity, _)| rest.starts_with(entity)).map_or((1, '&'), |(entity, character)| (entity.len(), *character));
        out.push(character);
        rest = &rest[length..];
    }
    out.push_str(rest);
    out
}

fn attributes(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = text.trim_start();
    while !rest.is_empty() {
        let end = rest.find(['=', ' ']).unwrap_or(rest.len());
        let name = rest[..end].to_ascii_lowercase();
        rest = &rest[end..];
        let value = match rest.strip_prefix('=') {
            Some(quoted) if quoted.starts_with('"') => {
                let close = quoted[1..].find('"').expect("닫는 따옴표") + 1;
                rest = &quoted[close + 1..];
                unescaped(&quoted[1..close])
            }
            Some(bare) => {
                let close = bare.find(' ').unwrap_or(bare.len());
                rest = &bare[close..];
                bare[..close].to_owned()
            }
            None => String::new(),
        };
        let value = match value.as_str() {
            "true" if BOOLEAN.contains(&name.as_str()) => String::new(),
            style if name == "style" => style.trim_end_matches(';').replace(": ", ":"),
            _ => value,
        };
        out.push((name, value));
        rest = rest.trim_start();
    }
    out.retain(|(name, value)| !(name == "class" && value.is_empty()));
    out.sort();
    out
}

pub fn canonical(html: &str) -> String {
    let html = html.replace("\r\n", "\n").replace('\r', "\n");
    let mut out = String::new();
    let mut rest = html.as_str();
    while let Some(open) = rest.find('<') {
        out.push_str(&unescaped(&rest[..open]).replace('<', "‹"));
        rest = &rest[open..];
        if rest.starts_with("<!--") {
            rest = &rest[rest.find("-->").expect("주석 끝") + 3..];
            continue;
        }
        let mut quoted = false;
        let close = rest
            .char_indices()
            .find(|(_, character)| {
                if *character == '"' {
                    quoted = !quoted;
                }
                *character == '>' && !quoted
            })
            .expect("태그 끝")
            .0;
        let tag = rest[1..close].trim_end_matches('/').trim_end();
        rest = &rest[close + 1..];
        let (name, own) = tag.split_once(' ').unwrap_or((tag, ""));
        if name == "link" && own.contains("rel=\"preload\"") {
            continue;
        }
        out.push('<');
        out.push_str(name);
        for (name, value) in attributes(own) {
            out.push_str(&format!(" {name}={value:?}"));
        }
        out.push('>');
    }
    out.push_str(&unescaped(rest).replace('<', "‹"));
    out
}
