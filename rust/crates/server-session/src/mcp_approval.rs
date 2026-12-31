use agent_drivers::{AgentDefinition, AgentRoots};
use indexmap::IndexSet;
use jskit::{Result, json};
use serde_json::Value;
use server_data::sys;
use shared_protocol::McpApprovalChoice;

use crate::{add_to_settings_list, set_settings_value, settings_value};

fn mcp_servers_in_file(path: &str) -> Vec<String> {
    let parsed = sys::read_text(path).ok().and_then(|text| json::parse(&text));
    let servers = parsed.as_ref().and_then(|parsed| parsed.get("mcpServers")).and_then(Value::as_object);
    servers.map(|servers| servers.keys().cloned().collect()).unwrap_or_default()
}

pub fn project_mcp_servers(cwd: &str) -> Vec<String> {
    let files = [sys::join(&[cwd, ".mcp.json"]), sys::join(&[cwd, ".agents", "mcp_config.json"])];
    let names: IndexSet<String> = files.iter().flat_map(|path| mcp_servers_in_file(path)).collect();
    names.into_iter().collect()
}

pub fn pending_project_mcp_servers(definition: &dyn AgentDefinition, roots: &AgentRoots) -> Vec<String> {
    let mut servers = project_mcp_servers(&roots.cwd);
    if servers.is_empty() {
        return servers;
    }
    let listed = |path: &str, key: &str| match settings_value(path, key) {
        Some(Value::Array(list)) => list.into_iter().filter_map(|name| name.as_str().map(str::to_owned)).collect(),
        _ => Vec::new(),
    };
    let mut decided: Vec<String> = Vec::new();
    for file in definition.places().settings_files(roots) {
        if settings_value(&file.path, "enableAllProjectMcpServers") == Some(Value::Bool(true)) || listed(&file.path, "trustedWorkspaces").contains(&roots.cwd) {
            return Vec::new();
        }
        decided.extend(listed(&file.path, "enabledMcpjsonServers"));
        decided.extend(listed(&file.path, "disabledMcpjsonServers"));
    }
    servers.retain(|name| !decided.contains(name));
    servers
}

pub fn record_mcp_approval(definition: &dyn AgentDefinition, roots: &AgentRoots, server: &str, choice: McpApprovalChoice) -> Result<()> {
    let files = definition.places().settings_files(roots);
    let Some(target) = files.last() else { return Ok(()) };
    match choice {
        McpApprovalChoice::Use => add_to_settings_list(&target.path, "enabledMcpjsonServers", &[server])?,
        McpApprovalChoice::UseAll => set_settings_value(&target.path, "enableAllProjectMcpServers", Some(Value::Bool(true)))?,
        McpApprovalChoice::Reject => add_to_settings_list(&target.path, "disabledMcpjsonServers", &[server])?,
    };
    Ok(())
}
