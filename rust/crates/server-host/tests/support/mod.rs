#![allow(dead_code)]

use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;
use std::sync::Once;

use jskit::Result;
use jskit::rt::{self, Deferred, LocalFuture, boxed, ready};
use serde_json::Value;
use server_data::LocalStore;
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_protocol::IntegrationSettings;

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

pub fn soguem_repo(path: &str) -> IntegrationSettings {
    IntegrationSettings { soguem_repo_path: path.to_owned(), ..IntegrationSettings::default() }
}

pub fn services() -> BaseServices {
    BaseServices { packs_root: "/packs".to_owned(), ..BaseServices::default() }
}

pub struct Made {
    pub server: Rc<FakeServer>,
    pub store: Rc<LocalStore>,
    pub host: Rc<AppHost>,
    pub assembled: Rc<Cell<usize>>,
}

pub fn make() -> Made {
    make_with(LocalStore::temporary().unwrap(), || Ok(services()))
}

pub fn make_with(store: Rc<LocalStore>, assemble: impl Fn() -> Result<BaseServices> + 'static) -> Made {
    let server = FakeServer::new();
    let assembled = Rc::new(Cell::new(0));
    let calls = assembled.clone();
    let init = AppHostInit {
        default_settings: Rc::new(|| soguem_repo("/default")),
        ..AppHostInit::new(server.clone(), store.clone(), move |_| {
            calls.set(calls.get() + 1);
            assemble()
        })
    };
    Made { server, store, host: AppHost::new(init).unwrap(), assembled }
}

type Hook = Rc<dyn Fn() -> LocalFuture<Result<()>>>;

#[derive(Clone)]
pub struct Probe {
    name: String,
    assembled: Rc<dyn Fn(&BaseServices)>,
    bootstrapped: Rc<dyn Fn()>,
    reload: Hook,
    shutdown: Rc<dyn Fn()>,
}

impl Probe {
    pub fn new(name: &str) -> Probe {
        Probe { name: name.to_owned(), assembled: Rc::new(|_| {}), bootstrapped: Rc::new(|| {}), reload: Rc::new(|| ready(Ok(()))), shutdown: Rc::new(|| {}) }
    }

    pub fn assembled(self, run: impl Fn(&BaseServices) + 'static) -> Probe {
        Probe { assembled: Rc::new(run), ..self }
    }

    pub fn bootstrapped(self, run: impl Fn() + 'static) -> Probe {
        Probe { bootstrapped: Rc::new(run), ..self }
    }

    pub fn reload(self, run: impl Fn() + 'static) -> Probe {
        self.reloading(move || {
            run();
            ready(Ok(()))
        })
    }

    pub fn reloading(self, run: impl Fn() -> LocalFuture<Result<()>> + 'static) -> Probe {
        Probe { reload: Rc::new(run), ..self }
    }

    pub fn shutdown(self, run: impl Fn() + 'static) -> Probe {
        Probe { shutdown: Rc::new(run), ..self }
    }

    pub fn on(self, host: &AppHost) {
        host.r#use(Rc::new(self)).unwrap();
    }
}

impl AppModule for Probe {
    fn name(&self) -> &str {
        &self.name
    }

    fn assembled(self: Rc<Self>, services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        (self.assembled)(&services);
        ready(Ok(()))
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        (self.bootstrapped)();
        ready(Ok(()))
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        (self.reload)()
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        (self.shutdown)();
        ready(Ok(()))
    }
}

pub fn then(work: Deferred<()>, run: impl FnOnce() + 'static) -> Deferred<()> {
    rt::start(boxed(async move {
        work.wait().await;
        run();
    }))
}

#[track_caller]
pub fn matches(actual: Option<Value>, expected: Value) {
    let actual = actual.expect("값이 있어야 한다");
    for (key, value) in expected.as_object().unwrap() {
        assert_eq!(actual.get(key), Some(value), "{key}");
    }
}
