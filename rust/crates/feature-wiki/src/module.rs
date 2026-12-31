use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use indexmap::IndexSet;
use jskit::rt::{self, Deferred, LocalFuture, Timer, boxed, ready};
use jskit::{Error, Result, num, text, time};
use server_data::{WikiFolderNode, WikiGraphFilter, WikiIndex, html_metadata, mark_parts, query_terms};
use server_host::{AppHost, AppModule, BaseServices, KnowledgeSeam, Parts, WikiSeam};
use shared_base::{
    FrontmatterValue, characters, deleting_path_extension, error_message, last_path_component, parse_frontmatter, split_frontmatter, t,
    trim_whitespaces_and_newlines,
};
use shared_content::wiki::{WikiDocumentFormat, WikiFileKind, WikiGraphNodeKind, WikiScope, wiki_document_format, wiki_file_kind};
use shared_protocol::{
    KnowledgeSearchArgs, KnowledgeSourceName, WikiFileRef, WikiGraphArgs, WikiGraphScope, WikiGraphValue, WikiImageValue, WikiLinkResolution, WikiMetadataRow,
    WikiPageRef, WikiPageValue, WikiSearchHitValue, WikiStateValue, WikiTreeNode, intents, topics,
};

use crate::knowledge_source::wiki_knowledge_source;
use crate::vault_index_watcher::{VaultIndexWatcher, VaultIndexWatcherOptions};
use crate::vault_rules::VaultWikis;
use crate::wiki_files::{read_wiki_file, wiki_image_source};
use crate::wiki_html::html_for_view;
use crate::wiki_preview::link_preview;
use crate::wiki_render::{OutgoingLinks, classify_link, link_target, outgoing_links, rewrite_for_view, wikilink_resolver};

const SEARCH_LIMIT: i64 = 40;

pub const WIKI_MODULE: &str = "wiki";

pub const WIKI_TOPIC: &str = "wiki";

pub const WIKI_PAGE_MAX_CHARACTERS: usize = 1_000_000;

fn oversize_message(length: usize) -> String {
    let millions = num::to_fixed(length as f64 / 1_000_000.0, 1);
    t!("This page is too large to open (about {millions} million characters). The file may be damaged. Open it in an editor to check.", millions = millions)
}

#[derive(Clone, Default)]
pub struct WikiOptions {
    pub initial_refresh_delay_ms: Option<u64>,
    pub index_watcher: Option<Rc<VaultIndexWatcher>>,
}

const DEFAULT_INITIAL_REFRESH_DELAY_MS: u64 = 150;

pub fn install(host: &Rc<AppHost>, options: WikiOptions) -> Result<Rc<WikiModule>> {
    let module = Rc::new_cyclic(|me: &Weak<WikiModule>| {
        let watcher = options.index_watcher.unwrap_or_else(|| {
            let me = me.clone();
            VaultIndexWatcher::new(VaultIndexWatcherOptions {
                on_quiet: Rc::new(move |_| {
                    if let Some(knowledge) = me.upgrade().and_then(|module| module.knowledge()) {
                        knowledge.changed(KnowledgeSourceName::Wiki);
                    }
                    ready(Ok(()))
                }),
                quiet_ms: None,
                watch: None,
            })
        });
        WikiModule {
            me: me.clone(),
            host: Rc::downgrade(host),
            initial_refresh_delay_ms: options.initial_refresh_delay_ms.unwrap_or(DEFAULT_INITIAL_REFRESH_DELAY_MS),
            index_watcher: watcher,
            vaults: Rc::default(),
            services: RefCell::default(),
            tree: RefCell::default(),
            tree_source: RefCell::default(),
            refreshing: Cell::default(),
            revision: Cell::default(),
            refresh: RefCell::default(),
            bootstrapped_once: Cell::default(),
            initial_refresh_pending: Cell::default(),
            initial_timer: RefCell::default(),
            closed: Cell::default(),
        }
    });
    module.register(host)?;
    Ok(module)
}

