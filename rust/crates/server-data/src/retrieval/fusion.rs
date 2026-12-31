use std::cmp::Ordering;
use std::hash::Hash;

use indexmap::IndexMap;
use jskit::{Result, bail};
use shared_base::t;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RrfOptions {
    pub k: Option<f64>,
    pub limit: Option<usize>,
    pub weights: Option<Vec<f64>>,
}

pub(crate) fn descending(left: f64, right: f64) -> Ordering {
    (right + 0.0).total_cmp(&(left + 0.0))
}

pub fn rrf<T: Clone + Eq + Hash>(rankings: &[Vec<T>], options: RrfOptions) -> Result<Vec<T>> {
    let k = options.k.unwrap_or(60.0);
    let limit = options.limit.unwrap_or(100);
    let weights = options.weights.unwrap_or_else(|| vec![1.0; rankings.len()]);
    if weights.len() != rankings.len() {
        bail!("{}", t!("The number of rankings and weights differ"));
    }
    let mut score: IndexMap<&T, f64> = IndexMap::new();
    for (ranking, weight) in rankings.iter().zip(weights) {
        for (rank, id) in ranking.iter().enumerate() {
            *score.entry(id).or_insert(0.0) += weight / (k + rank as f64 + 1.0);
        }
    }
    let mut entries: Vec<(&T, f64)> = score.into_iter().collect();
    entries.sort_by(|a, b| descending(a.1, b.1));
    Ok(entries.into_iter().take(limit).map(|(id, _)| id.clone()).collect())
}
