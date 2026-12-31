use jskit::regex::RegexExt;
use jskit::{Error, Result, re, text};
use server_data::{WikiIndex, html_metadata, parse_html_page};
use shared_base::{FrontmatterValue, parse_frontmatter, split_frontmatter, t, trim_whitespaces_and_newlines};
use shared_content::wiki::{WikiDocumentFormat, wiki_document_format};
use shared_protocol::WikiLinkPreview;

use crate::wiki_render::link_target;

const SUMMARY_MAX: usize = 280;

pub fn link_preview(index: &WikiIndex, from: &str, href: &str) -> Result<WikiLinkPreview> {
    let target = link_target(from, href).ok_or_else(|| Error::msg(t!("This link isn't inside the vault.")))?;
    let found = index.resolve_existing(&target.path).and_then(|id| index.page(&id).map(|page| (id, page.title)));
    let (id, title) = found.ok_or_else(|| Error::msg(t!("Link target not found: {path}", path = target.path)))?;
    let summary = index.content(&id).ok().and_then(|text| page_summary(&id, &title, &text));
    Ok(WikiLinkPreview { id, title, summary })
}

fn page_summary(id: &str, title: &str, text: &str) -> Option<String> {
    let raw = match wiki_document_format(id) {
        Some(WikiDocumentFormat::Html) => html_summary(id, title, text),
        _ => markdown_summary(text),
    }?;
    let spaced = re!(r"(?-u:\s)+").replace_all(&raw, " ");
    let collapsed = trim_whitespaces_and_newlines(&spaced);
    if collapsed.is_empty() {
        return None;
    }
    Some(if text::len(collapsed) > SUMMARY_MAX {
        format!("{}…", text::trim_end(text::slice(collapsed, 0, SUMMARY_MAX as i64)))
    } else {
        collapsed.to_owned()
    })
}

fn html_summary(id: &str, title: &str, text: &str) -> Option<String> {
    let described = html_metadata(text).into_iter().find(|field| field.key.to_lowercase() == "description");
    if let Some(described) = described.and_then(|field| field.values.into_iter().next()) {
        return Some(described);
    }
    let body = parse_html_page(text, id).body;
    let mut lines: Vec<&str> = body.split('\n').map(text::trim).filter(|line| !line.is_empty()).collect();
    if lines.first() == Some(&title) {
        lines.remove(0);
    }
    (!lines.is_empty()).then(|| lines.join(" "))
}

fn described_in_frontmatter(frontmatter: &str) -> Option<String> {
    parse_frontmatter(frontmatter).fields.into_iter().find_map(|field| match field.value {
        FrontmatterValue::Scalar { value } if !value.is_empty() && matches!(field.key.to_lowercase().as_str(), "description" | "summary") => Some(value),
        _ => None,
    })
}

fn blocks(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut last = 0;
    for gap in re!(r"\n(?-u:\s)*\n").find_iter(body).map_while(std::result::Result::ok) {
        out.push(&body[last..gap.start()]);
        last = gap.end();
    }
    out.push(&body[last..]);
    out
}

fn is_prose(first: &str) -> bool {
    !(first.is_empty() || first.starts_with(['#', '|', '>', '<']) || re!(r"^(?:-{3,}|\*{3,})$").test(first))
}

fn markdown_summary(text: &str) -> Option<String> {
    let split = split_frontmatter(text);
    if let Some(described) = split.frontmatter_text.as_deref().and_then(described_in_frontmatter) {
        return Some(described);
    }
    let mut in_fence = false;
    for block in blocks(&split.body) {
        let lines: Vec<&str> = block.split('\n').collect();
        let first = text::trim(lines[0]);
        if in_fence || first.starts_with("```") {
            let fences = lines.iter().filter(|line| text::trim(line).starts_with("```")).count();
            in_fence ^= fences % 2 == 1;
            continue;
        }
        if is_prose(first) {
            return Some(plain_text(&lines.join(" ")));
        }
    }
    None
}

fn plain_text(markdown: &str) -> String {
    let steps = [
        (re!(r"!\[[^\]]*\]\([^)]*\)"), ""),
        (re!(r"\[([^\]]*)\]\([^)]*\)"), "$1"),
        (re!(r"\[\[([^\]|]*)\|([^\]]*)\]\]"), "$2"),
        (re!(r"\[\[([^\]]*)\]\]"), "$1"),
        (re!(r"^(?-u:\s)*(?:[-*+]|[0-9]+\.)(?-u:\s)+"), ""),
        (re!(r"[*_`~]"), ""),
    ];
    steps.into_iter().fold(markdown.to_owned(), |text, (pattern, with)| pattern.replace_all(&text, with).into_owned())
}