struct RunningRefresh {
    index: Rc<WikiIndex>,
    done: Deferred<()>,
}

pub struct WikiModule {
    me: Weak<WikiModule>,
    host: Weak<AppHost>,
    initial_refresh_delay_ms: u64,
    index_watcher: Rc<VaultIndexWatcher>,
    vaults: Rc<VaultWikis>,
    services: RefCell<Option<Rc<BaseServices>>>,
    tree: RefCell<Option<WikiTreeNode>>,
    tree_source: RefCell<Option<Rc<WikiIndex>>>,
    refreshing: Cell<bool>,
    revision: Cell<i64>,
    refresh: RefCell<Option<RunningRefresh>>,
    bootstrapped_once: Cell<bool>,
    initial_refresh_pending: Cell<bool>,
    initial_timer: RefCell<Option<Timer>>,
    closed: Cell<bool>,
}

impl WikiModule {
    fn register(self: &Rc<Self>, host: &Rc<AppHost>) -> Result<()> {
        if let Some(knowledge) = self.knowledge() {
            let me = self.me.clone();
            knowledge.register(wiki_knowledge_source(Rc::new(move || me.upgrade()?.wiki()), self.vaults.clone()));
        }
        let me = self.clone();
        host.handle::<intents::WikiRefresh>(async move |_| {
            me.refresh_now().wait().await;
            Ok(())
        })?;
        let me = self.clone();
        host.handle::<intents::WikiPage>(async move |args| me.wiki_page(&args.id))?;
        let me = self.clone();
        host.handle::<intents::WikiImage>(async move |args| me.wiki_image(&args.from, &args.href))?;
        let me = self.clone();
        host.handle::<intents::WikiSearch>(async move |args| me.wiki_search(&args.query, args.limit, args.rerank.unwrap_or(false)).await)?;
        let me = self.clone();
        host.handle::<intents::WikiGraph>(async move |args| me.wiki_graph(args).await)?;
        let me = self.clone();
        host.handle::<intents::WikiResolveLink>(async move |args| me.resolve_link(&args.from, &args.href).await)?;
        let me = self.clone();
        host.handle::<intents::WikiPreview>(async move |args| link_preview(&*me.require_wiki()?, &args.from, &args.href))
    }

    fn knowledge(&self) -> Option<Rc<dyn KnowledgeSeam>> {
        self.host.upgrade()?.module::<dyn KnowledgeSeam>("knowledge")
    }

    fn wiki(&self) -> Option<Rc<WikiIndex>> {
        self.services.borrow().as_ref()?.wiki.clone()
    }

    fn require_wiki(&self) -> Result<Rc<WikiIndex>> {
        self.wiki().ok_or_else(|| Error::msg(t!("Couldn't find the vault.")))
    }

    fn is_current(&self, wiki: &Rc<WikiIndex>) -> bool {
        self.wiki().is_some_and(|current| Rc::ptr_eq(&current, wiki))
    }

    fn publish(&self) {
        let value = WikiStateValue {
            available: self.wiki().is_some(),
            refreshing: self.refreshing.get(),
            tree: self.tree.borrow().clone(),
            revision: self.revision.get(),
        };
        if let Some(host) = self.host.upgrade() {
            host.publish_topic::<topics::Wiki>(&value);
        }
    }

    fn drop_tree(&self) {
        self.tree.take();
        self.tree_source.take();
    }

