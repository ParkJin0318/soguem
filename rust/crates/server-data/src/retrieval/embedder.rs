use std::cell::Cell;

use jskit::rt::{LocalFuture, ready};
use jskit::{Result, text};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EmbedderDocument {
    pub heading: String,
    pub text: String,
}

pub trait Embedder {
    fn model_id(&self) -> String;
    fn dim(&self) -> i64;
    fn documents(&self, items: &[EmbedderDocument]) -> LocalFuture<Result<Vec<Vec<f32>>>>;
    fn query(&self, text: &str) -> LocalFuture<Result<Vec<f32>>>;
}

pub trait Reranker {
    fn model_id(&self) -> String;
    fn rerank(&self, query: &str, documents: &[String]) -> LocalFuture<Result<Vec<f64>>>;
}

pub const QUERY_PREFIX: &str = "task: search result | query: ";

pub fn document_text(heading: &str, text: &str) -> String {
    format!("title: {} | text: {text}", if heading.is_empty() { "none" } else { heading })
}

pub fn query_text(query: &str) -> String {
    format!("{QUERY_PREFIX}{query}")
}

pub fn normalize(vector: &[f32]) -> Vec<f32> {
    let length = vector.iter().fold(0.0, |sum, value| sum + f64::from(*value) * f64::from(*value)).sqrt();
    if length == 0.0 {
        return vector.to_vec();
    }
    vector.iter().map(|value| (f64::from(*value) / length) as f32).collect()
}

#[derive(Debug, Default)]
pub struct FakeEmbedder {
    pub calls: Cell<i64>,
}

impl FakeEmbedder {
    pub const MODEL_ID: &'static str = "fake-bigram-hash";
    pub const DIM: usize = 64;

    pub fn new() -> Self {
        Self::default()
    }

    pub fn vector(&self, text: &str) -> Vec<f32> {
        let mut out = vec![0.0f32; Self::DIM];
        let letters: Vec<char> = text.chars().filter(|letter| !text::is_space(*letter)).collect();
        for pair in letters.windows(2) {
            let mut hash: u32 = 2_166_136_261;
            let mut units = [0u16; 2];
            for letter in pair {
                for unit in letter.encode_utf16(&mut units) {
                    hash = (hash ^ u32::from(*unit)).wrapping_mul(16_777_619);
                }
            }
            out[hash as usize % Self::DIM] += 1.0;
        }
        normalize(&out)
    }
}

impl Embedder for FakeEmbedder {
    fn model_id(&self) -> String {
        Self::MODEL_ID.to_string()
    }

    fn dim(&self) -> i64 {
        Self::DIM as i64
    }

    fn documents(&self, items: &[EmbedderDocument]) -> LocalFuture<Result<Vec<Vec<f32>>>> {
        self.calls.set(self.calls.get() + 1);
        ready(Ok(items.iter().map(|item| self.vector(&format!("{} {}", item.heading, item.text))).collect()))
    }

    fn query(&self, text: &str) -> LocalFuture<Result<Vec<f32>>> {
        ready(Ok(self.vector(text)))
    }
}

impl Reranker for FakeEmbedder {
    fn model_id(&self) -> String {
        Self::MODEL_ID.to_string()
    }

    fn rerank(&self, query: &str, documents: &[String]) -> LocalFuture<Result<Vec<f64>>> {
        let query = self.vector(query);
        ready(Ok(documents.iter().map(|document| dot(&self.vector(document), &query, 0)).collect()))
    }
}

pub fn dot(a: &[f32], b: &[f32], offset: usize) -> f64 {
    a[offset..].iter().zip(b).fold(0.0, |sum, (left, right)| sum + f64::from(*left) * f64::from(*right))
}
