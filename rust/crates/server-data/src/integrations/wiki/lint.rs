use std::cmp::Ordering;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::regex::Regex;
use jskit::rt::{self, LocalFuture};
use jskit::{Num, Result, num, text};
use shared_base::strings::error_message;
use shared_protocol::KnowledgeSourceName;
use soguem_tools::app::gateway::wiki::{WikiLintMention, WikiLintPair, WikiLintReport};
use soguem_tools::app::protocol::knowledge::{AppKnowledgePair, AppKnowledgePairSide, AppKnowledgeSync, KnowledgePairsArgs, KnowledgeSyncArgs};

use super::check::manifest_items;
use super::chunk::chunks_of;
use super::page::{parse_page, wiki_target};
use super::vault::{Vault, read_text, wiki_pages};
use crate::js_space::{collapse, js_space, words};
use crate::sys;

pub type LintPair = WikiLintPair;
pub type LintMention = WikiLintMention;
pub type LintReport = WikiLintReport;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FoundPairs {
    pub pairs: Vec<AppKnowledgePair>,
    pub notes: Vec<String>,
}

pub type PairsSource = Rc<dyn Fn(f64) -> LocalFuture<Result<FoundPairs>>>;

pub trait LintKnowledge {
    fn sync(&self, args: KnowledgeSyncArgs) -> LocalFuture<Result<AppKnowledgeSync>>;
    fn pairs(&self, args: KnowledgePairsArgs) -> LocalFuture<Result<Vec<AppKnowledgePair>>>;
}

pub struct LintOptions {
    pub pairs: PairsSource,
    pub top: Option<i64>,
}

pub const PAIRS_LIMIT: usize = 20_000;
const NEEDS_SERVER: &str = "겹치는 쪽·가까운 쪽은 soguem 서버의 지식 검색이 있어야 센다";

#[derive(Default)]
struct WikiRead {
    title: IndexMap<String, String>,
    kind: IndexMap<String, Option<String>>,
    raw: IndexMap<String, String>,
    links: Vec<(String, String, String)>,
    text: IndexMap<String, String>,
}

type Around = IndexMap<String, IndexSet<String>>;

