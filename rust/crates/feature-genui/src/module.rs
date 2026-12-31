use std::rc::Rc;

use agent_drivers::AppToolServer;
use indexmap::IndexMap;
use jskit::Result;
use jskit::rt::{LocalFuture, ready};
use server_data::sys;
use server_host::{AppModule, BaseServices};
use server_session::{SessionContribution, SessionEngine, SessionExtension, SessionExtensionContext};
use shared_session::{GENUI_ALLOWED_TOOLS, GENUI_MCP_SERVER};

use crate::tools::genui_mcp_server;

const GENUI_MODULE: &str = "genui";
pub const GENUI_PACK: &str = "soguem-genui";

#[derive(Clone, Debug, Default)]
pub struct GenuiExtensionInit {
    pub plugin_directory: Option<String>,
}

pub struct GenuiExtension {
    init: GenuiExtensionInit,
}

impl GenuiExtension {
    pub fn new(init: GenuiExtensionInit) -> Rc<Self> {
        Rc::new(GenuiExtension { init })
    }
}

impl SessionExtension for GenuiExtension {
    fn name(&self) -> &str {
        GENUI_MODULE
    }

    fn contribute(&self, _context: &SessionExtensionContext) -> SessionContribution {
        let servers: IndexMap<String, AppToolServer> = IndexMap::from([(GENUI_MCP_SERVER.to_owned(), genui_mcp_server())]);
        SessionContribution {
            mcp_servers: servers,
            auto_allow: GENUI_ALLOWED_TOOLS.iter().map(|name| (*name).to_owned()).collect(),
            plugin_dirs: self.init.plugin_directory.iter().cloned().collect(),
            ..SessionContribution::default()
        }
    }
}

struct GenuiModule {
    engine: Rc<SessionEngine>,
}

pub fn install(engine: &Rc<SessionEngine>) -> Rc<dyn AppModule> {
    Rc::new(GenuiModule { engine: engine.clone() })
}

impl AppModule for GenuiModule {
    fn name(&self) -> &str {
        GENUI_MODULE
    }

    fn assembled(self: Rc<Self>, services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        let pack = sys::join(&[&services.packs_root, GENUI_PACK]);
        let plugin_directory = sys::exists(&pack).then_some(pack);
        self.engine.extend(GenuiExtension::new(GenuiExtensionInit { plugin_directory }));
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.engine.unextend(GENUI_MODULE);
        ready(Ok(()))
    }
}
