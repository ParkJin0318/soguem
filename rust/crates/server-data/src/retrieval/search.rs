use std::rc::Rc;

use indexmap::IndexMap;
use jskit::Result;
use serde::{Deserialize, Serialize};

use super::embedder::{Embedder, Reranker};
use super::fusion::{RrfOptions, descending, rrf};
use super::knowledge_index::{KnowledgeIndex, StoredChunk};
use super::lexical::bm25_query;
use crate::js_space::{collapse, words};

pub const CANDIDATES: usize = 100;
pub const LEX_WEIGHT: f64 = 0.5;
pub const RERANK_DOCUMENTS: usize = 10;
pub const RERANK_CHUNKS: usize = 2;
pub const RERANK_WITHIN: usize = 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SearchOptions {
    pub k: Option<usize>,
    pub sources: Option<Vec<String>>,
    pub rerank: Option<bool>,
    pub weights: Option<(f64, f64)>,
    pub within: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub rank: i64,
    #[serde(rename = "docID")]
    pub doc_id: String,
    pub source: String,
    pub r#ref: String,
    pub title: String,
    pub heading: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    pub snippet: String,
    pub text: String,
    pub chunk: StoredChunk,
}

#[derive(Clone, Default)]
pub struct SearchModels {
    pub embedder: Option<Rc<dyn Embedder>>,
    pub reranker: Option<Rc<dyn Reranker>>,
}

fn hit(index: usize, chunk: StoredChunk, query: &str) -> SearchHit {
    SearchHit {
        rank: index as i64 + 1,
        doc_id: chunk.doc_id.clone(),
        source: chunk.source.clone(),
        r#ref: chunk.r#ref.clone(),
        title: chunk.title.clone(),
        heading: chunk.heading.clone(),
        anchor: chunk.anchor.clone(),
        snippet: snippet(&chunk.text, query, None),
        text: chunk.text.clone(),
        chunk,
    }
}

fn rerank_text(chunk: &StoredChunk) -> String {
    format!("{}\n{}\n{}", chunk.title, chunk.heading, chunk.text)
}

pub async fn search(index: &KnowledgeIndex, models: &SearchModels, query: &str, options: SearchOptions) -> Result<Vec<SearchHit>> {
    let k = options.k.unwrap_or(10);
    let (lex_weight, dense_weight) = options.weights.unwrap_or((LEX_WEIGHT, 1.0));
    let embedder = models.embedder.as_ref().filter(|_| dense_weight > 0.0);
    let reranker = models.reranker.as_ref().filter(|_| options.rerank.unwrap_or(true));
    let (sources, within) = (options.sources.as_deref(), options.within.as_deref());
    let lexical = if lex_weight > 0.0 { index.lexical(&bm25_query(query), CANDIDATES, sources, within)? } else { Vec::new() };
    let dense = match embedder {
        Some(embedder) => index.dense(&embedder.query(query).await?, CANDIDATES, sources, within)?,
        None => Vec::new(),
    };
    let fused = if dense.is_empty() {
        lexical.into_iter().take(CANDIDATES).collect()
    } else {
        rrf(&[lexical, dense], RrfOptions { limit: Some(CANDIDATES), weights: Some(vec![lex_weight, dense_weight]), k: None })?
    };
    let rows = index.chunks(&fused)?;
    if within.is_some() {
        return search_within(reranker, query, rows, k).await;
    }
    let mut documents: IndexMap<String, Vec<StoredChunk>> = IndexMap::new();
    for row in rows.into_values() {
        documents.entry(row.doc_id.clone()).or_default().push(row);
    }
    let mut order: Vec<String> = documents.keys().cloned().collect();
    let mut best = IndexMap::new();
    if let Some(reranker) = reranker.filter(|_| !order.is_empty()) {
        (order, best) = rerank(reranker, query, &documents, &order).await?;
    }
    order.truncate(k);
    Ok(order
        .iter()
        .filter_map(|doc| best.shift_remove(doc).or_else(|| documents.get(doc)?.first().cloned()))
        .enumerate()
        .map(|(index, chunk)| hit(index, chunk, query))
        .collect())
}

async fn search_within(reranker: Option<&Rc<dyn Reranker>>, query: &str, mut chunks: IndexMap<i64, StoredChunk>, k: usize) -> Result<Vec<SearchHit>> {
    let mut order: Vec<i64> = chunks.keys().copied().collect();
    if let Some(reranker) = reranker.filter(|_| !order.is_empty()) {
        let head: Vec<String> = chunks.values().take(RERANK_WITHIN).map(rerank_text).collect();
        let scores = reranker.rerank(query, &head).await?;
        let mut reranked: Vec<(i64, f64)> = order.iter().take(RERANK_WITHIN).copied().zip(padded(scores, head.len())).collect();
        reranked.sort_by(|a, b| descending(a.1, b.1));
        let first = reranked.into_iter().map(|(id, _)| id).chain(order.iter().skip(RERANK_WITHIN).copied()).collect();
        let limit = Some(order.len());
        order = rrf(&[first, order], RrfOptions { limit, ..Default::default() })?;
    }
    order.truncate(k);
    Ok(order.iter().filter_map(|id| chunks.shift_remove(id)).enumerate().map(|(index, chunk)| hit(index, chunk, query)).collect())
}

fn padded(mut scores: Vec<f64>, length: usize) -> Vec<f64> {
    scores.resize(length, f64::NEG_INFINITY);
    scores
}

async fn rerank(
    reranker: &Rc<dyn Reranker>,
    query: &str,
    documents: &IndexMap<String, Vec<StoredChunk>>,
    order: &[String],
) -> Result<(Vec<String>, IndexMap<String, StoredChunk>)> {
    let candidates: Vec<(&String, &StoredChunk)> =
        order.iter().take(RERANK_DOCUMENTS).flat_map(|doc| documents[doc].iter().take(RERANK_CHUNKS).map(move |chunk| (doc, chunk))).collect();
    let texts: Vec<String> = candidates.iter().map(|(_, chunk)| rerank_text(chunk)).collect();
    let scores = padded(reranker.rerank(query, &texts).await?, texts.len());
    let mut top: IndexMap<&String, (f64, &StoredChunk)> = IndexMap::new();
    for ((doc, chunk), score) in candidates.into_iter().zip(scores) {
        if top.get(doc).is_none_or(|(before, _)| score > *before) {
            top.insert(doc, (score, chunk));
        }
    }
    let mut reranked: Vec<&String> = top.keys().copied().collect();
    reranked.sort_by(|a, b| descending(top[*a].0, top[*b].0));
    let first = reranked.into_iter().chain(order.iter().filter(|doc| !top.contains_key(doc))).cloned().collect();
    let order = rrf(&[first, order.to_vec()], RrfOptions { limit: Some(order.len()), ..Default::default() })?;
    let best = top.into_iter().map(|(doc, (_, chunk))| (doc.clone(), chunk.clone())).collect();
    Ok((order, best))
}

pub fn snippet(text: &str, query: &str, width: Option<usize>) -> String {
    let width = width.unwrap_or(160);
    let joined = collapse(text);
    let length = joined.chars().count();
    let at = words(query).filter_map(|word| joined.find(word)).min().map_or(0, |at| joined[..at].chars().count());
    let start = at.saturating_sub(width / 4);
    let piece: String = joined.chars().skip(start).take(width).collect();
    format!("{}{piece}{}", if start > 0 { "…" } else { "" }, if start + width < length { "…" } else { "" })
}
