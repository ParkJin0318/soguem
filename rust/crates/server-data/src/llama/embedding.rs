use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::future::try_join_all;
use jskit::rt::{LocalFuture, boxed};
use jskit::{Result, bail, value};
use serde::Deserialize;
use shared_base::t;

use super::llama_server::LlamaServer;
use super::models::{EMBEDDING_MODEL, RERANK_MODEL};
use crate::retrieval::embedder::{Embedder, EmbedderDocument, Reranker, document_text, normalize, query_text};

const MAX_TOKENS: usize = 1024;
const BATCH: usize = 16;
const RERANK_MAX_TOKENS: usize = 512;
const PAIR_SPECIALS: usize = 3;
const EMBEDDING_DIM: usize = 768;

#[derive(Deserialize)]
struct Tokens {
    tokens: Vec<i64>,
}

#[derive(Deserialize)]
struct EmbeddingRow {
    index: i64,
    embedding: Vec<f64>,
}

#[derive(Deserialize)]
struct Embeddings {
    data: Vec<EmbeddingRow>,
}

struct EmbeddingCalls {
    server: Rc<LlamaServer>,
    tokens: Cell<usize>,
    wrap: RefCell<Option<Vec<i64>>>,
}

impl EmbeddingCalls {
    async fn ids(&self, text: &str) -> Result<Vec<i64>> {
        let known = self.wrap.borrow().clone();
        let wrap = match known {
            Some(wrap) => wrap,
            None => {
                let wrap = self.server.post::<Tokens>("/tokenize", &value!({ "content": "", "add_special": true })).await?.tokens;
                self.wrap.replace(Some(wrap.clone()));
                wrap
            }
        };
        let mut body = self.server.tokenize(text, Some(false)).await?;
        body.truncate(MAX_TOKENS.saturating_sub(wrap.len()));
        let (bos, eos) = wrap.split_at(wrap.len().min(1));
        Ok([bos, &body, eos].concat())
    }

    async fn embed(&self, texts: Vec<String>) -> Result<Vec<Vec<f32>>> {
        let mut out = Vec::with_capacity(texts.len());
        for batch in texts.chunks(BATCH) {
            let input = try_join_all(batch.iter().map(|text| self.ids(text))).await?;
            self.tokens.set(self.tokens.get() + input.iter().map(Vec::len).sum::<usize>());
            let mut rows = self.server.post::<Embeddings>("/v1/embeddings", &value!({ "input": input })).await?.data;
            rows.sort_by_key(|row| row.index);
            for row in rows {
                if row.embedding.len() != EMBEDDING_DIM {
                    bail!(
                        "{}",
                        t!("The embedding has {embeddingCount} dimensions (expected {dim})", embeddingCount = row.embedding.len(), dim = EMBEDDING_DIM,)
                    );
                }
                let vector: Vec<f32> = row.embedding.into_iter().map(|value| value as f32).collect();
                out.push(normalize(&vector));
            }
        }
        Ok(out)
    }
}

pub struct LlamaEmbedder(Rc<EmbeddingCalls>);

impl LlamaEmbedder {
    pub fn new(server: Rc<LlamaServer>) -> Self {
        LlamaEmbedder(Rc::new(EmbeddingCalls { server, tokens: Cell::new(0), wrap: RefCell::default() }))
    }

    pub fn server(&self) -> &Rc<LlamaServer> {
        &self.0.server
    }

    pub fn tokens(&self) -> usize {
        self.0.tokens.get()
    }
}

impl Embedder for LlamaEmbedder {
    fn model_id(&self) -> String {
        EMBEDDING_MODEL.id.to_owned()
    }

    fn dim(&self) -> i64 {
        EMBEDDING_DIM as i64
    }

    fn documents(&self, items: &[EmbedderDocument]) -> LocalFuture<Result<Vec<Vec<f32>>>> {
        let calls = self.0.clone();
        let texts = items.iter().map(|item| document_text(&item.heading, &item.text)).collect();
        boxed(async move { calls.embed(texts).await })
    }

    fn query(&self, text: &str) -> LocalFuture<Result<Vec<f32>>> {
        let calls = self.0.clone();
        let text = query_text(text);
        boxed(async move { calls.embed(vec![text]).await?.pop().ok_or_else(|| jskit::err!("llama-server(embedding) /v1/embeddings: no data")) })
    }
}

pub struct LlamaReranker {
    pub server: Rc<LlamaServer>,
}

impl LlamaReranker {
    pub fn new(server: Rc<LlamaServer>) -> Self {
        LlamaReranker { server }
    }
}

async fn fit(server: &Rc<LlamaServer>, room: usize, document: &str) -> Result<String> {
    #[derive(Deserialize)]
    struct Content {
        content: String,
    }
    let ids = server.tokenize(document, None).await?;
    if ids.len() <= room {
        return Ok(document.to_owned());
    }
    Ok(server.post::<Content>("/detokenize", &value!({ "tokens": &ids[..room] })).await?.content)
}

async fn rerank(server: Rc<LlamaServer>, query: String, documents: Vec<String>) -> Result<Vec<f64>> {
    #[derive(Deserialize)]
    struct Scored {
        index: usize,
        relevance_score: f64,
    }
    #[derive(Deserialize)]
    struct Ranking {
        results: Vec<Scored>,
    }
    if documents.is_empty() {
        return Ok(Vec::new());
    }
    let used = server.tokenize(&query, None).await?.len();
    let room = (RERANK_MAX_TOKENS - PAIR_SPECIALS).saturating_sub(used).max(1);
    let fitted = try_join_all(documents.iter().map(|document| fit(&server, room, document))).await?;
    let ranking: Ranking = server.post("/v1/rerank", &value!({ "query": query, "documents": fitted })).await?;
    let mut scores = vec![0.0; documents.len()];
    for result in ranking.results {
        if let Some(score) = scores.get_mut(result.index) {
            *score = result.relevance_score;
        }
    }
    Ok(scores)
}

impl Reranker for LlamaReranker {
    fn model_id(&self) -> String {
        RERANK_MODEL.id.to_owned()
    }

    fn rerank(&self, query: &str, documents: &[String]) -> LocalFuture<Result<Vec<f64>>> {
        boxed(rerank(self.server.clone(), query.to_owned(), documents.to_vec()))
    }
}