    fn refresh_now(self: &Rc<Self>) -> Deferred<()> {
        let Some(wiki) = self.wiki() else {
            self.drop_tree();
            self.publish();
            return Deferred::resolved(());
        };
        if let Some(running) = self.refresh.borrow().as_ref().filter(|running| Rc::ptr_eq(&running.index, &wiki)) {
            return running.done.clone();
        }
        self.refreshing.set(true);
        self.publish();
        let me = self.clone();
        let index = wiki.clone();
        let done = rt::start(async move {
            let _ = rt::caught(me.scan(&index)).await;
            let own = me.refresh.borrow().as_ref().is_some_and(|running| Rc::ptr_eq(&running.index, &index));
            if own {
                me.refresh.take();
                me.refreshing.set(false);
                me.publish();
            }
        });
        self.refresh.replace(Some(RunningRefresh { index: wiki, done: done.clone() }));
        done
    }

    async fn scan(&self, wiki: &Rc<WikiIndex>) {
        rt::sleep(0).await;
        let changed = !wiki.refresh_yielding(None).await.is_empty;
        let tree = wiki.tree();
        if !self.is_current(wiki) {
            return;
        }
        let same_source = self.tree_source.borrow().as_ref().is_some_and(|source| Rc::ptr_eq(source, wiki));
        if changed || !same_source {
            self.revision.set(self.revision.get() + 1);
        }
        self.tree.replace(Some(tree_value(tree)));
        self.tree_source.replace(Some(wiki.clone()));
    }

    fn wiki_page(&self, id: &str) -> Result<WikiPageValue> {
        let wiki = self.require_wiki()?;
        if let Some(kind) = wiki_file_kind(id) {
            return Ok(wiki_file_page(&wiki, id, kind));
        }
        let summary = wiki.page(id);
        let page_id = summary.as_ref().map_or_else(|| id.to_owned(), |page| page.id.clone());
        let mut content = wiki.content(&page_id).ok();
        let length = content.as_deref().map_or(0, text::len);
        let unreadable_reason = (length > WIKI_PAGE_MAX_CHARACTERS).then(|| oversize_message(length));
        if unreadable_reason.is_some() {
            content = None;
        }
        let mut page = WikiPageValue {
            title: summary.as_ref().map_or_else(|| deleting_path_extension(last_path_component(&page_id)).to_owned(), |page| page.title.clone()),
            modified_at: summary.map(|page| iso(page.modified_at)),
            file_path: wiki.file_path(&page_id),
            unreadable_reason,
            backlinks: wiki.backlinks(&page_id).into_iter().map(|page| WikiPageRef { id: page.id, title: page.title }).collect(),
            ..WikiPageValue::default()
        };
        if let Some(content) = content {
            let OutgoingLinks { outgoing, broken } = outgoing_links(&wiki, &page_id, &content);
            page.outgoing = outgoing;
            page.broken = broken;
            if wiki_document_format(&page_id) == Some(WikiDocumentFormat::Html) {
                let view = html_for_view(&wiki, &page_id, &content)?;
                page.metadata = html_metadata(&content).into_iter().map(|field| WikiMetadataRow { key: field.key, values: field.values }).collect();
                page.html = Some(view.html);
                page.outline = Some(view.outline);
                page.html_plain = view.html_plain;
            } else {
                let split = split_frontmatter(&content);
                page.metadata = split.frontmatter_text.as_deref().map(metadata_rows).unwrap_or_default();
                page.markdown = Some(rewrite_for_view(&split.body, &page_id, &*wikilink_resolver(&wiki, &page_id)));
            }
        }
        page.id = page_id;
        Ok(page)
    }

    fn wiki_image(&self, from: &str, href: &str) -> Result<WikiImageValue> {
        let wiki = self.require_wiki()?;
        let target = link_target(from, href).ok_or_else(|| Error::msg(t!("This image isn't inside the vault.")))?;
        Ok(WikiImageValue { src: wiki_image_source(&wiki, &target.path)? })
    }

