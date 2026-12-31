use std::rc::Rc;

use agent_drivers::{AppToolServer, ToolExtras, advertised_shape, create_tool_server, tool_error, tool_text, tool_with};
use jskit::rt::LocalFuture;
use jskit::{Result, Value, json};
use serde_json::Map;
use shared_protocol::{CliCall, KnowledgeIndexStatus};
use soguem_tools::{InvokeScope, KNOWLEDGE_MCP_NAME, call_tool, in_process_transport, knowledge_instructions, knowledge_namespace, tool_definitions};

pub const KNOWLEDGE_MCP_SERVER: &str = KNOWLEDGE_MCP_NAME;
pub const KNOWLEDGE_SEARCH_TOOL: &str = "mcp__knowledge__search";
pub const KNOWLEDGE_GET_TOOL: &str = "mcp__knowledge__get";
pub const KNOWLEDGE_LINKS_TOOL: &str = "mcp__knowledge__links";

pub trait KnowledgeToolBackend: 'static {
    fn status(&self) -> Result<KnowledgeIndexStatus>;
    fn call_cli(&self, operation: &str, args: Value, call: CliCall) -> LocalFuture<Result<Value>>;
}

pub fn knowledge_mcp_server(backend: Rc<dyn KnowledgeToolBackend>, cwd: Option<String>) -> AppToolServer {
    let instructions = knowledge_instructions(backend.status().ok().as_ref());
    let namespace = Rc::new(knowledge_namespace());
    let definitions = tool_definitions(&namespace).expect("the knowledge tools are declared in code");
    let transport = in_process_transport(move |operation, args, call| backend.call_cli(&operation, args, call));
    let scope = InvokeScope { cwd, transport: Some(transport) };
    let tools = definitions.into_iter().map(|definition| {
        let shape = advertised_shape(&json::stringify(&definition.input_schema)).unwrap_or_default();
        let (namespace, scope, name) = (namespace.clone(), scope.clone(), definition.name.clone());
        let extras = ToolExtras { always_load: true, ..ToolExtras::default() };
        tool_with(definition.name, definition.description, shape, extras, move |args: Map<String, Value>| {
            let (namespace, scope, name) = (namespace.clone(), scope.clone(), name.clone());
            async move {
                let reply = call_tool(&namespace, &name, &args, scope).await?;
                Ok(if reply.is_error { tool_error(reply.text) } else { tool_text(reply.text) })
            }
        })
    });
    AppToolServer { instructions: Some(instructions), ..create_tool_server(KNOWLEDGE_MCP_SERVER, tools.collect()) }
}
