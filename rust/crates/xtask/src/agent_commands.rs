use jskit::Result;

use crate::agent_arguments::{
    DELEGATE_USAGE, GATE_USAGE, MCP_WAIT_USAGE, PARITY_USAGE, REPLAY_USAGE, SMOKE_USAGE, delegate_arguments, gate_arguments, mcp_wait_arguments,
    parity_arguments, replay_arguments, smoke_arguments,
};
use crate::prompt_eval::report;

pub const PROMPT_EVAL: &str = "prompt-eval";

pub fn usage_problem(name: &str, args: &[String]) -> Option<String> {
    let (fits, usage) = match name {
        "agent-smoke" => (smoke_arguments(args).is_some(), SMOKE_USAGE),
        "agent-replay-check" => (replay_arguments(args).is_some(), REPLAY_USAGE),
        "agent-gate-check" => (gate_arguments(args).is_some(), GATE_USAGE),
        "agent-mcp-wait-check" => (mcp_wait_arguments(args).is_some(), MCP_WAIT_USAGE),
        "agent-delegate-check" => (delegate_arguments(args).is_some(), DELEGATE_USAGE),
        "agent-parity-check" => (parity_arguments(args).is_some(), PARITY_USAGE),
        _ => (report::knows_all(args), crate::prompt_eval::USAGE),
    };
    (!fits).then(|| format!("사용법: cargo xtask {name} {usage}"))
}

pub async fn command(name: &'static str, args: Vec<String>) -> Result<i32> {
    if let Some(problem) = usage_problem(name, &args) {
        eprintln!("{problem}");
        return Ok(2);
    }
    if name == PROMPT_EVAL {
        report::options(args.clone())?;
    }
    run(name, args).await
}

#[cfg(feature = "agents")]
async fn run(name: &str, args: Vec<String>) -> Result<i32> {
    match name {
        PROMPT_EVAL => crate::prompt_eval::run::command(args).await,
        "agent-smoke" => crate::agent_smoke::command(args).await,
        "agent-replay-check" => crate::agent_replay_check::command(args).await,
        "agent-gate-check" => crate::agent_gate_check::command(args).await,
        "agent-mcp-wait-check" => crate::agent_mcp_wait_check::command(args).await,
        "agent-delegate-check" => crate::agent_delegate_check::command(args).await,
        "agent-parity-check" => crate::agent_parity_check::command(args).await,
        _ => Err(jskit::err!("에이전트를 부르는 명령이 아닙니다: {name}")),
    }
}

#[cfg(not(feature = "agents"))]
async fn run(name: &str, args: Vec<String>) -> Result<i32> {
    use std::process::Stdio;

    let mut cargo = crate::workspace::cargo();
    cargo.args(["run", "-q", "-p", "xtask", "--features", "agents", "--", name]).args(args);
    let status = cargo.stdin(Stdio::inherit()).stdout(Stdio::inherit()).status().await?;
    Ok(status.code().unwrap_or(1))
}