    async fn wiki_search(&self, query: &str, limit: Option<i64>, rerank: bool) -> Result<Vec<WikiSearchHitValue>> {
        let Some(wiki) = self.wiki() else { return Ok(Vec::new()) };
        let trimmed = trim_whitespaces_and_newlines(query);
        if characters(trimmed).len() < 2 {
            return Ok(Vec::new());
        }
        let terms = query_terms(trimmed);
        if let Some(knowledge) = self.knowledge()
            && knowledge.documents(KnowledgeSourceName::Wiki)? > 0
        {
            let args = KnowledgeSearchArgs {
                query: trimmed.to_owned(),
                sources: Some(vec![KnowledgeSourceName::Wiki]),
                k: Some(limit.unwrap_or(SEARCH_LIMIT)),
                rerank: Some(rerank),
                ..KnowledgeSearchArgs::default()
            };
            match knowledge.search(args).await {
                Ok(found) => {
                    let hit = |hit: soguem_tools::AppKnowledgeHit| WikiSearchHitValue {
                        id: hit.id.strip_prefix("wiki:").unwrap_or(&hit.id).to_owned(),
                        title: hit.title,
                        snippet: mark_parts(&hit.snippet, &terms),
                    };
                    return Ok(found.hits.into_iter().map(hit).collect());
                }
                Err(error) => jskit::console_error!("[wiki] 지식 검색 실패, 전문 검색으로: {}", error_message(error)),
            }
        }
        let hits = wiki.search(trimmed, limit.and_then(|limit| usize::try_from(limit).ok()));
        Ok(hits.into_iter().map(|hit| WikiSearchHitValue { id: hit.id, title: hit.title, snippet: mark_parts(&hit.snippet, &terms) }).collect())
    }

    async fn wiki_graph(self: &Rc<Self>, args: WikiGraphArgs) -> Result<WikiGraphValue> {
        let scope = args.scope.unwrap_or(WikiGraphScope::Wiki);
        let include_orphans = args.include_orphans.unwrap_or(true);
        let wiki = self.require_wiki()?;
        self.refresh_now().wait().await;
        let query = trim_whitespaces_and_newlines(args.search.as_deref().unwrap_or_default());
        let searching = characters(query).len() >= 2;
        let mut wiki_folders = vec![WikiScope::ROOT.to_owned()];
        wiki_folders.extend(self.vaults.sub_wiki_folders(&wiki.vault_root));
        let in_wiki = |id: &str| wiki_folders.iter().any(|folder| id.strip_prefix(folder.as_str()).is_some_and(|rest| rest.starts_with('/')));
        let mut only: Option<IndexSet<String>> = None;
        if searching {
            let mut found: IndexSet<String> = self.wiki_search(query, Some(SEARCH_LIMIT), false).await?.into_iter().map(|hit| hit.id).collect();
            if scope == WikiGraphScope::Vault {
                let hits = wiki.search(query, Some(wiki.page_count().max(1)));
                found.extend(hits.into_iter().map(|hit| hit.id).filter(|id| !in_wiki(id)));
            }
            only = Some(found);
        }
        let folders = (scope == WikiGraphScope::Wiki).then_some(wiki_folders.as_slice());
        let filter = WikiGraphFilter { only, include_orphans: Some(include_orphans) };
        let snapshot = wiki.graph(folders, args.include_unresolved.unwrap_or(true), &filter);
        let pages = snapshot.nodes.iter().filter(|node| node.kind == WikiGraphNodeKind::Page).count();
        let filtered = searching || !include_orphans;
        Ok(WikiGraphValue {
            stats_label: t!(
                "{pages, plural, one {# page} other {# pages}} · {nodesCount} unresolved · {edgesCount, plural, one {# link} other {# links}}",
                pages = pages,
                nodesCount = snapshot.nodes.len() - pages,
                edgesCount = snapshot.edges.len()
            ),
            empty_title: if filtered { t!("No pages match.") } else { t!("No pages to show.") },
            empty_message: if filtered {
                t!("Clear the filters in the graph settings.")
            } else if scope == WikiGraphScope::Wiki {
                t!("Add pages (Markdown or HTML) under {root}/ in the vault.", root = WikiScope::ROOT)
            } else {
                t!("Add pages (Markdown or HTML) to the vault.")
            },
            nodes: snapshot.nodes,
            edges: snapshot.edges,
        })
    }

