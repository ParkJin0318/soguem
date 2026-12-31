use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use jskit::rt::{self, LocalFuture, boxed, ready};
use jskit::{Error, Result};
use server_data::sys;
use server_engine::agent_user_scopes;
use server_host::{AppHost, AppModule, BaseServices};
use shared_base::{character_count, split_frontmatter, t, trim_whitespaces_and_newlines};
use shared_protocol::{PluginDocumentValue, PluginPackValue, PluginsStateValue, intents, topics};

use crate::pack_catalog::{read_strict_text, scan_packs, scan_user_scopes};
use crate::pack_models::{PackSnapshot, find_document, search_hits};
use crate::plugin_values::plugin_pack_value;

pub const PLUGINS_TOPIC: &str = "plugins";

#[derive(Clone, Debug, Default)]
pub struct PluginsOptions {
    pub home: Option<String>,
}

pub fn install(host: &Rc<AppHost>, options: PluginsOptions) -> Result<Rc<dyn AppModule>> {
    Ok(PluginsModule::new(host, options)?)
}

pub struct PluginsModule {
    host: Weak<AppHost>,
    options: PluginsOptions,
    services: RefCell<Option<Rc<BaseServices>>>,
    packs: RefCell<Vec<PackSnapshot>>,
    pack_values: RefCell<Option<Vec<PluginPackValue>>>,
    user_values: RefCell<Vec<PluginPackValue>>,
    packs_refreshing: Cell<bool>,
    bootstrapped_once: Cell<bool>,
}

fn unreadable() -> Error {
    Error::msg(t!("Couldn't read the document."))
}

impl PluginsModule {
    fn new(host: &Rc<AppHost>, options: PluginsOptions) -> Result<Rc<Self>> {
        let module = Rc::new(PluginsModule {
            host: Rc::downgrade(host),
            options,
            services: RefCell::default(),
            packs: RefCell::default(),
            pack_values: RefCell::default(),
            user_values: RefCell::default(),
            packs_refreshing: Cell::default(),
            bootstrapped_once: Cell::default(),
        });
        let own = module.clone();
        host.handle::<intents::PluginsRefresh>(async move |_| {
            own.refresh_plugins().await;
            Ok(())
        })?;
        let own = module.clone();
        host.handle::<intents::PluginsDocument>(async move |args| own.plugin_document(&args.id))?;
        let own = module.clone();
        host.handle::<intents::PluginsSearch>(async move |args| Ok(own.plugin_search(&args.query)))?;
        Ok(module)
    }

    fn publish(&self) {
        let Some(host) = self.host.upgrade() else { return };
        host.publish_topic::<topics::Plugins>(&PluginsStateValue {
            catalog: self.pack_values.borrow().clone(),
            users: self.user_values.borrow().clone(),
            refreshing: self.packs_refreshing.get(),
        });
    }

    fn packs_root(&self) -> Option<String> {
        self.services.borrow().as_ref().map(|services| services.packs_root.clone())
    }

    pub fn refresh_plugins(self: &Rc<Self>) -> LocalFuture<()> {
        let Some(root) = self.packs_root() else {
            self.packs.take();
            self.pack_values.take();
            self.user_values.take();
            self.publish();
            return ready(());
        };
        self.packs_refreshing.set(true);
        self.publish();
        let own = self.clone();
        boxed(async move {
            rt::sleep(0).await;
            let catalog = scan_packs(&root);
            let home = own.options.home.clone().unwrap_or_else(sys::homedir);
            let users = scan_user_scopes(&agent_user_scopes(&home, None));
            if own.packs_root().as_ref() != Some(&root) {
                return;
            }
            own.pack_values.replace(Some(catalog.iter().map(plugin_pack_value).collect()));
            own.user_values.replace(users.iter().map(plugin_pack_value).collect());
            own.packs.replace(catalog.into_iter().chain(users).collect());
            own.packs_refreshing.set(false);
            own.publish();
        })
    }

    fn plugin_document(&self, id: &str) -> Result<PluginDocumentValue> {
        let packs = self.packs.borrow();
        let document = find_document(id, &packs).ok_or_else(unreadable)?;
        let text = read_strict_text(&document.file_path).ok_or_else(unreadable)?;
        Ok(PluginDocumentValue { id: document.id.clone(), body: split_frontmatter(&text).body })
    }

    fn plugin_search(&self, query: &str) -> Vec<String> {
        let trimmed = trim_whitespaces_and_newlines(query);
        if character_count(trimmed) < 2 {
            return Vec::new();
        }
        search_hits(&self.packs.borrow(), trimmed).into_iter().map(|document| document.id.clone()).collect()
    }
}

impl AppModule for PluginsModule {
    fn name(&self) -> &str {
        "plugins"
    }

    fn assembled(self: Rc<Self>, services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        self.services.replace(Some(services));
        self.publish();
        if self.bootstrapped_once.get() {
            rt::spawn(self.refresh_plugins());
        }
        ready(Ok(()))
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.bootstrapped_once.set(true);
        ready(Ok(()))
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.publish();
        ready(Ok(()))
    }
}
