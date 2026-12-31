use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::regex::{Captures, RegexExt};
use jskit::rt::{LocalFuture, boxed, ready};
use jskit::{Result, num, re, text};
use server_data::{DocumentInfo, IndexDocument, WikiIndex, WikiPageSummary, html_chunks, markdown_chunks, sys};
use server_host::{KnowledgeEntry, KnowledgeGraph, KnowledgeIncomingLink, KnowledgeLinks, KnowledgeOutgoingLink, KnowledgeSource, KnowledgeTarget};
use sha2::{Digest, Sha256};
use shared_base::t;
use shared_content::wiki::{WikiScope, vault_frame};
use shared_protocol::KnowledgeSourceName;
use soguem_tools::KnowledgeFrame;

use crate::uri::decode_uri;
use crate::vault_rules::VaultWikis;

pub const WIKI_SOURCE: &str = "wiki";

pub fn content_hash(text: &str) -> String {
    Sha256::digest(text).iter().map(|byte| format!("{byte:02x}")).collect()
}

fn file_name(reference: &str) -> &str {
    reference.rsplit('/').next().unwrap_or(reference)
}

fn without_document_extension(name: &str) -> &str {
    match re!(r"(?i)\.(html?|md|markdown)$").find(name) {
        Ok(Some(found)) => &name[..found.start()],
        _ => name,
    }
}

fn is_html(reference: &str) -> bool {
    re!(r"(?i)\.html?$").test(reference)
}

pub fn wiki_document(reference: &str, text: &str, path: &str) -> Option<IndexDocument> {
    let name = file_name(reference);
    let (title, info, chunks) = if is_html(reference) {
        let mut doc = html_chunks(text, None);
        let info = DocumentInfo {
            description: doc.meta.swap_remove("description").filter(|description| !description.is_empty()),
            r#type: doc.meta.swap_remove("kb:type"),
            updated: doc.meta.swap_remove("kb:updated"),
            location: Some(path.to_owned()),
        };
        (if doc.title.is_empty() { name.to_owned() } else { doc.title }, info, doc.chunks)
    } else if re!(r"(?i)\.(md|markdown)$").test(reference) {
        let doc = markdown_chunks(text, without_document_extension(name), None);
        (doc.title, DocumentInfo { location: Some(path.to_owned()), ..DocumentInfo::default() }, doc.chunks)
    } else {
        return None;
    };
    Some(IndexDocument {
        source: WIKI_SOURCE.to_owned(),
        r#ref: reference.to_owned(),
        title,
        hash: content_hash(text),
        info,
        chunks: chunks.into_iter().map(|chunk| chunk.indexed(true)).collect(),
    })
}

struct Anchor {
    path: String,
    rel: Option<String>,
}

fn quoted(found: Option<Captures<'_>>) -> Option<String> {
    let found = found?;
    found.get(1).or_else(|| found.get(2)).map(|value| value.as_str().to_owned())
}

