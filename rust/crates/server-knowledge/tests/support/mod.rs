#![allow(dead_code)]

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;
use std::sync::Once;

use jskit::rt::{self, boxed};
use jskit::{Result, Value};
use serde::de::DeserializeOwned;
use server_data::{Embedder, FakeEmbedder, KnowledgeIndex, LocalStore, Reranker};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices};
use server_knowledge::{KnowledgeModels, KnowledgeModule, KnowledgeOptions, install};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use tempfile::TempDir;

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

pub fn run<T>(work: impl Future<Output = T>) -> T {
    korean();
    rt::run(work)
}

pub struct FakeModels {
    pub ready: Cell<bool>,
    fake: Rc<FakeEmbedder>,
}

impl KnowledgeModels for FakeModels {
    fn embedder(&self) -> Option<Rc<dyn Embedder>> {
        self.ready.get().then(|| self.fake.clone() as Rc<dyn Embedder>)
    }

    fn reranker(&self) -> Option<Rc<dyn Reranker>> {
        self.ready.get().then(|| self.fake.clone() as Rc<dyn Reranker>)
    }

    fn close(&self) {}
}

pub struct Made {
    pub server: Rc<FakeServer>,
    pub host: Rc<AppHost>,
    pub module: Rc<KnowledgeModule>,
    pub models: Rc<FakeModels>,
}

impl Drop for Made {
    fn drop(&mut self) {
        drop(AppModule::shutdown(self.module.clone()));
    }
}

impl Made {
    pub async fn cli<T: DeserializeOwned>(&self, operation: &str, args: Value) -> Result<T> {
        Ok(serde_json::from_value(self.server.call_cli(operation, Some(args), None).await?)?)
    }

    pub async fn failure(&self, operation: &str, args: Value) -> String {
        self.server.call_cli(operation, Some(args), None).await.expect_err("the operation should fail").to_string()
    }
}

pub fn make() -> Made {
    make_with(LocalStore::temporary().unwrap(), KnowledgeIndex::temporary().unwrap(), false)
}

pub fn make_with(store: Rc<LocalStore>, index: Rc<KnowledgeIndex>, battery: bool) -> Made {
    let server = FakeServer::new();
    let services = || Ok(BaseServices { packs_root: "/packs".to_owned(), ..BaseServices::default() });
    let host = AppHost::new(AppHostInit::new(server.clone(), store, move |_| services())).unwrap();
    let models = Rc::new(FakeModels { ready: Cell::new(true), fake: Rc::new(FakeEmbedder::new()) });
    let options = KnowledgeOptions {
        index: Some(index),
        models: Some(models.clone()),
        on_battery: Some(Rc::new(move || battery)),
        initial_sync_delay_ms: Some(1_000_000),
        change_quiet_ms: Some(5),
        duty: Some(1.0),
        sleep: Some(Rc::new(|ms| boxed(rt::sleep(ms.clamp(0.0, 1.0) as u64)))),
    };
    let module = install(&host, options).unwrap();
    host.r#use(module.clone()).unwrap();
    Made { server, host, module, models }
}

pub fn temp() -> (TempDir, String) {
    let folder = TempDir::new().unwrap();
    let path = std::fs::canonicalize(folder.path()).unwrap().to_str().unwrap().to_owned();
    (folder, path)
}
