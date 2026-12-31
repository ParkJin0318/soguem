use std::rc::Rc;

use indexmap::IndexSet;
use server_data::{LocalStore, WikiIndex};
use shared_protocol::IntegrationSettings;

use super::clients::ClientRegistry;
use super::module::Parts;
use super::notifier::AppNotifier;

#[derive(Clone, Default)]
pub struct BaseServices {
    pub wiki: Option<Rc<WikiIndex>>,
    pub vault_notice: Option<String>,
    pub packs_root: String,
    pub meeting_notices: Vec<String>,
    pub parts: Parts,
}

impl BaseServices {
    pub fn part<T: ?Sized + 'static>(&self) -> Option<Rc<T>> {
        self.parts.get::<T>()
    }
}

#[derive(Clone)]
pub struct AssembleInput {
    pub settings: Rc<IntegrationSettings>,
    pub store: Rc<LocalStore>,
    pub notifier: Rc<AppNotifier>,
    pub modules: IndexSet<String>,
    pub clients: Rc<ClientRegistry>,
}
