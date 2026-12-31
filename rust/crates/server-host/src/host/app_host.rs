use std::any::type_name;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::rc::Rc;

use agent_drivers::protocol::i18n::translate;
use agent_drivers::{MCP_PATH, McpHttpEndpoints};
use httpkit::Handler;
use indexmap::IndexSet;
use jskit::rt::{self, AbortSignal, Deferred, LocalFuture, boxed, ready};
use jskit::{Error, Result, Value, err, json};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Map;
use server_data::{EntityKind, LocalStore};
use server_engine::claim_app_name;
use shared_base::{Locale, MODULE_CATALOG, ModuleID, resolve_modules, t, visible_sidebar};
use shared_protocol::{
    AppModuleValue, AppSectionValue, AppStateValue, CLI_INTENT_PREFIX, Event, INTEGRATION_SETTINGS_ID, IntegrationSettings, Intent, KeyedEvent, KeyedTopic,
    LOCALE_TOPIC, LocaleStateValue, SettingsSaveArgs, Topic, integration_settings_schema,
};
use zodlite::{Schema, SchemaError, object, shape, unknown};

use super::clients::ClientRegistry;
use super::daemon::{CliCall, HostServer, IntentHandler, RemoteListener, RemoteListenerOptions, StreamHandler};
use super::module::AppModule;
use super::notifier::{AppNotifier, AppNotifierInit};
use super::services::{AssembleInput, BaseServices};

const APP_TOPIC: &str = "app";
const SETTINGS_TOPIC: &str = "settings";

pub type Assemble = Rc<dyn Fn(AssembleInput) -> Result<BaseServices>>;

#[derive(Clone)]
pub struct AppHostInit {
    pub server: Rc<dyn HostServer>,
    pub store: Rc<LocalStore>,
    pub assemble: Assemble,
    pub backup: Option<Rc<dyn Fn(&str) -> Result<()>>>,
    pub data_directory: Option<String>,
    pub default_settings: Rc<dyn Fn() -> IntegrationSettings>,
    pub home: Option<String>,
    pub restart: Option<Rc<dyn Fn()>>,
    pub locale: Option<Rc<dyn Fn(Locale)>>,
}

impl AppHostInit {
    pub fn new(server: Rc<dyn HostServer>, store: Rc<LocalStore>, assemble: impl Fn(AssembleInput) -> Result<BaseServices> + 'static) -> Self {
        AppHostInit {
            server,
            store,
            assemble: Rc::new(assemble),
            backup: None,
            data_directory: None,
            default_settings: Rc::new(IntegrationSettings::default),
            home: None,
            restart: None,
            locale: None,
        }
    }
}

pub struct AppHost {
    pub store: Rc<LocalStore>,
    pub notifier: Rc<AppNotifier>,
    pub clients: Rc<ClientRegistry>,
    pub data_directory: Option<String>,
    pub enabled_modules: Vec<ModuleID>,
    pub home: String,

    server: Rc<dyn HostServer>,
    assemble: Assemble,
    default_settings: Rc<dyn Fn() -> IntegrationSettings>,
    restart: Option<Rc<dyn Fn()>>,
    backup: Option<Rc<dyn Fn(&str) -> Result<()>>>,
    locale: Option<Rc<dyn Fn(Locale)>>,

    onboarding: Cell<bool>,
    settings: RefCell<Rc<IntegrationSettings>>,
    settings_loaded: Cell<bool>,
    services: RefCell<Option<Rc<BaseServices>>>,

    modules: RefCell<Vec<Rc<dyn AppModule>>>,
    blockers: RefCell<Vec<Rc<dyn Fn() -> bool>>>,
    last_published: RefCell<HashMap<String, Rc<str>>>,
    cli_handlers: RefCell<HashMap<String, IntentHandler>>,

    bootstrapped: Cell<bool>,
    bootstrapping: RefCell<Option<Deferred<()>>>,
    error: RefCell<Option<String>>,
    reloading: RefCell<Option<Deferred<()>>>,
    queued_reload: RefCell<Option<Deferred<()>>>,
    closed: Cell<bool>,
}