    async fn resolve_link(self: &Rc<Self>, from: &str, href: &str) -> Result<WikiLinkResolution> {
        let wiki = self.require_wiki()?;
        let refresh = || {
            let done = self.refresh_now();
            boxed(async move { done.wait().await })
        };
        Ok(classify_link(&wiki, from, href, refresh).await)
    }
}

impl WikiSeam for WikiModule {
    fn refresh_wiki(&self) -> LocalFuture<Result<()>> {
        let Some(me) = self.me.upgrade() else { return ready(Ok(())) };
        let done = me.refresh_now();
        boxed(async move {
            done.wait().await;
            Ok(())
        })
    }
}

impl AppModule for WikiModule {
    fn name(&self) -> &str {
        WIKI_MODULE
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn WikiSeam>(self)
    }

    fn assembled(self: Rc<Self>, services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        self.services.replace(Some(services));
        if let Some(knowledge) = self.knowledge() {
            knowledge.changed(KnowledgeSourceName::Wiki);
        }
        match self.wiki() {
            None => {
                self.drop_tree();
                self.index_watcher.stop();
            }
            Some(wiki) => self.index_watcher.start(&wiki.vault_root),
        }
        self.publish();
        if self.bootstrapped_once.get() {
            self.refresh_now();
        }
        ready(Ok(()))
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.bootstrapped_once.set(true);
        self.initial_refresh_pending.set(true);
        ready(Ok(()))
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.publish();
        if self.closed.get() || !self.initial_refresh_pending.replace(false) {
            return ready(Ok(()));
        }
        let me = self.me.clone();
        let timer = rt::set_timeout(self.initial_refresh_delay_ms, move || {
            if let Some(module) = me.upgrade() {
                module.initial_timer.take();
                module.refresh_now();
            }
        });
        self.initial_timer.replace(Some(timer));
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.closed.set(true);
        if let Some(timer) = self.initial_timer.take() {
            timer.clear();
        }
        self.index_watcher.stop();
        ready(Ok(()))
    }
}

fn iso(seconds: f64) -> String {
    time::iso((seconds * 1000.0) as i64)
}

fn wiki_file_page(wiki: &WikiIndex, id: &str, kind: WikiFileKind) -> WikiPageValue {
    let file_id = wiki.file(id).map_or_else(|| id.to_owned(), |file| file.id);
    let read = read_wiki_file(wiki, &file_id, kind);
    WikiPageValue {
        title: last_path_component(&file_id).to_owned(),
        id: file_id,
        modified_at: read.modified_at.map(iso),
        file_path: read.file_path,
        image: read.image,
        text: read.text,
        unreadable_reason: read.unreadable_reason,
        ..WikiPageValue::default()
    }
}

fn metadata_rows(frontmatter: &str) -> Vec<WikiMetadataRow> {
    let values = |value| match value {
        FrontmatterValue::List { items } => items,
        FrontmatterValue::Scalar { value } if value.is_empty() => Vec::new(),
        FrontmatterValue::Scalar { value } => vec![value],
    };
    parse_frontmatter(frontmatter).fields.into_iter().map(|field| WikiMetadataRow { key: field.key, values: values(field.value) }).collect()
}

fn tree_value(node: WikiFolderNode) -> WikiTreeNode {
    WikiTreeNode {
        name: node.name,
        rel_path: node.rel_path,
        folders: node.folders.into_iter().map(tree_value).collect(),
        pages: node.pages.into_iter().map(|page| WikiPageRef { id: page.id, title: page.title }).collect(),
        files: node.files.into_iter().map(|file| WikiFileRef { id: file.id, title: file.name, kind: file.kind }).collect(),
    }
}
