#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};

use server_data::{EntityKind, LocalStore};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices};
use shared_protocol::{INTEGRATION_SETTINGS_ID, IntegrationSettings};

pub struct Made {
    pub server: Rc<FakeServer>,
    pub store: Rc<LocalStore>,
    pub host: Rc<AppHost>,
    pub restarts: Rc<RefCell<Vec<()>>>,
    pub assembled: Rc<RefCell<Vec<Vec<String>>>>,
}

#[derive(Default)]
pub struct Hosts(RefCell<Vec<Rc<AppHost>>>);

impl Hosts {
    pub fn make(&self, saved: Option<IntegrationSettings>) -> Made {
        let server = FakeServer::new();
        let store = LocalStore::temporary().unwrap();
        if let Some(saved) = saved {
            assert_eq!(saved.id, INTEGRATION_SETTINGS_ID);
            store.upsert(EntityKind::Setting, &saved).unwrap();
        }
        let restarts: Rc<RefCell<Vec<()>>> = Rc::default();
        let assembled: Rc<RefCell<Vec<Vec<String>>>> = Rc::default();
        let (seen, again) = (assembled.clone(), restarts.clone());
        let init = AppHostInit::new(server.clone(), store.clone(), move |input| {
            seen.borrow_mut().push(input.modules.iter().cloned().collect());
            Ok(BaseServices { packs_root: "/packs".into(), ..BaseServices::default() })
        });
        let host = AppHost::new(AppHostInit {
            home: Some("/nonexistent-home".into()),
            default_settings: Rc::new(|| IntegrationSettings { soguem_repo_path: "/default".into(), ..IntegrationSettings::default() }),
            restart: Some(Rc::new(move || again.borrow_mut().push(()))),
            ..init
        })
        .unwrap();
        self.0.borrow_mut().push(host.clone());
        Made { server, store, host, restarts, assembled }
    }
}

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub fn with_hosts(work: impl AsyncFnOnce(&Hosts)) {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    super::home::own_home();
    super::support::run(async {
        let hosts = Hosts::default();
        work(&hosts).await;
        let made = hosts.0.take();
        for host in made {
            host.shutdown().await;
        }
    });
}

pub fn with_modules(modules: &[&str]) -> IntegrationSettings {
    IntegrationSettings { modules: modules.iter().map(|id| (*id).to_owned()).collect(), ..IntegrationSettings::default() }
}

pub fn has(host: &Rc<AppHost>, name: &str) -> bool {
    host.find_module(name).is_some_and(|module: Rc<dyn AppModule>| module.name() == name)
}
