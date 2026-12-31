use indexmap::IndexSet;
use serde::{Deserialize, Serialize};
use shared_base::{nfc, trim_whitespaces};
use shared_content::wiki::{WikiDocumentFormat, code_segments, destinations, local_target, wiki_document_format, wikilink_target, wikilink_targets};

use super::html_page::{WikiHtmlParseResult, parse_html_page};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WikiPageParseResult {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub headings: Vec<String>,
    pub links: Vec<String>,
    pub wikilinks: Vec<String>,
}

pub fn parse_document(text: &str, page_path: &str) -> WikiHtmlParseResult {
    if wiki_document_format(page_path) == Some(WikiDocumentFormat::Html) {
        return parse_html_page(text, page_path);
    }
    let WikiPageParseResult { title, headings, links, wikilinks } = parse_page(text, page_path);
    WikiHtmlParseResult { title, headings, links, wikilinks, body: text.to_owned() }
}

pub fn parse_page(text: &str, page_path: &str) -> WikiPageParseResult {
    let mut page = WikiPageParseResult::default();
    let mut seen = IndexSet::new();
    let mut seen_wiki = IndexSet::new();
    let mut in_fence = false;

    for line in text.split('\n') {
        let trimmed = trim_whitespaces(line);
        if trimmed.starts_with("```") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }

        let rest = trimmed.trim_start_matches('#');
        let level = trimmed.len() - rest.len();
        if (1..=6).contains(&level) && rest.starts_with(' ') {
            let heading = trim_whitespaces(rest).to_owned();
            if page.title.is_none() && level == 1 {
                page.title = Some(heading.clone());
            }
            page.headings.push(heading);
        }

        for (segment, is_code) in code_segments(line) {
            if is_code {
                continue;
            }
            for dest in destinations(segment) {
                let Some(resolved) = local_target(&dest, page_path) else { continue };
                if wiki_document_format(&resolved).is_none() || resolved.starts_with("..") {
                    continue;
                }
                if seen.insert(nfc(&resolved)) {
                    page.links.push(resolved);
                }
            }
            for raw in wikilink_targets(segment) {
                let Some(target) = wikilink_target(&raw) else { continue };
                if seen_wiki.insert(nfc(&target)) {
                    page.wikilinks.push(target);
                }
            }
        }
    }
    page
}
