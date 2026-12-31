use std::rc::Rc;

use indexmap::IndexMap;
use jskit::Result;
use shared_base::BuiltinModuleID;

use super::app_host::AppHost;
use super::module::AppModule;

pub type AddonInstaller = Rc<dyn Fn(&Rc<AppHost>) -> Result<Vec<Rc<dyn AppModule>>>>;

#[derive(Clone, Default)]
pub struct ServerAddons {
    pub modules: IndexMap<String, AddonInstaller>,
    pub extensions: IndexMap<BuiltinModuleID, AddonInstaller>,
}

pub fn server_addons() -> ServerAddons {
    ServerAddons::default()
}
