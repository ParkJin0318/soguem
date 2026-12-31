use indexmap::IndexMap;
use jskit::{Result, text};
use shared_content::wiki::WikiRules;

use super::html::escape_html;
use super::page::{Page, parse_page};
use super::vault::{Vault, read_text, wiki_pages};
use crate::sys;

pub fn collect_pages(vault: &Vault) -> Vec<Page> {
    wiki_pages(vault).values().filter_map(|path| Some(parse_page(path, &read_text(path)?, &vault.rules.wiki))).collect()
}

pub fn render_index(pages: &[Page], rules: &WikiRules) -> String {
    let mut lines = vec![
        "<!doctype html>".to_owned(),
        format!("<html lang=\"{}\">", rules.lang),
        "<head>".to_owned(),
        "<meta charset=\"utf-8\">".to_owned(),
        "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">".to_owned(),
        format!("<title>{}</title>", rules.index_title),
        format!("<link rel=\"stylesheet\" href=\"{}\">", rules.stylesheet),
        "</head>".to_owned(),
        "<body>".to_owned(),
        "<article>".to_owned(),
        format!("<h1>{}</h1>", rules.index_title),
        format!("<p>쪽 {}개. <code>soguem wiki index</code> 가 만든다.</p>", pages.len()),
    ];
    let mut by_type: IndexMap<&str, Vec<&Page>> = rules.types.keys().map(|kind| (kind.as_str(), Vec::new())).collect();
    for page in pages {
        if let Some(group) = page.meta.get(&rules.meta.r#type).and_then(|kind| by_type.get_mut(kind.as_str())) {
            group.push(page);
        }
    }
    for (kind, mut group) in by_type {
        if group.is_empty() {
            continue;
        }
        let label = rules.type_labels.get(kind).map_or(kind, String::as_str);
        lines.extend([format!("<section id=\"{kind}\">"), format!("<h2>{label} ({})</h2>", group.len()), "<ul>".to_owned()]);
        group.sort_by(|a, b| text::compare(&a.title, &b.title).then_with(|| text::compare(&sys::basename(&a.path), &sys::basename(&b.path))));
        for page in group {
            let href = format!("{}/{}", sys::basename(&sys::dirname(&page.path)), sys::basename(&page.path));
            let meta = |name: &str| escape_html(page.meta.get(name).map_or("", String::as_str));
            let (title, description, updated) = (escape_html(&page.title), meta("description"), meta(&rules.meta.updated));
            lines.push(format!("<li><a href=\"{href}\">{title}</a> — {description} <time datetime=\"{updated}\">{updated}</time></li>"));
        }
        lines.extend(["</ul>".to_owned(), "</section>".to_owned()]);
    }
    lines.extend(["</article>", "</body>", "</html>", ""].map(str::to_owned));
    lines.join("\n")
}

pub fn index_path(vault: &Vault) -> String {
    sys::join(&[&vault.root, &vault.rules.wiki.dir, &vault.rules.wiki.index])
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WrittenIndex {
    pub path: String,
    pub pages: i64,
}

pub fn write_index(vault: &Vault) -> Result<WrittenIndex> {
    let pages = collect_pages(vault);
    let path = index_path(vault);
    sys::write_file(&path, render_index(&pages, &vault.rules.wiki))?;
    Ok(WrittenIndex { path, pages: pages.len() as i64 })
}