impl AppHost {
    pub fn new(init: AppHostInit) -> Result<Rc<Self>> {
        claim_app_name();
        let saved: Option<IntegrationSettings> = init.store.fetch(EntityKind::Setting, INTEGRATION_SETTINGS_ID, &integration_settings_schema())?;
        if let (Some(saved), Some(locale)) = (&saved, &init.locale) {
            locale(saved.locale);
        }
        let home = match init.home {
            Some(home) => home,
            None => std::env::home_dir().ok_or_else(|| err!("홈 폴더를 알 수 없습니다"))?.to_string_lossy().into_owned(),
        };
        let host = Rc::new_cyclic(|weak: &std::rc::Weak<AppHost>| {
            let (emitter, reloader) = (weak.clone(), weak.clone());
            AppHost {
                store: init.store,
                notifier: AppNotifier::new(AppNotifierInit {
                    emit: Rc::new(move |topic, value| {
                        if let Some(host) = emitter.upgrade() {
                            host.emit(topic, &value);
                        }
                    }),
                    reload: Some(Rc::new(move || match reloader.upgrade() {
                        Some(host) => {
                            let run = host.reload();
                            boxed(async move {
                                run.wait().await;
                                Ok(())
                            })
                        }
                        None => ready(Ok(())),
                    })),
                }),
                clients: ClientRegistry::new(),
                data_directory: init.data_directory,
                onboarding: Cell::new(saved.is_none()),
                enabled_modules: saved.map(|saved| saved.modules).unwrap_or_default(),
                home,
                server: init.server,
                assemble: init.assemble,
                default_settings: init.default_settings,
                restart: init.restart,
                backup: init.backup,
                locale: init.locale,
                settings: RefCell::new(Rc::new(IntegrationSettings::default())),
                settings_loaded: Cell::new(false),
                services: RefCell::default(),
                modules: RefCell::default(),
                blockers: RefCell::default(),
                last_published: RefCell::default(),
                cli_handlers: RefCell::default(),
                bootstrapped: Cell::new(false),
                bootstrapping: RefCell::default(),
                error: RefCell::default(),
                reloading: RefCell::default(),
                queued_reload: RefCell::default(),
                closed: Cell::new(false),
            }
        });

        let own = Rc::downgrade(&host);
        McpHttpEndpoints::shared().configure(move || own.upgrade().and_then(|host| host.server_url()));
        host.server.register_route(MCP_PATH, Rc::new(|request| boxed(async move { McpHttpEndpoints::shared().handle(request).await })))?;

        let own = Rc::downgrade(&host);
        host.intent("settings.save", object(shape! { "settings": integration_settings_schema() }), async move |args: SettingsSaveArgs| match own.upgrade() {
            Some(host) => host.save_settings(args.settings).await,
            None => Ok(()),
        })?;
        Ok(host)
    }

    pub fn settings(&self) -> Rc<IntegrationSettings> {
        self.settings.borrow().clone()
    }

    pub fn services(&self) -> Option<Rc<BaseServices>> {
        self.services.borrow().clone()
    }

