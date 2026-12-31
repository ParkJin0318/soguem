use std::rc::Rc;

use jskit::Result;

use super::gateway::{Gateway, gateway_on};
use super::{system, wiki};
use crate::host::app_host::AppHost;
use crate::host::module::{AppModule, NamedModule};

pub const GATEWAY_MODULE: &str = "gateway";

pub type GatewayNamespace = fn(&Gateway, &Rc<AppHost>, &str) -> Result<()>;

pub const GATEWAY_NAMESPACES: &[GatewayNamespace] = &[wiki::register, system::register];

pub fn install(host: &Rc<AppHost>, packs_root: &str) -> Result<Rc<dyn AppModule>> {
    let gateway = gateway_on(host);
    for register in GATEWAY_NAMESPACES {
        register(&gateway, host, packs_root)?;
    }
    Ok(NamedModule::new(GATEWAY_MODULE))
}
