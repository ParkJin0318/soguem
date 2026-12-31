use jskit::num;
use shared_session::AgentKind;

use crate::retrieval_eval::flags::Flags;

pub const SMOKE_USAGE: &str = "<claude|agy|local> <cwd> [프롬프트]";
pub const REPLAY_USAGE: &str = "<claude|agy> <cwd> [--limit N] [세션 id…]";
pub const GATE_USAGE: &str = "<claude|agy> <작업 폴더> [모드]";
pub const MCP_WAIT_USAGE: &str = "<claude|agy> <작업 폴더> <초>";
pub const DELEGATE_USAGE: &str = "<맡기는 에이전트 claude|agy> <받는 에이전트 claude|agy> <작업 폴더> [--serve]";
pub const PARITY_USAGE: &str = "<빈 폴더> [--only <claude|agy>] [--part <basic|wired>]";

#[derive(Clone, Debug, PartialEq)]
pub struct SmokeArguments {
    pub agent: AgentKind,
    pub cwd: String,
    pub prompt: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReplayArguments {
    pub agent: AgentKind,
    pub cwd: String,
    pub limit: usize,
    pub sessions: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GateArguments {
    pub agent: AgentKind,
    pub cwd: String,
    pub mode: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct McpWaitArguments {
    pub agent: AgentKind,
    pub cwd: String,
    pub seconds: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DelegateArguments {
    pub parent: AgentKind,
    pub worker: AgentKind,
    pub cwd: String,
    pub serve: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParityPart {
    All,
    Basic,
    Wired,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ParityArguments {
    pub folder: String,
    pub only: Option<AgentKind>,
    pub part: ParityPart,
}

fn agent_at(args: &[String], index: usize) -> Option<AgentKind> {
    args.get(index).and_then(|name| AgentKind::parse(name))
}

pub fn smoke_arguments(args: &[String]) -> Option<SmokeArguments> {
    let (agent, cwd) = (agent_at(args, 0)?, args.get(1)?.clone());
    let prompt = Some(args[2..].join(" ")).filter(|prompt| !prompt.is_empty()).unwrap_or_else(|| "Reply with exactly: SMOKE-OK".to_owned());
    Some(SmokeArguments { agent, cwd, prompt })
}

pub fn replay_arguments(args: &[String]) -> Option<ReplayArguments> {
    const LIMIT: &str = "--limit";
    let (agent, cwd) = (agent_at(args, 0)?, args.get(1)?.clone());
    let limit = Flags::new(args.to_vec()).number(LIMIT, 5.0).max(0.0) as usize;
    let rest = &args[2..];
    let given = |(index, arg): (usize, &String)| (arg != LIMIT && (index == 0 || rest[index - 1] != LIMIT)).then(|| arg.clone());
    Some(ReplayArguments { agent, cwd, limit, sessions: rest.iter().enumerate().filter_map(given).collect() })
}

pub fn gate_arguments(args: &[String]) -> Option<GateArguments> {
    Some(GateArguments { agent: agent_at(args, 0)?, cwd: args.get(1)?.clone(), mode: args.get(2).cloned().unwrap_or_else(|| "auto".to_owned()) })
}

pub fn mcp_wait_arguments(args: &[String]) -> Option<McpWaitArguments> {
    let seconds = num::parse(args.get(2)?);
    (seconds.is_finite() && seconds > 0.0).then_some(())?;
    Some(McpWaitArguments { agent: agent_at(args, 0)?, cwd: args.get(1)?.clone(), seconds })
}

pub fn delegate_arguments(args: &[String]) -> Option<DelegateArguments> {
    let serve = args.iter().any(|arg| arg == "--serve");
    let given: Vec<String> = args.iter().filter(|arg| !arg.starts_with("--")).cloned().collect();
    Some(DelegateArguments { parent: agent_at(&given, 0)?, worker: agent_at(&given, 1)?, cwd: given.get(2)?.clone(), serve })
}

pub fn parity_arguments(args: &[String]) -> Option<ParityArguments> {
    let (folder, flags) = args.split_first().filter(|(folder, _)| !folder.starts_with("--"))?;
    let flags = Flags::new(flags.to_vec());
    let part = match flags.value("--part") {
        Some("basic") => ParityPart::Basic,
        Some("wired") => ParityPart::Wired,
        _ => ParityPart::All,
    };
    Some(ParityArguments { folder: folder.clone(), only: flags.value("--only").and_then(AgentKind::parse), part })
}
