use std::cell::RefCell;

use futures::future::try_join_all;
use indexmap::IndexMap;
use jskit::json::display;
use jskit::rt::LocalFuture;
use jskit::{Result, Value, err, num};
use serde::Serialize;
use shared_session::AgentKind;

use crate::retrieval_eval::flags::Flags;

pub const ONBOARDING_SCENARIOS: [&str; 5] = ["onboard-dev", "onboard-pm", "onboard-default", "onboard-full", "onboard-designer"];
pub const SUMMARY_SCENARIOS: [&str; 1] = ["summary-sync"];

pub type Metrics = IndexMap<String, Value>;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RunRecord {
    pub scenario: String,
    pub index: usize,
    pub metrics: Metrics,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub label: String,
    pub runs: usize,
    pub concurrency: usize,
    pub scenarios: Vec<String>,
    pub onboarding_agent: Option<AgentKind>,
    pub onboarding_model: Option<String>,
    pub summary_agent: Option<AgentKind>,
    pub summary_model: Option<String>,
}

pub fn all_scenarios() -> impl Iterator<Item = &'static str> {
    ONBOARDING_SCENARIOS.into_iter().chain(SUMMARY_SCENARIOS)
}

const FLAGS: [&str; 8] =
    ["--label", "--runs", "--concurrency", "--scenarios", "--onboarding-model", "--onboarding-agent", "--summary-agent", "--summary-model"];

pub fn knows_all(args: &[String]) -> bool {
    Flags::new(args.to_vec()).only(&FLAGS)
}

pub fn options(args: Vec<String>) -> Result<Options> {
    let flags = Flags::new(args);
    let filled = |name: &str| flags.value(name).filter(|value| !value.is_empty()).map(str::to_owned);
    let agent = |name: &str| filled(name).map(|agent| AgentKind::parse(&agent).ok_or_else(|| err!("모르는 에이전트: {agent}"))).transpose();
    let count = |name: &str, fallback: f64| flags.number(name, fallback).max(0.0) as usize;
    Ok(Options {
        label: flags.value("--label").unwrap_or("run").to_owned(),
        runs: count("--runs", 2.0),
        concurrency: count("--concurrency", 4.0),
        scenarios: flags.list("--scenarios").unwrap_or_else(|| all_scenarios().map(str::to_owned).collect()),
        onboarding_agent: agent("--onboarding-agent")?,
        onboarding_model: filled("--onboarding-model"),
        summary_agent: agent("--summary-agent")?,
        summary_model: filled("--summary-model"),
    })
}

pub type Job<T> = Box<dyn FnOnce() -> LocalFuture<Result<T>>>;

pub async fn pool<T>(jobs: Vec<Job<T>>, limit: usize) -> Result<Vec<T>> {
    let count = jobs.len();
    let waiting = RefCell::new(jobs.into_iter().enumerate());
    let results: RefCell<Vec<Option<T>>> = RefCell::new((0..count).map(|_| None).collect());
    let next = || waiting.borrow_mut().next();
    let work = || async {
        while let Some((index, job)) = next() {
            let result = job().await?;
            results.borrow_mut()[index] = Some(result);
        }
        Ok::<(), jskit::Error>(())
    };
    try_join_all((0..limit.min(count)).map(|_| work())).await?;
    Ok(results.into_inner().into_iter().flatten().collect())
}

fn shown(values: &[&Value]) -> String {
    match values.first() {
        Some(Value::Number(_)) => {
            let sum: f64 = values.iter().filter_map(|value| value.as_f64()).sum();
            num::to_string(num::round(sum / values.len() as f64 * 100.0) / 100.0)
        }
        Some(Value::Bool(_)) => format!("{}/{}", values.iter().filter(|value| value.as_bool() == Some(true)).count(), values.len()),
        _ => values.iter().map(|value| display(value)).collect::<Vec<_>>().join(", "),
    }
}

pub fn summarize(records: &[RunRecord], scenarios: &[String]) -> String {
    let mut out = Vec::new();
    for name in scenarios {
        let rows: Vec<&RunRecord> = records.iter().filter(|record| record.scenario == *name).collect();
        let Some(first) = rows.first() else { continue };
        out.push(format!("\n## {name} ({}회)", rows.len()));
        for key in first.metrics.keys() {
            let values: Vec<&Value> = rows.iter().map(|row| row.metrics.get(key).unwrap_or(&Value::Null)).collect();
            out.push(format!("- {key}: {}", shown(&values)));
        }
    }
    out.join("\n")
}
