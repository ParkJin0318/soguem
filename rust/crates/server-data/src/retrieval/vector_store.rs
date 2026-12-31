use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Instant;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use jskit::rt::{LocalFuture, boxed, tick};
use jskit::{Result, bail};
use serde::{Deserialize, Serialize};

use super::embedder::dot;
use super::fusion::descending;
use crate::postgres::connection::{PgConnection, PgParameter, PgRow, text_array, vector_text};

#[derive(Clone, Debug, PartialEq)]
pub struct VectorRow {
    pub id: i64,
    pub source: String,
    pub doc: Option<String>,
    pub vector: Vec<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Scored {
    pub id: i64,
    pub score: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScoredPair {
    pub a: i64,
    pub b: i64,
    pub score: f64,
}

pub type AcceptChunk = Rc<dyn Fn(i64) -> bool>;
pub type SkipPair = Rc<dyn Fn(i64, i64) -> bool>;

pub trait VectorStore {
    fn invalidate(&self);
    fn search(&self, query: &[f32], limit: usize, sources: Option<&[String]>, docs: Option<&[String]>) -> Result<Vec<Scored>>;
    fn vector_of(&self, id: i64) -> Result<Option<Vec<f32>>>;
    fn pairs(&self, min: f64, accept: AcceptChunk, skip: SkipPair, limit: usize) -> LocalFuture<Result<Vec<ScoredPair>>>;
}

const YIELD_MS: u128 = 20;
pub const HNSW_EF_SEARCH: i64 = 200;

struct Matrix {
    ids: Vec<i64>,
    sources: Vec<String>,
    docs: Vec<Option<String>>,
    vectors: Vec<f32>,
    dim: usize,
    row_of: HashMap<i64, usize>,
}

impl Matrix {
    fn new(rows: Vec<VectorRow>) -> Option<Matrix> {
        let dim = rows.first()?.vector.len();
        let mut matrix = Matrix {
            ids: Vec::with_capacity(rows.len()),
            sources: Vec::with_capacity(rows.len()),
            docs: Vec::with_capacity(rows.len()),
            vectors: Vec::with_capacity(rows.len() * dim),
            dim,
            row_of: HashMap::with_capacity(rows.len()),
        };
        for (index, row) in rows.into_iter().enumerate() {
            matrix.ids.push(row.id);
            matrix.sources.push(row.source);
            matrix.docs.push(row.doc);
            matrix.row_of.insert(row.id, index);
            matrix.vectors.extend(row.vector.into_iter().take(dim));
            matrix.vectors.resize((index + 1) * dim, 0.0);
        }
        Some(matrix)
    }

    fn row(&self, row: usize) -> &[f32] {
        &self.vectors[row * self.dim..(row + 1) * self.dim]
    }
}

pub struct MemoryVectorStore {
    load: Box<dyn Fn() -> Result<Vec<VectorRow>>>,
    matrix: RefCell<Option<Rc<Matrix>>>,
    loaded: Cell<bool>,
}

impl MemoryVectorStore {
    pub fn new(load: impl Fn() -> Result<Vec<VectorRow>> + 'static) -> Self {
        MemoryVectorStore { load: Box::new(load), matrix: RefCell::new(None), loaded: Cell::new(false) }
    }

    fn current(&self) -> Result<Option<Rc<Matrix>>> {
        if !self.loaded.replace(true) {
            let matrix = Matrix::new((self.load)()?).map(Rc::new);
            *self.matrix.borrow_mut() = matrix;
        }
        Ok(self.matrix.borrow().clone())
    }
}

impl VectorStore for MemoryVectorStore {
    fn invalidate(&self) {
        *self.matrix.borrow_mut() = None;
        self.loaded.set(false);
    }

    fn search(&self, query: &[f32], limit: usize, sources: Option<&[String]>, docs: Option<&[String]>) -> Result<Vec<Scored>> {
        let Some(matrix) = self.current()?.filter(|matrix| matrix.dim == query.len()) else { return Ok(Vec::new()) };
        let allowed: Option<HashSet<&String>> = sources.map(|sources| sources.iter().collect());
        let within: Option<HashSet<&str>> = docs.map(|docs| docs.iter().map(String::as_str).collect());
        let mut scored: Vec<Scored> = (0..matrix.ids.len())
            .filter(|row| allowed.as_ref().is_none_or(|allowed| allowed.contains(&matrix.sources[*row])))
            .filter(|row| within.as_ref().is_none_or(|within| within.contains(matrix.docs[*row].as_deref().unwrap_or(""))))
            .map(|row| Scored { id: matrix.ids[row], score: dot(matrix.row(row), query, 0) })
            .collect();
        scored.sort_by(|a, b| descending(a.score, b.score));
        scored.truncate(limit);
        Ok(scored)
    }

    fn vector_of(&self, id: i64) -> Result<Option<Vec<f32>>> {
        let Some(matrix) = self.current()? else { return Ok(None) };
        Ok(matrix.row_of.get(&id).map(|row| matrix.row(*row).to_vec()))
    }

    fn pairs(&self, min: f64, accept: AcceptChunk, skip: SkipPair, limit: usize) -> LocalFuture<Result<Vec<ScoredPair>>> {
        let current = self.current();
        boxed(async move {
            let Some(matrix) = current? else { return Ok(Vec::new()) };
            let rows: Vec<usize> = (0..matrix.ids.len()).filter(|row| accept(matrix.ids[*row])).collect();
            let mut out = Vec::new();
            let mut started = Instant::now();
            for (x, ra) in rows.iter().enumerate() {
                if started.elapsed().as_millis() > YIELD_MS {
                    tick().await;
                    started = Instant::now();
                }
                for rb in &rows[x + 1..] {
                    let (a, b) = (matrix.ids[*ra], matrix.ids[*rb]);
                    if skip(a, b) {
                        continue;
                    }
                    let score = dot(matrix.row(*ra), matrix.row(*rb), 0);
                    if score >= min {
                        out.push(ScoredPair { a, b, score });
                    }
                }
            }
            out.sort_by(|p, q| descending(p.score, q.score));
            out.truncate(limit);
            Ok(out)
        })
    }
}

pub fn decode_vector_send(bytes: &[u8]) -> Result<Vec<f32>> {
    let dim = bytes.first_chunk::<2>().map_or(0, |head| i16::from_be_bytes(*head).max(0) as usize);
    let Some(body) = bytes.get(4..4 + dim * 4) else { bail!("Out of bounds access") };
    Ok(body.as_chunks::<4>().0.iter().map(|value| f32::from_be_bytes([value[0], value[1], value[2], value[3]])).collect())
}

fn decode_base64(text: &str) -> Result<Vec<f32>> {
    let packed: String = text.split_ascii_whitespace().collect();
    decode_vector_send(&STANDARD.decode(packed)?)
}

fn scored(rows: Vec<PgRow>) -> Vec<Scored> {
    rows.iter().map(|row| Scored { id: row.int("id"), score: row.number("score") }).collect()
}

pub struct PgVectorStore {
    db: Rc<PgConnection>,
    chunks: String,
    memory: MemoryVectorStore,
}

impl PgVectorStore {
    pub fn new(db: Rc<PgConnection>, chunks: impl Into<String>) -> Self {
        let chunks = chunks.into();
        let (from, table) = (db.clone(), chunks.clone());
        PgVectorStore { db, chunks, memory: MemoryVectorStore::new(move || load_all(&from, &table)) }
    }

    fn search_documents(&self, query: &[f32], limit: usize, sources: Option<&[String]>, docs: &[String]) -> Result<Vec<Scored>> {
        if docs.is_empty() {
            return Ok(Vec::new());
        }
        let filter = if sources.is_some() { " AND source = ANY($4::text[])" } else { "" };
        let mut params: Vec<PgParameter> = vec![vector_text(query).into(), limit.into(), text_array(docs).into()];
        params.extend(sources.map(|sources| text_array(sources).into()));
        let rows = self.db.query(
            &format!(
                "SELECT id, score FROM (
         SELECT id, -(embedding <#> $1::vector) AS score FROM {}
         WHERE doc = ANY($3::text[]) AND dense AND embedding IS NOT NULL{filter} OFFSET 0
       ) scored ORDER BY score DESC, id LIMIT $2",
                self.chunks
            ),
            &params,
        )?;
        Ok(scored(rows))
    }
}

impl VectorStore for PgVectorStore {
    fn invalidate(&self) {
        self.memory.invalidate();
    }

    fn search(&self, query: &[f32], limit: usize, sources: Option<&[String]>, docs: Option<&[String]>) -> Result<Vec<Scored>> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(docs) = docs {
            return self.search_documents(query, limit, sources, docs);
        }
        let filter = if sources.is_some() { " AND source = ANY($3::text[])" } else { "" };
        let mut params: Vec<PgParameter> = vec![vector_text(query).into(), limit.into()];
        params.extend(sources.map(|sources| text_array(sources).into()));
        self.db.transaction(|| {
            self.db.script(&format!("SET LOCAL hnsw.ef_search = {HNSW_EF_SEARCH}; SET LOCAL hnsw.iterative_scan = strict_order;"))?;
            let rows = self.db.query(
                &format!(
                    "SELECT id, -(embedding <#> $1::vector) AS score FROM {}
         WHERE dense AND embedding IS NOT NULL{filter} ORDER BY embedding <#> $1::vector LIMIT $2",
                    self.chunks
                ),
                &params,
            )?;
            Ok(scored(rows))
        })
    }

    fn vector_of(&self, id: i64) -> Result<Option<Vec<f32>>> {
        let row =
            self.db.get(&format!("SELECT encode(vector_send(embedding), 'base64') AS bytes FROM {} WHERE id = $1 AND dense", self.chunks), &[id.into()])?;
        row.as_ref().and_then(|row| row.get("bytes")).map(decode_base64).transpose()
    }

    fn pairs(&self, min: f64, accept: AcceptChunk, skip: SkipPair, limit: usize) -> LocalFuture<Result<Vec<ScoredPair>>> {
        self.memory.pairs(min, accept, skip, limit)
    }
}

fn load_all(db: &PgConnection, chunks: &str) -> Result<Vec<VectorRow>> {
    let rows = db.query(
        &format!(
            "SELECT c.id, c.source, c.doc, encode(vector_send(c.embedding), 'base64') AS bytes FROM {chunks} c
       WHERE c.dense AND c.embedding IS NOT NULL ORDER BY c.id"
        ),
        &[],
    )?;
    rows.iter()
        .map(|row| Ok(VectorRow { id: row.int("id"), source: row.text("source"), doc: row.owned("doc"), vector: decode_base64(&row.text("bytes"))? }))
        .collect()
}
