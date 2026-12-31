use std::rc::Rc;

use agent_drivers::{AppToolServer, GateKind};
pub use agent_drivers::{GateCall, GateDecision};
use indexmap::{IndexMap, IndexSet};
use jskit::{Result, bail, text};
use serde_json::Value;
use shared_base::t;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionExtensionContext {
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    pub worktree_of: Option<String>,
    pub worker_of: Option<String>,
}

pub trait SessionGate {
    fn decide(&self, call: &GateCall) -> Result<Option<GateDecision>>;

    fn turn_started(&self) {}
}

pub type AutoAllowWhen = Rc<dyn Fn(&str, &Value) -> bool>;

#[derive(Clone, Default)]
pub struct SessionContribution {
    pub mcp_servers: IndexMap<String, AppToolServer>,
    pub gates: Vec<Rc<dyn SessionGate>>,
    pub plugin_dirs: Vec<String>,
    pub auto_allow: Vec<String>,
    pub auto_allow_when: Option<AutoAllowWhen>,
    pub system_prompt: Option<String>,
    pub environment: IndexMap<String, String>,
}

pub trait SessionExtension {
    fn name(&self) -> &str;

    fn contribute(&self, context: &SessionExtensionContext) -> SessionContribution;

    fn retain(&self, _ids: &IndexSet<String>) {}
}

#[derive(Clone, Default)]
pub struct MergedContribution {
    pub mcp_servers: Vec<AppToolServer>,
    pub gates: Vec<Rc<dyn SessionGate>>,
    pub plugin_dirs: Vec<String>,
    pub auto_allow: IndexSet<String>,
    pub auto_allow_when: Vec<AutoAllowWhen>,
    pub system_prompt: Vec<String>,
    pub environment: IndexMap<String, String>,
}

pub fn merge_contributions(contributions: impl IntoIterator<Item = SessionContribution>) -> Result<MergedContribution> {
    let mut servers: IndexMap<String, AppToolServer> = IndexMap::new();
    let mut merged = MergedContribution::default();
    for contribution in contributions {
        for (name, server) in contribution.mcp_servers {
            if servers.contains_key(&name) {
                bail!("{}", t!("MCP server name already loaded: {name}", name = name));
            }
            if server.name != name {
                bail!("{}", t!("MCP server names don't match: {name} ≠ {name2}", name = name, name2 = server.name));
            }
            servers.insert(name, server);
        }
        merged.gates.extend(contribution.gates);
        for path in contribution.plugin_dirs {
            if !merged.plugin_dirs.contains(&path) {
                merged.plugin_dirs.push(path);
            }
        }
        merged.auto_allow.extend(contribution.auto_allow);
        merged.auto_allow_when.extend(contribution.auto_allow_when);
        merged.system_prompt.extend(contribution.system_prompt.map(|prompt| text::trim(&prompt).to_owned()).filter(|prompt| !prompt.is_empty()));
        for (name, value) in contribution.environment {
            if merged.environment.contains_key(&name) {
                bail!("{}", t!("Session env already set: {name}", name = name));
            }
            merged.environment.insert(name, value);
        }
    }
    merged.mcp_servers = servers.into_values().collect();
    Ok(merged)
}

pub fn run_gates(gates: &[Rc<dyn SessionGate>], call: &GateCall) -> Option<GateDecision> {
    let mut ask = None;
    for gate in gates {
        let decision = gate.decide(call).unwrap_or_else(|_| Some(GateDecision::ask(t!("A gate couldn't judge this call, so it asks you."))));
        match decision {
            Some(decision) if decision.kind == GateKind::Deny => return Some(decision),
            Some(decision) => _ = ask.get_or_insert(decision),
            None => {}
        }
    }
    ask
}