fn read_wiki(vault: &Vault) -> WikiRead {
    let rules = &vault.rules.wiki;
    let wiki = sys::join(&[&vault.root, &rules.dir]);
    let mut out = WikiRead::default();
    let mut pages: Vec<(String, String)> = wiki_pages(vault).into_iter().collect();
    pages.sort_by(|(a, _), (b, _)| text::compare(a, b));
    for (rel, path) in pages {
        let Some(text) = read_text(&path) else { continue };
        let page = parse_page(&path, &text, rules);
        out.kind.insert(rel.clone(), page.meta.get(&rules.meta.r#type).cloned());
        out.raw.insert(rel.clone(), page.meta.get(&rules.meta.raw).cloned().unwrap_or_default());
        for link in page.links.iter().filter(|link| link.tag == "a") {
            let Some(dst) = wiki_target(&wiki, &path, &link.href, rules) else { continue };
            let mut rels: Vec<&str> = words(link.rel.as_deref().unwrap_or_default()).collect();
            if rels.is_empty() {
                rels.push("");
            }
            out.links.extend(rels.into_iter().map(|relation| (rel.clone(), dst.clone(), relation.to_owned())));
        }
        let frame: Vec<String> = rules.frame.headings.iter().map(|name| format!("{} > {name}", page.title)).collect();
        let chunks = chunks_of(&text, Some(&page.title), None);
        let body: Vec<String> = chunks.into_iter().filter(|chunk| !frame.contains(&chunk.heading)).map(|chunk| chunk.text).collect();
        out.text.insert(rel.clone(), body.join("\n"));
        out.title.insert(rel, page.title);
    }
    out
}

fn adjacency(wiki: &WikiRead) -> Around {
    let mut out = Around::new();
    for (a, b, _) in &wiki.links {
        if a != b && wiki.title.contains_key(b) {
            out.entry(a.clone()).or_default().insert(b.clone());
            out.entry(b.clone()).or_default().insert(a.clone());
        }
    }
    out
}

fn by_score(x: &LintPair, y: &LintPair) -> Ordering {
    let score = y.score.0.partial_cmp(&x.score.0).unwrap_or(Ordering::Equal);
    score.then_with(|| text::compare(&x.a, &y.a)).then_with(|| text::compare(&x.b, &y.b))
}

fn close_pairs(vault: &Vault, raw: &[AppKnowledgePair], wiki: &WikiRead) -> (Vec<LintPair>, Vec<LintPair>) {
    let rules = &vault.rules.wiki;
    let prefix = format!("wiki:{}/", rules.dir);
    let kind_of = |page: &str| wiki.kind.get(page).and_then(Option::as_deref);
    let framed = |side: &AppKnowledgePairSide, kind: Option<&str>| {
        let kind = side.r#type.as_deref().or(kind).unwrap_or_default();
        rules.frame.headings.iter().any(|name| side.heading == format!("{} > {name}", side.title))
            || (rules.frame.head_types.iter().any(|known| known == kind) && side.heading == side.title)
    };
    let mut best: IndexMap<(String, String), LintPair> = IndexMap::new();
    for pair in raw {
        let (Some(a), Some(b)) = (pair.a.id.strip_prefix(&prefix), pair.b.id.strip_prefix(&prefix)) else { continue };
        if a == b || !wiki.kind.contains_key(a) || !wiki.kind.contains_key(b) {
            continue;
        }
        if pair.score.0 < rules.lint.near || (framed(&pair.a, kind_of(a)) && framed(&pair.b, kind_of(b))) {
            continue;
        }
        let (mut first, mut second) = ((a, &pair.a.heading), (b, &pair.b.heading));
        if text::compare(b, a).is_lt() {
            std::mem::swap(&mut first, &mut second);
        }
        let key = (first.0.to_owned(), second.0.to_owned());
        if best.get(&key).is_none_or(|old| pair.score.0 > old.score.0) {
            let found = LintPair {
                a: key.0.clone(),
                b: key.1.clone(),
                score: Num(num::round(pair.score.0 * 1000.0) / 1000.0),
                a_heading: first.1.clone(),
                b_heading: second.1.clone(),
            };
            best.insert(key, found);
        }
    }
    let around = adjacency(wiki);
    let none = IndexSet::new();
    let (mut duplicates, mut close) = (Vec::new(), Vec::new());
    for pair in best.into_values() {
        let (near_a, near_b) = (around.get(&pair.a).unwrap_or(&none), around.get(&pair.b).unwrap_or(&none));
        if pair.score.0 >= rules.lint.duplicate && kind_of(&pair.a) == kind_of(&pair.b) {
            duplicates.push(pair);
        } else if !near_a.contains(&pair.b) && near_a.is_disjoint(near_b) {
            close.push(pair);
        }
    }
    duplicates.sort_by(by_score);
    close.sort_by(by_score);
    (duplicates, close)
}

pub(crate) fn escape_reg_exp(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for char in text.chars() {
        if ".*+?^${}()|[]\\".contains(char) {
            out.push('\\');
        }
        out.push(char);
    }
    out
}

fn is_latin(char: char) -> bool {
    char.is_ascii_alphanumeric() || matches!(char, '\u{17F}' | '\u{212A}')
}

fn count_words(pattern: &Regex, text: &str) -> i64 {
    let mut count = 0;
    let mut at = 0;
    while let Ok(Some(found)) = pattern.find_from_pos(text, at) {
        let alone = !text[..found.start()].ends_with(is_latin) && !text[found.end()..].starts_with(is_latin);
        count += i64::from(alone);
        let step = text[found.start()..].chars().next().map_or(1, char::len_utf8);
        at = if alone && found.end() > found.start() { found.end() } else { found.start() + step };
        if at > text.len() {
            break;
        }
    }
    count
}

fn mentions(vault: &Vault, wiki: &WikiRead) -> Vec<LintMention> {
    let types = &vault.rules.wiki.lint.mention_types;
    let linked: IndexSet<(&str, &str)> = wiki.links.iter().map(|(a, b, _)| (a.as_str(), b.as_str())).collect();
    let mut out = Vec::new();
    for (dst, title) in &wiki.title {
        let kind = wiki.kind.get(dst).and_then(Option::as_deref).unwrap_or_default();
        if !types.iter().any(|known| known == kind) || title.chars().count() < 2 {
            continue;
        }
        let body: Vec<String> = words(title).map(escape_reg_exp).collect();
        let Ok(pattern) = Regex::new(&format!("(?i){}", body.join(concat!("[", js_space!(), "]+")))) else { continue };
        for (src, text) in &wiki.text {
            if src == dst || linked.contains(&(src.as_str(), dst.as_str())) {
                continue;
            }
            let count = count_words(&pattern, text);
            if count > 0 {
                out.push(LintMention { src: src.clone(), dst: dst.clone(), title: title.clone(), count });
            }
        }
    }
    out.sort_by(|x, y| y.count.cmp(&x.count).then_with(|| text::compare(&x.src, &y.src)).then_with(|| text::compare(&x.dst, &y.dst)));
    out
}

pub fn knowledge_pairs(vault: &Vault, knowledge: Rc<dyn LintKnowledge>) -> PairsSource {
    let frame = vault.rules.wiki.frame.clone();
    Rc::new(move |min| {
        let (frame, knowledge) = (frame.clone(), knowledge.clone());
        let synced = knowledge.sync(KnowledgeSyncArgs { sources: Some(vec![KnowledgeSourceName::Wiki]), wait: Some(true) });
        rt::boxed(async move {
            let mut notes = Vec::new();
            let synced = synced.await?;
            if synced.pending_embeddings > 0 {
                notes.push(format!("soguem 가 아직 벡터를 채우는 조각이 {}개라 그 조각은 견주지 못했다", synced.pending_embeddings));
            }
            let args = KnowledgePairsArgs {
                min: Some(Num(min)),
                source: Some(KnowledgeSourceName::Wiki),
                limit: Some(Num(PAIRS_LIMIT as f64)),
                per_document: Some(true),
                frame_headings: Some(frame.headings),
                frame_head_types: Some(frame.head_types),
                ..Default::default()
            };
            let pairs = knowledge.pairs(args).await?;
            if pairs.len() >= PAIRS_LIMIT {
                let cut = pairs.iter().map(|pair| pair.score.0).fold(f64::INFINITY, f64::min);
                notes.push(format!("쪽 쌍이 상한 {PAIRS_LIMIT}개에 닿아 {} 아래의 쌍은 견주지 못했다", num::to_fixed(cut, 3)));
            }
            Ok(FoundPairs { pairs, notes })
        })
    })
}

fn one_way(wiki: &WikiRead) -> Vec<(String, String)> {
    let contradicts: IndexSet<(&str, &str)> =
        wiki.links.iter().filter(|(a, b, rel)| rel == "contradicts" && a != b).map(|(a, b, _)| (a.as_str(), b.as_str())).collect();
    let mut out: Vec<(String, String)> =
        contradicts.iter().filter(|(a, b)| !contradicts.contains(&(*b, *a))).map(|(a, b)| ((*a).to_owned(), (*b).to_owned())).collect();
    out.sort_by(|x, y| text::compare(&format!("{}\n{}", x.0, x.1), &format!("{}\n{}", y.0, y.1)));
    out
}

fn same_title(wiki: &WikiRead) -> Vec<(String, String)> {
    let mut by_title: IndexMap<String, Vec<&str>> = IndexMap::new();
    for (page, title) in &wiki.title {
        by_title.entry(collapse(&title.to_lowercase())).or_default().push(page);
    }
    let mut out = Vec::new();
    for group in by_title.values() {
        for (at, first) in group.iter().enumerate() {
            out.extend(group[at + 1..].iter().map(|second| ((*first).to_owned(), (*second).to_owned())));
        }
    }
    out
}

fn first_of(mut pairs: Vec<LintPair>, top: i64) -> Vec<LintPair> {
    let keep = if top < 0 { (pairs.len() as i64 + top).max(0) } else { top };
    pairs.truncate(keep as usize);
    pairs
}

pub fn lint_vault(vault: &Vault, options: LintOptions) -> LocalFuture<LintReport> {
    let wiki = read_wiki(vault);
    let targets: IndexSet<&str> = wiki.links.iter().filter(|(a, b, _)| a != b).map(|(_, b, _)| b.as_str()).collect();
    let cited: IndexSet<&str> = wiki.raw.values().flat_map(|raw| words(raw)).collect();
    let mut unsourced: Vec<String> = manifest_items(vault).into_keys().filter(|item| !cited.contains(item.as_str())).collect();
    unsourced.sort_by(|a, b| text::compare(a, b));
    let mut report = LintReport {
        orphans: wiki.title.keys().filter(|page| !targets.contains(page.as_str())).cloned().collect(),
        unsourced,
        mentions: Vec::new(),
        one_way: one_way(&wiki),
        same_title: same_title(&wiki),
        duplicates: Vec::new(),
        near: Vec::new(),
        notes: Vec::new(),
    };
    let lint = &vault.rules.wiki.lint;
    let asked = (options.pairs)(lint.duplicate.min(lint.near));
    let vault = vault.clone();
    rt::boxed(async move {
        match asked.await {
            Ok(got) => {
                report.notes.extend(got.notes);
                let (duplicates, close) = close_pairs(&vault, &got.pairs, &wiki);
                report.duplicates = duplicates;
                report.near = first_of(close, options.top.unwrap_or(20));
            }
            Err(error) => report.notes.push(format!("{NEEDS_SERVER}: {}", error_message(&error))),
        }
        report.mentions = mentions(&vault, &wiki);
        report
    })
}

fn pair_line(pair: &LintPair, dir: &str) -> String {
    let score = num::to_fixed(pair.score.0, 3);
    format!("  {score}  {dir}/{} ↔ {dir}/{}\n         {} ↔ {}", pair.a, pair.b, pair.a_heading, pair.b_heading)
}

pub fn lint_text(vault: &Vault, report: &LintReport, top: i64) -> String {
    let dir = &vault.rules.wiki.dir;
    let raw = vault.rules.raw.as_ref().map_or("raw", |raw| &raw.dir);
    let lint = &vault.rules.wiki.lint;
    let pair_lines = |pairs: &[LintPair]| pairs.iter().map(|pair| pair_line(pair, dir)).collect::<Vec<_>>();
    let sections = [
        ("들어오는 링크가 없는 쪽".to_owned(), report.orphans.iter().map(|page| format!("  {dir}/{page}")).collect()),
        ("source 쪽이 없는 원본".to_owned(), report.unsourced.iter().map(|item| format!("  {raw}/{item}")).collect()),
        (
            "제목을 적었는데 링크가 없다".to_owned(),
            report.mentions.iter().map(|m| format!("  {dir}/{} → {dir}/{}  「{}」 {}번", m.src, m.dst, m.title, m.count)).collect(),
        ),
        ("contradicts 가 한쪽에만 있다".to_owned(), report.one_way.iter().map(|(a, b)| format!("  {dir}/{a} → {dir}/{b}")).collect()),
        ("제목이 같은 쪽".to_owned(), report.same_title.iter().map(|(a, b)| format!("  {dir}/{a} ↔ {dir}/{b}")).collect()),
        (format!("겹치는 쪽 (같은 종류, {} 이상)", num::to_fixed(lint.duplicate, 2)), pair_lines(&report.duplicates)),
        (format!("이어지지 않은 가까운 쪽 ({} 이상, 위 {top}개)", num::to_fixed(lint.near, 2)), pair_lines(&report.near)),
    ];
    let mut out = Vec::new();
    for (title, lines) in sections {
        out.push(format!("{title} {}", lines.len()));
        out.extend(lines);
    }
    out.extend(report.notes.iter().map(|note| format!("주의: {note}")));
    out.join("\n")
}
