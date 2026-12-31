use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::regex::RegexExt;
use jskit::rt::{LocalFuture, boxed};
use jskit::{Result, Value, bail, json, num, re};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use shared_base::t;

use super::chunk::Chunk;
use super::embedder::document_text;
use super::lexical::bigrams;
use super::vector_store::{AcceptChunk, PgVectorStore, Scored, ScoredPair, SkipPair, VectorStore};
use crate::pg_params;
use crate::postgres::connection::{PgConnection, PgParameter, PgRow, text_array, vector_text};
use crate::postgres::temporary::temporary_schema;

const SCHEMA: &str = "2";
pub const KNOWLEDGE_SCHEMA: &str = "knowledge";
const INSERT_BATCH: usize = 100;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexDocument {
    pub source: String,
    pub r#ref: String,
    pub title: String,
    pub hash: String,
    pub info: DocumentInfo,
    pub chunks: Vec<IndexChunk>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IndexChunk {
    #[serde(flatten)]
    pub chunk: Chunk,
    pub dense: bool,
}

impl Chunk {
    pub fn indexed(self, dense: bool) -> IndexChunk {
        IndexChunk { chunk: self, dense }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DocumentInfo {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredChunk {
    pub id: i64,
    #[serde(rename = "docID")]
    pub doc_id: String,
    pub source: String,
    pub r#ref: String,
    pub title: String,
    pub info: DocumentInfo,
    pub ord: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    pub heading: String,
    pub text: String,
    pub dense: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexStats {
    pub documents: IndexMap<String, i64>,
    pub chunks: i64,
    pub dense_chunks: i64,
    pub embedded_chunks: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StoredDocument {
    pub source: String,
    pub r#ref: String,
    pub title: String,
    pub info: DocumentInfo,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PendingEmbedding {
    pub key: String,
    pub heading: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyedVector {
    pub key: String,
    pub vector: Vec<f32>,
}

pub fn document_id(source: &str, r#ref: &str) -> String {
    format!("{source}:{}", r#ref)
}

pub fn chunk_key(heading: &str, text: &str) -> String {
    Sha256::digest(document_text(heading, text)).iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn lexical_body(heading: &str, text: &str) -> String {
    bigrams(&format!("{heading}\n{text}")).join(" ")
}

fn quote(name: &str) -> Result<String> {
    if !re!("^[a-z_][a-z0-9_]*$").test(name) {
        bail!("{}", t!("Can't use this as a schema name: {name}", name = name));
    }
    Ok(format!("\"{name}\""))
}

pub struct KnowledgeIndex {
    db: Rc<PgConnection>,
    schema_name: String,
    s: String,
    vectors: PgVectorStore,
    garbage_held: Cell<bool>,
}

impl KnowledgeIndex {
    pub fn open(db: &Rc<PgConnection>, schema: Option<&str>) -> Result<Rc<KnowledgeIndex>> {
        let schema_name = schema.unwrap_or(KNOWLEDGE_SCHEMA);
        let s = quote(schema_name)?;
        db.script(&format!("CREATE SCHEMA IF NOT EXISTS {s}; CREATE TABLE IF NOT EXISTS {s}.meta(key text PRIMARY KEY, value text NOT NULL);"))?;
        let index = KnowledgeIndex {
            db: db.clone(),
            schema_name: schema_name.to_string(),
            vectors: PgVectorStore::new(db.clone(), format!("{s}.chunks")),
            s,
            garbage_held: Cell::new(false),
        };
        if index.meta_values()?.get("schema").map(String::as_str) != Some(SCHEMA) {
            index.recreate()?;
        }
        Ok(Rc::new(index))
    }

    pub fn temporary() -> Result<Rc<KnowledgeIndex>> {
        let found = temporary_schema(Some("knowledge"))?;
        KnowledgeIndex::open(&found.connection, Some(&found.schema))
    }

    pub fn schema(&self) -> &str {
        &self.schema_name
    }

    pub fn close(&self) {
        self.vectors.invalidate();
    }

    fn recreate(&self) -> Result<()> {
        let s = &self.s;
        self.db.transaction(|| {
            self.db.script(&format!(
                "
        DROP TABLE IF EXISTS {s}.chunks, {s}.docs, {s}.vectors CASCADE;
        DELETE FROM {s}.meta;
        CREATE TABLE {s}.docs(id text PRIMARY KEY, source text NOT NULL, ref text NOT NULL, title text NOT NULL, hash text NOT NULL, info text NOT NULL);
        CREATE INDEX docs_source ON {s}.docs(source);
        CREATE TABLE {s}.chunks(
          id integer GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
          doc text NOT NULL REFERENCES {s}.docs(id) ON DELETE CASCADE,
          source text NOT NULL,
          ord integer NOT NULL,
          anchor text,
          heading text NOT NULL,
          text text NOT NULL,
          dense boolean NOT NULL,
          key text NOT NULL,
          body text NOT NULL,
          embedding vector
        );
        CREATE INDEX chunks_doc ON {s}.chunks(doc);
        CREATE INDEX chunks_key ON {s}.chunks(key);
        CREATE INDEX chunks_source ON {s}.chunks(source);
        CREATE INDEX chunks_bm25 ON {s}.chunks USING bm25(body) WITH (text_config = 'simple', k1 = 1.2, b = 0.75);
        CREATE TABLE {s}.vectors(key text PRIMARY KEY, embedding vector NOT NULL);
      "
            ))?;
            self.set_meta("schema", SCHEMA)
        })
    }

    fn meta_values(&self) -> Result<IndexMap<String, String>> {
        let rows = self.db.query(&format!("SELECT key, value FROM {}.meta", self.s), &[])?;
        Ok(rows.iter().map(|row| (row.text("key"), row.text("value"))).collect())
    }

    fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            &format!("INSERT INTO {}.meta(key, value) VALUES ($1, $2) ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value", self.s),
            pg_params![key, value],
        )?;
        Ok(())
    }

    pub fn use_model(&self, model_id: &str, dim: i64) -> Result<bool> {
        let want = format!("{model_id}#{dim}");
        if self.meta_values()?.get("model") == Some(&want) {
            return Ok(false);
        }
        if dim <= 0 {
            bail!("{}", t!("Not a vector dimension: {dim}", dim = dim));
        }
        let s = &self.s;
        self.db.transaction(|| {
            self.db.script(&format!(
                "
        DROP INDEX IF EXISTS {s}.chunks_embedding;
        DELETE FROM {s}.vectors;
        UPDATE {s}.chunks SET embedding = NULL WHERE embedding IS NOT NULL;
        ALTER TABLE {s}.vectors ALTER COLUMN embedding TYPE vector({dim});
        ALTER TABLE {s}.chunks ALTER COLUMN embedding TYPE vector({dim});
        CREATE INDEX chunks_embedding ON {s}.chunks USING hnsw (embedding vector_ip_ops) WHERE dense;
      "
            ))?;
            self.set_meta("model", &want)
        })?;
        self.garbage_held.set(false);
        self.vectors.invalidate();
        Ok(true)
    }

    pub fn model(&self) -> Result<Option<String>> {
        Ok(self.meta_values()?.shift_remove("model"))
    }

    pub fn hashes(&self, source: &str) -> Result<IndexMap<String, String>> {
        let rows = self.db.query(&format!("SELECT ref, hash FROM {}.docs WHERE source = $1", self.s), pg_params![source])?;
        Ok(rows.iter().map(|row| (row.text("ref"), row.text("hash"))).collect())
    }

    pub fn put(&self, doc: &IndexDocument) -> Result<()> {
        let id = document_id(&doc.source, &doc.r#ref);
        let s = &self.s;
        self.db.transaction(|| {
            self.db.execute(&format!("DELETE FROM {s}.docs WHERE id = $1"), pg_params![&id])?;
            self.db.execute(
                &format!("INSERT INTO {s}.docs(id, source, ref, title, hash, info) VALUES ($1, $2, $3, $4, $5, $6)"),
                pg_params![&id, &doc.source, &doc.r#ref, &doc.title, &doc.hash, json::stringify(&doc.info)],
            )?;
            for batch in doc.chunks.chunks(INSERT_BATCH) {
                const WIDTH: usize = 9;
                let values: Vec<String> = (0..batch.len())
                    .map(|index| {
                        let columns: Vec<String> = (1..=WIDTH).map(|column| format!("${}", index * WIDTH + column)).collect();
                        format!("({})", columns.join(", "))
                    })
                    .collect();
                let params: Vec<PgParameter> = batch
                    .iter()
                    .flat_map(|IndexChunk { chunk, dense }| -> [PgParameter; WIDTH] {
                        [
                            (&id).into(),
                            (&doc.source).into(),
                            chunk.ord.into(),
                            (&chunk.anchor).into(),
                            (&chunk.heading).into(),
                            (&chunk.text).into(),
                            (*dense).into(),
                            chunk_key(&chunk.heading, &chunk.text).into(),
                            lexical_body(&chunk.heading, &chunk.text).into(),
                        ]
                    })
                    .collect();
                self.db.execute(
                    &format!("INSERT INTO {s}.chunks(doc, source, ord, anchor, heading, text, dense, key, body) VALUES {}", values.join(", ")),
                    &params,
                )?;
            }
            self.db.execute(
                &format!("UPDATE {s}.chunks c SET embedding = v.embedding FROM {s}.vectors v WHERE c.doc = $1 AND c.dense AND v.key = c.key"),
                pg_params![&id],
            )
        })?;
        self.vectors.invalidate();
        Ok(())
    }

    pub fn remove(&self, source: &str, r#ref: &str) -> Result<()> {
        self.db.execute(&format!("DELETE FROM {}.docs WHERE id = $1", self.s), pg_params![document_id(source, r#ref)])?;
        self.vectors.invalidate();
        Ok(())
    }

    pub fn pending_embeddings(&self, limit: i64) -> Result<Vec<PendingEmbedding>> {
        let s = &self.s;
        let rows = self.db.query(
            &format!(
                "SELECT c.key AS key, min(c.heading) AS heading, min(c.text) AS text FROM {s}.chunks c
       LEFT JOIN {s}.vectors v ON v.key = c.key
       WHERE c.dense AND v.key IS NULL GROUP BY c.key ORDER BY min(c.id) LIMIT $1"
            ),
            pg_params![limit],
        )?;
        Ok(rows.iter().map(|row| PendingEmbedding { key: row.text("key"), heading: row.text("heading"), text: row.text("text") }).collect())
    }

    pub fn put_vectors(&self, rows: &[KeyedVector]) -> Result<()> {
        let s = &self.s;
        self.db.transaction(|| {
            for row in rows {
                let text = vector_text(&row.vector);
                self.db.execute(
                    &format!("INSERT INTO {s}.vectors(key, embedding) VALUES ($1, $2::vector) ON CONFLICT (key) DO UPDATE SET embedding = EXCLUDED.embedding"),
                    pg_params![&row.key, &text],
                )?;
                self.db.execute(&format!("UPDATE {s}.chunks SET embedding = $2::vector WHERE key = $1 AND dense"), pg_params![&row.key, &text])?;
            }
            Ok(())
        })?;
        self.vectors.invalidate();
        Ok(())
    }

    pub fn adopt_vectors(&self, model_id: &str, dim: i64, rows: &[KeyedVector]) -> Result<i64> {
        self.use_model(model_id, dim)?;
        let s = &self.s;
        let mut adopted = 0;
        for batch in rows.chunks(INSERT_BATCH) {
            let batch: Vec<&KeyedVector> = batch.iter().filter(|row| row.vector.len() as i64 == dim).collect();
            if batch.is_empty() {
                continue;
            }
            let values: Vec<String> = (0..batch.len()).map(|index| format!("(${}, ${}::vector)", index * 2 + 1, index * 2 + 2)).collect();
            let params: Vec<PgParameter> = batch.iter().flat_map(|row| -> [PgParameter; 2] { [(&row.key).into(), vector_text(&row.vector).into()] }).collect();
            adopted +=
                self.db.execute(&format!("INSERT INTO {s}.vectors(key, embedding) VALUES {} ON CONFLICT (key) DO NOTHING", values.join(", ")), &params)?;
        }
        self.db.execute(
            &format!("UPDATE {s}.chunks c SET embedding = v.embedding FROM {s}.vectors v WHERE c.dense AND c.embedding IS NULL AND v.key = c.key"),
            &[],
        )?;
        if adopted > 0 {
            self.garbage_held.set(true);
        }
        self.vectors.invalidate();
        Ok(adopted)
    }

    pub fn release_garbage(&self) {
        self.garbage_held.set(false);
    }

    pub fn collect_garbage(&self) -> Result<i64> {
        if self.garbage_held.get() {
            return Ok(0);
        }
        let s = &self.s;
        let changes = self.db.execute(&format!("DELETE FROM {s}.vectors v WHERE NOT EXISTS (SELECT 1 FROM {s}.chunks c WHERE c.key = v.key)"), &[])?;
        if changes > 0 {
            self.vectors.invalidate();
        }
        Ok(changes)
    }

    pub fn lexical(&self, query: &str, limit: usize, sources: Option<&[String]>, docs: Option<&[String]>) -> Result<Vec<i64>> {
        if query.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(docs) = docs {
            return self.lexical_in_documents(query, limit, docs);
        }
        let filter = if sources.is_some() { "WHERE source = ANY($3::text[])" } else { "" };
        let mut params: Vec<PgParameter> = vec![query.into(), limit.into()];
        params.extend(sources.map(|sources| text_array(sources).into()));
        let (s, name) = (&self.s, &self.schema_name);
        let rows = self.db.query(
            &format!(
                "SELECT id FROM (
         SELECT id, body <@> to_bm25query($1, '{name}.chunks_bm25') AS score FROM {s}.chunks {filter}
         ORDER BY body <@> to_bm25query($1, '{name}.chunks_bm25') LIMIT $2
       ) ranked WHERE score < 0"
            ),
            &params,
        )?;
        Ok(rows.iter().map(|row| row.int("id")).collect())
    }

    fn lexical_in_documents(&self, query: &str, limit: usize, docs: &[String]) -> Result<Vec<i64>> {
        if docs.is_empty() {
            return Ok(Vec::new());
        }
        let rows = self.db.query(
            &format!(
                "SELECT id FROM (
         SELECT id, body <@> to_bm25query($1, '{}.chunks_bm25') AS score FROM {}.chunks WHERE doc = ANY($3::text[]) OFFSET 0
       ) scored WHERE score < 0 ORDER BY score, id LIMIT $2",
                self.schema_name, self.s
            ),
            pg_params![query, limit, text_array(docs)],
        )?;
        Ok(rows.iter().map(|row| row.int("id")).collect())
    }

    pub fn dense(&self, query: &[f32], limit: usize, sources: Option<&[String]>, docs: Option<&[String]>) -> Result<Vec<i64>> {
        Ok(self.dense_scored(query, limit, sources, docs)?.into_iter().map(|row| row.id).collect())
    }

    pub fn dense_scored(&self, query: &[f32], limit: usize, sources: Option<&[String]>, docs: Option<&[String]>) -> Result<Vec<Scored>> {
        let Some(model) = self.model()? else { return Ok(Vec::new()) };
        if num::parse(model.rsplit('#').next().unwrap_or("")) != query.len() as f64 {
            return Ok(Vec::new());
        }
        self.vectors.search(query, limit, sources, docs)
    }

    pub fn vector_of(&self, chunk_id: i64) -> Result<Option<Vec<f32>>> {
        self.vectors.vector_of(chunk_id)
    }

    pub fn dense_pairs(&self, min: f64, accept: AcceptChunk, limit: usize, skip: Option<SkipPair>) -> LocalFuture<Result<Vec<ScoredPair>>> {
        let rows = match self.db.query(&format!("SELECT id, doc FROM {}.chunks WHERE dense", self.s), &[]) {
            Ok(rows) => rows,
            Err(error) => return boxed(async move { Err(error) }),
        };
        let doc_of: HashMap<i64, String> = rows.iter().map(|row| (row.int("id"), row.text("doc"))).collect();
        let skip: SkipPair = Rc::new(move |a, b| doc_of.get(&a) == doc_of.get(&b) || skip.as_ref().is_some_and(|skip| skip(a, b)));
        self.vectors.pairs(min, accept, skip, limit)
    }

    pub fn chunks(&self, ids: &[i64]) -> Result<IndexMap<i64, StoredChunk>> {
        if ids.is_empty() {
            return Ok(IndexMap::new());
        }
        let list: Vec<String> = ids.iter().map(i64::to_string).collect();
        let rows = self.db.query(
            &format!(
                "SELECT c.id, c.doc, d.source, d.ref, d.title, d.info, c.ord, c.anchor, c.heading, c.text, c.dense
       FROM {s}.chunks c JOIN {s}.docs d ON d.id = c.doc WHERE c.id = ANY($1::int[])",
                s = self.s
            ),
            pg_params![format!("{{{}}}", list.join(","))],
        )?;
        let mut by_id: HashMap<i64, StoredChunk> = rows.iter().map(|row| (row.int("id"), stored_chunk(row))).collect();
        Ok(ids.iter().filter_map(|id| by_id.remove(id).map(|chunk| (*id, chunk))).collect())
    }

    pub fn document_chunks(&self, doc_id: &str) -> Result<Vec<StoredChunk>> {
        let rows = self.db.query(
            &format!(
                "SELECT c.id, c.doc, d.source, d.ref, d.title, d.info, c.ord, c.anchor, c.heading, c.text, c.dense
       FROM {s}.chunks c JOIN {s}.docs d ON d.id = c.doc WHERE c.doc = $1 ORDER BY c.ord, c.id",
                s = self.s
            ),
            pg_params![doc_id],
        )?;
        Ok(rows.iter().map(stored_chunk).collect())
    }

    pub fn documents_with_prefix(&self, prefix: &str, limit: i64) -> Result<Vec<String>> {
        let mut pattern = String::new();
        for letter in prefix.to_lowercase().chars() {
            if matches!(letter, '\\' | '%' | '_') {
                pattern.push('\\');
            }
            pattern.push(letter);
        }
        pattern.push('%');
        let rows = self.db.query(&format!("SELECT id FROM {}.docs WHERE lower(id) LIKE $1 ORDER BY id LIMIT $2", self.s), pg_params![pattern, limit])?;
        Ok(rows.iter().map(|row| row.text("id")).collect())
    }

    pub fn documents_under(&self, prefix: &str, limit: i64) -> Result<Vec<String>> {
        let rows = self.db.query(&format!("SELECT id FROM {}.docs WHERE starts_with(id, $1) ORDER BY id LIMIT $2", self.s), pg_params![prefix, limit])?;
        Ok(rows.iter().map(|row| row.text("id")).collect())
    }

    pub fn document(&self, doc_id: &str) -> Result<Option<StoredDocument>> {
        let row = self.db.get(&format!("SELECT source, ref, title, info FROM {}.docs WHERE id = $1", self.s), pg_params![doc_id])?;
        Ok(row.map(|row| StoredDocument { source: row.text("source"), r#ref: row.text("ref"), title: row.text("title"), info: parse_info(&row.text("info")) }))
    }

    pub fn stats(&self) -> Result<IndexStats> {
        let documents = self.db.query(&format!("SELECT source, count(*) AS n FROM {}.docs GROUP BY source", self.s), &[])?;
        let row = self.db.get(
            &format!(
                "SELECT count(*) AS chunks, count(*) FILTER (WHERE dense) AS dense, count(*) FILTER (WHERE dense AND embedding IS NOT NULL) AS embedded FROM {}.chunks",
                self.s
            ),
            &[],
        )?;
        let count = |name: &str| row.as_ref().map_or(0, |row| row.int(name));
        Ok(IndexStats {
            documents: documents.iter().map(|row| (row.text("source"), row.int("n"))).collect(),
            chunks: count("chunks"),
            dense_chunks: count("dense"),
            embedded_chunks: count("embedded"),
        })
    }
}

fn stored_chunk(row: &PgRow) -> StoredChunk {
    StoredChunk {
        id: row.int("id"),
        doc_id: row.text("doc"),
        source: row.text("source"),
        r#ref: row.text("ref"),
        title: row.text("title"),
        info: parse_info(&row.text("info")),
        ord: row.int("ord"),
        anchor: row.owned("anchor"),
        heading: row.text("heading"),
        text: row.text("text"),
        dense: row.flag("dense"),
    }
}

fn parse_info(text: &str) -> DocumentInfo {
    let value = json::parse(text).unwrap_or(Value::Null);
    let read = |name: &str| value.get(name).and_then(Value::as_str).map(str::to_string);
    DocumentInfo { description: read("description"), r#type: read("type"), updated: read("updated"), location: read("location") }
}
