use std::rc::Rc;

use server_session::{SessionContribution, SessionExtension, SessionExtensionContext};

use crate::gate::{KnowledgeGateContext, knowledge_gate};
use crate::tools::{KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL, KNOWLEDGE_MCP_SERVER, KNOWLEDGE_SEARCH_TOOL, KnowledgeToolBackend, knowledge_mcp_server};

pub const KNOWLEDGE_EXTENSION: &str = "knowledge";

pub trait KnowledgeExtensionHost: KnowledgeToolBackend {
    fn has_sources(&self) -> bool;
    fn gate_context(&self) -> KnowledgeGateContext;
    fn pack_directory(&self) -> Option<String>;
}

pub struct KnowledgeExtension {
    module: Rc<dyn KnowledgeExtensionHost>,
}

impl KnowledgeExtension {
    pub fn new(module: Rc<dyn KnowledgeExtensionHost>) -> Rc<Self> {
        Rc::new(KnowledgeExtension { module })
    }
}

impl SessionExtension for KnowledgeExtension {
    fn name(&self) -> &str {
        KNOWLEDGE_EXTENSION
    }

    fn contribute(&self, context: &SessionExtensionContext) -> SessionContribution {
        if !self.module.has_sources() {
            return SessionContribution::default();
        }
        let module = self.module.clone();
        SessionContribution {
            mcp_servers: [(KNOWLEDGE_MCP_SERVER.to_owned(), knowledge_mcp_server(self.module.clone(), context.cwd.clone()))].into(),
            auto_allow: [KNOWLEDGE_SEARCH_TOOL, KNOWLEDGE_GET_TOOL, KNOWLEDGE_LINKS_TOOL].map(str::to_owned).into(),
            gates: vec![knowledge_gate(move || module.gate_context())],
            plugin_dirs: self.module.pack_directory().into_iter().collect(),
            ..SessionContribution::default()
        }
    }
}