    pub fn services_as<T: ?Sized + 'static>(&self) -> Option<Rc<T>> {
        self.services()?.part::<T>()
    }

    pub fn onboarding(&self) -> bool {
        self.onboarding.get()
    }

    pub fn publish<T: Serialize + ?Sized>(&self, topic: &str, value: &T) {
        let text: Rc<str> = json::stringify(value).into();
        {
            let mut published = self.last_published.borrow_mut();
            if published.get(topic).is_some_and(|last| *last == text) {
                return;
            }
            published.insert(topic.to_owned(), text.clone());
        }
        self.server.publish(topic, &text);
    }

    pub fn emit<T: Serialize + ?Sized>(&self, topic: &str, value: &T) {
        self.server.emit(topic, &json::stringify(value).into());
    }

    pub fn publish_topic<T: Topic>(&self, value: &T::Value) {
        self.publish(T::NAME, value);
    }

    pub fn publish_keyed<T: KeyedTopic>(&self, id: &str, value: &T::Value) {
        self.publish(&T::topic(id), value);
    }

    pub fn emit_event<E: Event>(&self, value: &E::Value) {
        self.emit(E::NAME, value);
    }

    pub fn emit_keyed<E: KeyedEvent>(&self, id: &str, value: &E::Value) {
        self.emit(&E::topic(id), value);
    }

    pub fn handle<I: Intent>(&self, handler: impl AsyncFn(I::Args) -> Result<I::Result> + 'static) -> Result<()> {
        self.intent(I::NAME, I::schema().unwrap_or_else(unknown), handler)
    }

    pub fn intent<A, R>(&self, name: &str, schema: Schema, handler: impl AsyncFn(A) -> Result<R> + 'static) -> Result<()>
    where
        A: DeserializeOwned + 'static,
        R: Serialize + 'static,
    {
        self.register_checked(name, schema, async move |args, _| handler(args).await).map(drop)
    }

    pub fn stream(&self, name: &str, handler: StreamHandler) -> Result<()> {
        self.server.register_stream(name, handler)
    }

    pub fn route(&self, prefix: &str, handler: Handler) -> Result<()> {
        self.server.register_route(prefix, handler)
    }

    pub fn open_remote(&self, options: RemoteListenerOptions) -> Result<Option<Rc<dyn RemoteListener>>> {
        self.server.open_remote(options)
    }

    pub fn server_url(&self) -> Option<String> {
        self.server.port().filter(|port| *port != 0).map(|port| format!("http://127.0.0.1:{port}"))
    }

    pub fn cli<A, R>(&self, name: &str, schema: Schema, handler: impl AsyncFn(A, CliCall) -> Result<R> + 'static) -> Result<()>
    where
        A: DeserializeOwned + 'static,
        R: Serialize + 'static,
    {
        let intent = format!("{CLI_INTENT_PREFIX}{name}");
        let checked = self.register_checked(&intent, schema, async move |args, call: Option<CliCall>| handler(args, call.unwrap_or_else(quiet_call)).await)?;
        self.cli_handlers.borrow_mut().insert(name.to_owned(), checked);
        Ok(())
    }

    pub fn call_cli(&self, name: &str, args: Option<Value>, call: Option<CliCall>) -> LocalFuture<Result<Value>> {
        let handler = self.cli_handlers.borrow().get(name).cloned();
        match handler {
            Some(handler) => handler(args, call),
            None => ready(Err(err!("알 수 없는 연산입니다: {name}"))),
        }
    }

    fn register_checked<A, R>(&self, name: &str, schema: Schema, handler: impl AsyncFn(A, Option<CliCall>) -> Result<R> + 'static) -> Result<IntentHandler>
    where
        A: DeserializeOwned + 'static,
        R: Serialize + 'static,
    {
        let intent = name.to_owned();
        let handler = Rc::new(handler);
        let checked: IntentHandler = Rc::new(move |args, call| match checked_args::<A>(&schema, args) {
            Err(error) => ready(Err(invalid_arguments(&intent, &error))),
            Ok(args) => {
                let handler = handler.clone();
                guarded(move || async move { handler(args, call).await.map(json::to_value) })
            }
        });
        self.server.register_intent(name, checked.clone())?;
        Ok(checked)
    }

    pub fn r#use(&self, module: Rc<dyn AppModule>) -> Result<()> {
        if self.modules.borrow().iter().any(|existing| existing.name() == module.name()) {
            return Err(Error::msg(t!("Module already installed: {name}", name = module.name())));
        }
        self.modules.borrow_mut().push(module);
        Ok(())
    }

    pub fn has_module(&self, name: &str) -> bool {
        self.find_module(name).is_some()
    }

    pub fn module<T: ?Sized + 'static>(&self, name: &str) -> Option<Rc<T>> {
        let module = self.find_module(name)?;
        let part = module.offers().get::<T>();
        Some(part.unwrap_or_else(|| panic!("module {name} does not offer {}", type_name::<T>())))
    }

    pub fn find_module(&self, name: &str) -> Option<Rc<dyn AppModule>> {
        self.modules.borrow().iter().find(|module| module.name() == name).cloned()
    }

    fn module_list(&self) -> Vec<Rc<dyn AppModule>> {
        self.modules.borrow().clone()
    }

    pub fn reload(self: &Rc<Self>) -> Deferred<()> {
        let running = self.reloading.borrow().clone();
        let Some(running) = running else {
            let run = Deferred::new();
            self.reloading.replace(Some(run.clone()));
            let (own, settle) = (self.clone(), run.clone());
            let reloaded = rt::finally(move || {
                own.reloading.take();
                settle.resolve(());
            });
            self.publish_own_state();
            if self.services.borrow().is_none() {
                return run;
            }
            let host = self.clone();
            rt::spawn(async move {
                let _reloaded = reloaded;
                host.reload_modules().await;
            });
            return run;
        };
        let queued = self.queued_reload.borrow().clone();
        queued.unwrap_or_else(|| {
            let host = self.clone();
            let queued = rt::start(async move {
                running.wait().await;
                host.queued_reload.take();
                let next = host.reload();
                next.wait().await;
            });
            self.queued_reload.replace(Some(queued.clone()));
            queued
        })
    }

    async fn reload_modules(&self) {
        for module in self.module_list() {
            let name = module.name().to_owned();
            if let Err(error) = guarded(|| module.reload()).await {
                jskit::console_error!("[host] {name} 모듈의 스냅샷 갱신 실패: {error}");
            }
        }
    }

    fn publish_own_state(&self) {
        let (services, settings) = (self.services(), self.settings());
        let enabled = |id: &str| self.enabled_modules.iter().any(|own| own == id);
        let state = AppStateValue {
            bootstrapped: self.bootstrapped.get(),
            onboarding: self.onboarding.get(),
            modules: MODULE_CATALOG
                .iter()
                .map(|spec| AppModuleValue {
                    id: spec.id.clone(),
                    title: spec.title(),
                    description: spec.description(),
                    requires: spec.requires.clone(),
                    enabled: enabled(&spec.id),
                })
                .collect(),
            sections: MODULE_CATALOG
                .iter()
                .filter(|spec| enabled(&spec.id))
                .flat_map(|spec| &spec.sections)
                .map(|section| AppSectionValue { id: section.id.clone(), group: section.group })
                .collect(),
            sidebar: visible_sidebar(&settings.sidebar, &self.enabled_modules),
            vault_notice: services.as_ref().and_then(|services| services.vault_notice.clone()),
            meeting_notices: services.as_ref().map(|services| services.meeting_notices.clone()).unwrap_or_default(),
            error: self.error.borrow().clone(),
        };
        self.publish(APP_TOPIC, &state);
        if self.settings_loaded.get() {
            self.publish(SETTINGS_TOPIC, &*settings);
        }
        self.publish(LOCALE_TOPIC, &LocaleStateValue { locale: settings.locale });
    }

    pub fn preview_locale(self: &Rc<Self>, locale: Locale) {
        let settings = self.settings();
        if !self.onboarding.get() || locale == settings.locale {
            return;
        }
        self.settings.replace(Rc::new(IntegrationSettings { locale, ..(*settings).clone() }));
        self.apply_locale(locale);
        self.reload();
    }

    fn apply_locale(&self, locale: Locale) {
        if let Some(apply) = &self.locale {
            apply(locale);
        }
    }

    pub fn bootstrap(self: &Rc<Self>) -> Deferred<()> {
        if self.bootstrapped.get() {
            return Deferred::resolved(());
        }
        let running = self.bootstrapping.borrow().clone();
        running.unwrap_or_else(|| {
            let run = Deferred::new();
            self.bootstrapping.replace(Some(run.clone()));
            self.error.take();
            self.publish_own_state();
            let (host, own, settle) = (self.clone(), self.clone(), run.clone());
            rt::spawn(async move {
                let _started = rt::finally(move || {
                    own.bootstrapping.take();
                    settle.resolve(());
                });
                rt::sleep(1).await;
                host.run_bootstrap().await;
            });
            run
        })
    }

    async fn run_bootstrap(self: &Rc<Self>) {
        let started = rt::caught(self.start_modules()).await.flatten();
        self.bootstrapped.set(started.is_ok());
        if let Err(error) = started {
            self.error.replace(Some(t!("Startup failed: {error}", error = error.message())));
        }
        let run = self.reload();
        run.wait().await;
    }

    async fn start_modules(self: &Rc<Self>) -> Result<()> {
        let saved: Option<IntegrationSettings> = self.store.fetch(EntityKind::Setting, INTEGRATION_SETTINGS_ID, &integration_settings_schema())?;
        let settings = Rc::new(saved.unwrap_or_else(|| (self.default_settings)()));
        let locale = settings.locale;
        self.settings.replace(settings);
        self.settings_loaded.set(true);
        self.apply_locale(locale);
        self.assemble_now().await?;
        for module in self.module_list() {
            guarded(|| module.bootstrapped()).await?;
        }
        Ok(())
    }

    async fn assemble_now(&self) -> Result<()> {
        let modules = self.module_list();
        let services = Rc::new((self.assemble)(AssembleInput {
            settings: self.settings(),
            store: self.store.clone(),
            notifier: self.notifier.clone(),
            modules: modules.iter().map(|module| module.name().to_owned()).collect::<IndexSet<_>>(),
            clients: self.clients.clone(),
        })?);
        self.services.replace(Some(services.clone()));
        for module in modules {
            guarded(|| module.assembled(services.clone())).await?;
        }
        Ok(())
    }

    async fn bootstrap_settled(&self) {
        let running = self.bootstrapping.borrow().clone();
        if let Some(running) = running {
            running.wait().await;
        }
    }

    pub async fn save_settings(self: &Rc<Self>, next: IntegrationSettings) -> Result<()> {
        self.bootstrap_settled().await;
        let modules = resolve_modules(&next.modules);
        let saved = Rc::new(IntegrationSettings { id: INTEGRATION_SETTINGS_ID.to_owned(), modules, ..next });
        let was_onboarding = self.onboarding.get();
        let modules_changed = was_onboarding || saved.modules != self.enabled_modules;
        if modules_changed && !was_onboarding && !self.idle() {
            return Err(Error::msg(t!("You can't change the enabled features while recording. Stop the recording, then save again.")));
        }
        self.store.upsert(EntityKind::Setting, &*saved)?;
        let locale = saved.locale;
        self.settings.replace(saved);
        self.settings_loaded.set(true);
        self.onboarding.set(false);
        self.apply_locale(locale);
        if modules_changed && self.restart() {
            return Ok(());
        }
        if !self.bootstrapped.get() {
            let run = self.bootstrap();
            run.wait().await;
            return Ok(());
        }
        self.assemble_and_reload().await
    }

    pub async fn reassemble(self: &Rc<Self>) -> Result<()> {
        self.bootstrap_settled().await;
        if !self.bootstrapped.get() {
            return Ok(());
        }
        self.assemble_and_reload().await
    }

    async fn assemble_and_reload(self: &Rc<Self>) -> Result<()> {
        if self.idle() {
            self.assemble_now().await?;
        }
        let run = self.reload();
        run.wait().await;
        Ok(())
    }

    pub fn idle(&self) -> bool {
        let blockers = self.blockers.borrow().clone();
        !blockers.iter().any(|blocked| blocked())
    }

    pub fn backup(&self, target: &str) -> Result<bool> {
        match &self.backup {
            Some(backup) => backup(target).map(|()| true),
            None => Ok(false),
        }
    }

    pub fn block_reassembly(&self, predicate: impl Fn() -> bool + 'static) {
        self.blockers.borrow_mut().push(Rc::new(predicate));
    }

    pub fn restart(&self) -> bool {
        match &self.restart {
            Some(restart) => {
                restart();
                true
            }
            None => false,
        }
    }

    pub async fn client_quitting(&self) {
        for module in self.module_list() {
            let name = module.name().to_owned();
            if let Err(error) = guarded(|| module.client_quitting()).await {
                jskit::console_error!("[host] {name} 모듈이 앱 종료를 매듭짓지 못했습니다: {error}");
            }
        }
    }

    pub async fn shutdown(&self) {
        if self.closed.replace(true) {
            return;
        }
        for module in self.module_list().into_iter().rev() {
            let name = module.name().to_owned();
            if let Err(error) = guarded(|| module.shutdown()).await {
                jskit::console_error!("[host] {name} 모듈 종료 실패: {error}");
            }
        }
        if let Some(wiki) = self.services().and_then(|services| services.wiki.clone()) {
            wiki.close();
        }
    }
}

