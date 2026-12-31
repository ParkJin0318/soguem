use std::rc::Rc;

use jskit::rt::boxed;
use jskit::{Result, json, num, time, value};
use server_data::sys::join;

use super::onboarding::onboarding_scenario;
use super::report::{Job, Options, RunRecord, SUMMARY_SCENARIOS, all_scenarios, options, pool, summarize};
use super::summary::summary_scenario;
use crate::agent_checks::{GateEndpoint, agents, serve_endpoints, temporary};
use crate::workspace::{repo_folder, write};

fn job(name: &'static str, index: usize, options: Rc<Options>, endpoint: Rc<GateEndpoint>) -> Job<RunRecord> {
    Box::new(move || {
        boxed(async move {
            let started = time::now_ms();
            println!("▸ {name} #{} 시작", index + 1);
            let metrics = if SUMMARY_SCENARIOS.contains(&name) {
                summary_scenario(name, options.summary_agent, options.summary_model.clone(), &endpoint.shim).await?
            } else {
                onboarding_scenario(name, options.onboarding_model.clone(), options.onboarding_agent, &endpoint.shim).await?
            };
            println!("▸ {name} #{} 끝 ({}초)", index + 1, num::to_string(num::round((time::now_ms() - started) as f64 / 1000.0)));
            Ok(RunRecord { scenario: name.to_owned(), index, metrics })
        })
    })
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let options = Rc::new(options(args)?);
    let (_folder, home) = temporary("prompt-eval-")?;
    let endpoint = Rc::new(serve_endpoints(agents(&join(&[&home, "agy-workspace"]), None), &home)?);
    let chosen = all_scenarios().filter(|name| options.scenarios.iter().any(|wanted| wanted == name));
    let jobs =
        chosen.flat_map(|name| (0..options.runs).map(move |index| (name, index))).map(|(name, index)| job(name, index, options.clone(), endpoint.clone()));
    let records = pool(jobs.collect(), options.concurrency).await?;
    let results = value!({ "label": options.label, "at": time::now_iso(), "records": records });
    write(&repo_folder().join(format!("rust/crates/xtask/results/prompt-eval/{}.json", options.label)), format!("{}\n", json::pretty(&results)))?;
    println!("# 프롬프트 평가 — {}{}", options.label, summarize(&records, &options.scenarios));
    Ok(0)
}