fn href_of(tag: &str) -> Option<String> {
    quoted(re!(r#"(?:^|[^A-Za-z0-9_])(?i:href)(?-u:\s)*=(?-u:\s)*(?:"([^"]*)"|'([^']*)')"#).captures(tag).ok().flatten())
}

fn rel_of(tag: &str) -> Option<String> {
    quoted(re!(r#"(?:^|[^A-Za-z0-9_])(?i:rel)(?-u:\s)*=(?-u:\s)*(?:"([^"]*)"|'([^']*)')"#).captures(tag).ok().flatten())
}

fn anchors(reference: &str, html: &str) -> Vec<Anchor> {
    let folder = sys::dirname(reference);
    let mut out = Vec::new();
    for tag in re!(r"<[aA](?:[^A-Za-z0-9_>][^>]*)?>").find_iter(html).map_while(std::result::Result::ok) {
        let tag = tag.as_str();
        let Some(href) = href_of(tag).filter(|href| !href.is_empty() && !href.starts_with('#')) else { continue };
        if re!("^[A-Za-z][A-Za-z0-9+.-]*:").test(&href) {
            continue;
        }
        let bare = re!(r"[?#][^\n\r\x{2028}\x{2029}]*$").replace(&href, "").into_owned();
        let target = decode_uri(&bare).unwrap_or(bare);
        let rel = rel_of(tag).map(|rel| text::trim(&rel).to_owned()).filter(|rel| !rel.is_empty());
        out.push(Anchor { path: sys::normalize(&sys::join(&[&folder, &target])), rel });
    }
    out
}

fn scope_prefix(wiki: &WikiIndex) -> String {
    let prefix = format!("{}/", WikiScope::ROOT);
    if wiki.documents().iter().any(|page| page.id.starts_with(&prefix)) { prefix } else { String::new() }
}

fn is_root_index(scopes: &[String], id: &str) -> bool {
    scopes.iter().filter_map(|prefix| id.strip_prefix(prefix.as_str())).any(|rest| re!(r"(?i)^index\.(html?|md|markdown)$").test(rest))
}

fn stamp(page: &WikiPageSummary) -> String {
    format!("{}:{}", num::to_string(page.modified_at), page.size)
}

pub type CurrentWiki = Rc<dyn Fn() -> Option<Rc<WikiIndex>>>;

#[derive(Clone)]
struct WikiKnowledge {
    wiki: CurrentWiki,
    vaults: Rc<VaultWikis>,
}

pub fn wiki_knowledge_source(wiki: CurrentWiki, vaults: Rc<VaultWikis>) -> Rc<dyn KnowledgeSource> {
    Rc::new(WikiKnowledge { wiki, vaults })
}

impl WikiKnowledge {
    fn scopes(&self, index: &WikiIndex) -> Vec<String> {
        let subs = self.vaults.sub_wiki_folders(&index.vault_root);
        std::iter::once(scope_prefix(index)).chain(subs.into_iter().map(|folder| format!("{folder}/"))).collect()
    }

    fn document(&self, reference: &str) -> Option<IndexDocument> {
        let index = (self.wiki)()?;
        let summary = index.page(reference)?;
        let path = index.file_path(reference)?;
        let text = index.content(reference).ok()?;
        let doc = wiki_document(reference, &text, &path)?;
        Some(IndexDocument { hash: stamp(&summary), ..doc })
    }
}

fn rels_of(index: &WikiIndex, source: &str) -> HashMap<String, String> {
    let mut rels = HashMap::new();
    if !is_html(source) {
        return rels;
    }
    let Ok(text) = index.content(source) else { return rels };
    for anchor in anchors(source, &text) {
        let Some(rel) = anchor.rel else { continue };
        let resolved = index.resolve_existing(&anchor.path).unwrap_or(anchor.path);
        rels.entry(resolved).or_insert(rel);
    }
    rels
}

impl KnowledgeSource for WikiKnowledge {
    fn name(&self) -> KnowledgeSourceName {
        KnowledgeSourceName::Wiki
    }

    fn label(&self) -> String {
        t!("Wiki")
    }

    fn section(&self) -> Option<String> {
        Some("wiki".to_owned())
    }

    fn entries(&self) -> LocalFuture<Result<Vec<KnowledgeEntry>>> {
        let Some(index) = (self.wiki)() else { return ready(Ok(Vec::new())) };
        let source = self.clone();
        let refreshed = index.refresh_yielding(None);
        boxed(async move {
            refreshed.await;
            let scopes = source.scopes(&index);
            Ok(index
                .documents()
                .into_iter()
                .filter(|page| scopes.iter().any(|prefix| page.id.starts_with(prefix.as_str())) && !is_root_index(&scopes, &page.id))
                .map(|page| KnowledgeEntry { hash: stamp(&page), reference: page.id })
                .collect())
        })
    }

    fn load(&self, reference: &str) -> LocalFuture<Result<Option<IndexDocument>>> {
        ready(Ok(self.document(reference)))
    }

    fn target(&self, reference: &str) -> Option<KnowledgeTarget> {
        let args = IndexMap::from([("pageID".to_owned(), reference.to_owned())]);
        Some(KnowledgeTarget { section: "wiki".to_owned(), args: Some(args) })
    }

    fn describe(&self, reference: &str, _info: &DocumentInfo) -> Option<String> {
        reference.rsplit_once('/').map(|(folder, _)| folder.to_owned())
    }

    fn resolve(&self, text: &str) -> Option<String> {
        let index = (self.wiki)()?;
        let trimmed = text::trim(text);
        let clean = trimmed.strip_prefix("./").unwrap_or(trimmed);
        let direct = index.resolve_existing(clean).or_else(|| index.resolve_existing(&format!("{}/{clean}", WikiScope::ROOT)));
        if direct.is_some() {
            return direct;
        }
        let stem = file_name(without_document_extension(clean)).to_lowercase();
        if stem.is_empty() {
            return None;
        }
        let mut found = index.documents().into_iter().filter(|page| without_document_extension(file_name(&page.id)).to_lowercase() == stem);
        match (found.next(), found.next()) {
            (Some(only), None) => Some(only.id),
            _ => None,
        }
    }

    fn graph(&self) -> Option<Rc<dyn KnowledgeGraph>> {
        Some(Rc::new(self.clone()))
    }
}

impl KnowledgeGraph for WikiKnowledge {
    fn links(&self, reference: &str) -> Result<Option<KnowledgeLinks>> {
        let Some(index) = (self.wiki)().filter(|index| index.page(reference).is_some()) else { return Ok(None) };
        let mine = rels_of(&index, reference);
        let outgoing = index
            .links_of(reference)
            .into_iter()
            .filter(|target| target != reference)
            .map(|target| {
                let existing = index.resolve_existing(&target);
                let missing = existing.is_none().then_some(true);
                let reference = existing.unwrap_or(target);
                KnowledgeOutgoingLink { rel: mine.get(&reference).cloned(), reference, missing }
            })
            .collect();
        let scopes = self.scopes(&index);
        let incoming = index
            .backlinks(reference)
            .into_iter()
            .filter(|page| page.id != reference && !is_root_index(&scopes, &page.id))
            .map(|page| KnowledgeIncomingLink { rel: rels_of(&index, &page.id).remove(reference), reference: page.id })
            .collect();
        Ok(Some(KnowledgeLinks { outgoing, incoming }))
    }

    fn frame(&self) -> Option<KnowledgeFrame> {
        let index = (self.wiki)()?;
        let frame = vault_frame(&*self.vaults.rules(&index.vault_root)?)?;
        Some(KnowledgeFrame { frame_headings: frame.frame_headings, frame_head_types: frame.frame_head_types })
    }

    fn parse(&self, path: &str, text: &str) -> Result<Option<IndexDocument>> {
        Ok(wiki_document(&sys::basename(path), text, path))
    }
}