pub fn quiet_call() -> CliCall {
    CliCall { log: Rc::new(|_| {}), signal: AbortSignal::never(), cwd: None }
}

fn checked_args<A: DeserializeOwned>(schema: &Schema, args: Option<Value>) -> Result<A, SchemaError> {
    let parsed = schema.parse_present(args)?;
    let decoded = match parsed {
        Some(value) => serde_json::from_value(value),
        None => serde_json::from_value(Value::Null).or_else(|_| serde_json::from_value(Value::Object(Map::new()))),
    };
    decoded.map_err(|error| SchemaError::custom(error.to_string()))
}

fn invalid_arguments(name: &str, error: &SchemaError) -> Error {
    let paths: IndexSet<String> = error.issues.iter().map(|issue| issue.at()).filter(|path| !path.is_empty()).collect();
    let paths = paths.into_iter().collect::<Vec<_>>().join(", ");
    let place = if paths.is_empty() { String::new() } else { format!(": {paths}") };
    Error::msg(translate(None, "Invalid arguments ({name}){where}", &[("name", name.into()), ("where", place.into())]))
}

fn guarded<T: 'static, Done: Future<Output = Result<T>> + 'static>(start: impl FnOnce() -> Done) -> LocalFuture<Result<T>> {
    match rt::attempt(start) {
        Ok(work) => boxed(async move { rt::caught(work).await.flatten() }),
        Err(panic) => ready(Err(panic)),
    }
}
