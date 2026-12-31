use std::cmp::Ordering;

use indexmap::IndexMap;
use jskit::Num;
use jskit::num::round;
use serde::{Deserialize, Serialize};

const K: usize = 10;
const RESAMPLES: usize = 10_000;

pub type Relevance = IndexMap<String, f64>;
pub type Runs = IndexMap<String, Vec<String>>;
pub type Summary = IndexMap<String, Num>;

#[derive(Debug, Clone, Deserialize)]
pub struct Query {
    pub id: String,
    pub query: String,
    pub relevant: Relevance,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Bootstrap {
    pub diff: Num,
    pub ci95: [Num; 2],
}

fn gain(grades: impl Iterator<Item = f64>) -> f64 {
    grades.take(K).enumerate().map(|(at, grade)| grade / (at as f64 + 2.0).log2()).fold(0.0, |sum, part| sum + part)
}

pub fn ndcg(ranked: &[String], relevant: &Relevance) -> f64 {
    let mut ideal: Vec<f64> = relevant.values().copied().collect();
    ideal.sort_by(|left, right| right.total_cmp(left));
    gain(ranked.iter().map(|doc| relevant.get(doc).copied().unwrap_or(0.0))) / gain(ideal.into_iter())
}

pub fn recall(ranked: &[String], relevant: &Relevance, k: usize) -> f64 {
    ranked.iter().take(k).filter(|doc| relevant.contains_key(*doc)).count() as f64 / relevant.len() as f64
}

pub fn mrr(ranked: &[String], relevant: &Relevance) -> f64 {
    ranked.iter().take(K).position(|doc| relevant.contains_key(doc)).map_or(0.0, |at| 1.0 / (at as f64 + 1.0))
}

pub fn answered(ranked: &[String], relevant: &Relevance, k: usize) -> f64 {
    let best = relevant.values().copied().fold(f64::NEG_INFINITY, f64::max);
    if ranked.iter().take(k).any(|doc| relevant.get(doc) == Some(&best)) { 1.0 } else { 0.0 }
}

fn ranked<'a>(runs: &'a Runs, query: &Query) -> &'a [String] {
    runs.get(&query.id).map(Vec::as_slice).unwrap_or_default()
}

pub fn summarize(queries: &[Query], runs: &Runs) -> Summary {
    let count = queries.len() as f64;
    let mean = |measure: &dyn Fn(&[String], &Relevance) -> f64| {
        let sum = queries.iter().fold(0.0, |sum, query| sum + measure(ranked(runs, query), &query.relevant));
        Num(round(1000.0 * sum / count) / 10.0)
    };
    let rows = [
        ("nDCG@10", mean(&ndcg)),
        ("A@1", mean(&|ranked, relevant| answered(ranked, relevant, 1))),
        ("A@5", mean(&|ranked, relevant| answered(ranked, relevant, 5))),
        ("R@10", mean(&|ranked, relevant| recall(ranked, relevant, K))),
        ("MRR@10", mean(&mrr)),
        ("n", Num(count)),
    ];
    rows.into_iter().map(|(name, value)| (name.to_owned(), value)).collect()
}

/// The seeded generator keeps the interval the same from run to run.
pub fn bootstrap(queries: &[Query], from: &Runs, to: &Runs) -> Bootstrap {
    let gains: Vec<f64> = queries.iter().map(|query| (ndcg(ranked(to, query), &query.relevant) - ndcg(ranked(from, query), &query.relevant)) * 100.0).collect();
    let count = gains.len() as f64;
    let mut seed = 1.0_f64;
    let mut random = || {
        seed = (seed * 1_103_515_245.0 + 12_345.0) % 2_147_483_648.0;
        seed / 2_147_483_648.0
    };
    let mut resample = || gains.iter().fold(0.0, |sum, _| sum + gains[(random() * count) as usize]) / count;
    let mut means: Vec<f64> = (0..RESAMPLES).map(|_| resample()).collect();
    means.sort_by(|left, right| left.partial_cmp(right).unwrap_or(Ordering::Equal));
    let hundredth = |value: f64| Num(round(value * 100.0) / 100.0);
    let at = |share: f64| hundredth(means[(RESAMPLES as f64 * share) as usize]);
    Bootstrap { diff: hundredth(gains.iter().fold(0.0, |sum, gain| sum + gain) / count), ci95: [at(0.025), at(0.975)] }
}

pub fn same_top1(queries: &[Query], left: &Runs, right: &Runs) -> Num {
    let same = queries.iter().filter(|query| ranked(left, query).first() == ranked(right, query).first()).count();
    Num(round(1000.0 * same as f64 / queries.len() as f64) / 10.0)
}

/// Milliseconds: the mean and the 90th percentile, rounded.
pub fn latency(times: &[f64]) -> (Num, Num) {
    let mut sorted = times.to_vec();
    sorted.sort_by(f64::total_cmp);
    let mean = sorted.iter().fold(0.0, |sum, time| sum + time) / sorted.len().max(1) as f64;
    let p90 = sorted.get((sorted.len() as f64 * 0.9) as usize).copied().unwrap_or(0.0);
    (Num(round(mean)), Num(round(p90)))
}
