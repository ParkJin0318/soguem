use std::rc::Rc;

use feature_browser::BrowserSeams;
use feature_calendar::CalendarOptions;
use feature_desktop::DesktopSeams;
use feature_git::GitOptions;
use feature_meetings::MeetingsModuleOptions;
use feature_plugins::PluginsOptions;
use feature_remote::RemoteOptions;
use feature_sessions::{DEFAULT_PREWARM_MS, SessionsModuleOptions};
use feature_usage::UsageOptions;
use feature_wiki::WikiOptions;
use jskit::Result;
use jskit::rt;
use server_host::{AppHost, AppModule, ServerAddons, gateway, server_addons};
use server_knowledge::module::KnowledgeOptions;
use server_session::engine::{SESSION_ENGINE, SessionEngine, SessionEngineOptions};
use server_session::packs::server_packs_root;
use shared_base::{BuiltinModuleID, MODULE_CATALOG};

use crate::agent_base::{self, AgentBaseOptions};
use crate::app_update::{self, AppUpdateSeams};
use crate::cli_system;
use crate::onboarding::module::{self as onboarding, OnboardingModuleOptions};
use crate::settings_form::{self, SETTINGS_FORM_MODULE, SettingsFormOptions};
use crate::terminal_cli::{self, TerminalCliOptions};
use crate::terminal_mcp::{self, TerminalMcpOptions};
use crate::terminal_packs::{self, TerminalPacksOptions};

type Installed = Vec<Rc<dyn AppModule>>;

const ORDER: [BuiltinModuleID; 12] = [
    BuiltinModuleID::Sessions,
    BuiltinModuleID::Genui,
    BuiltinModuleID::Devices,
    BuiltinModuleID::Desktop,
    BuiltinModuleID::Browser,
    BuiltinModuleID::Remote,
    BuiltinModuleID::Calendar,
    BuiltinModuleID::Wiki,
    BuiltinModuleID::Plugins,
    BuiltinModuleID::Git,
    BuiltinModuleID::Usage,
    BuiltinModuleID::Meetings,
];

#[derive(Clone, Copy, Debug, Default)]
pub struct InstallModulesOptions {
    pub auto_setup: bool,
}

fn refresh_settings_form(host: &Rc<AppHost>) -> Rc<dyn Fn()> {
    let host = Rc::downgrade(host);
    Rc::new(move || {
        if let Some(form) = host.upgrade().and_then(|host| host.find_module(SETTINGS_FORM_MODULE)) {
            rt::spawn(async move {
                let _ = form.reload().await;
            });
        }
    })
}

fn install_sessions(host: &Rc<AppHost>) -> Result<Installed> {
    let mut installed: Installed = Vec::new();
    let engine = match host.module::<SessionEngine>(SESSION_ENGINE) {
        Some(engine) => engine,
        None => {
            let options = SessionEngineOptions { probe_models: true, models_changed: Some(refresh_settings_form(host)), ..SessionEngineOptions::default() };
            let engine = server_session::engine::install(host, options)?;
            installed.push(engine.clone());
            engine
        }
    };
    installed.push(feature_sessions::install(host, &engine, SessionsModuleOptions { prewarm: Some(DEFAULT_PREWARM_MS), ..SessionsModuleOptions::default() })?);
    Ok(installed)
}

fn install_builtin(id: BuiltinModuleID, host: &Rc<AppHost>) -> Result<Installed> {
    let on_engine = |install: &dyn Fn(&Rc<SessionEngine>) -> Result<Rc<dyn AppModule>>| {
        host.module::<SessionEngine>(SESSION_ENGINE).map(|engine| install(&engine)).transpose().map(|module| module.into_iter().collect())
    };
    match id {
        BuiltinModuleID::Sessions => install_sessions(host),
        BuiltinModuleID::Genui => on_engine(&|engine| Ok(feature_genui::install(engine))),
        BuiltinModuleID::Devices => on_engine(&|engine| feature_devices::install(host, engine, None)),
        BuiltinModuleID::Desktop => on_engine(&|engine| feature_desktop::install(host, engine, DesktopSeams::default())),
        BuiltinModuleID::Browser => on_engine(&|engine| feature_browser::install(host, engine, BrowserSeams::default())),
        BuiltinModuleID::Remote => on_engine(&|_| Ok(feature_remote::install(host, RemoteOptions::default())?)),
        BuiltinModuleID::Calendar => Ok(vec![feature_calendar::install(host, CalendarOptions::default())?]),
        BuiltinModuleID::Wiki => Ok(vec![feature_wiki::install(host, WikiOptions::default())?]),
        BuiltinModuleID::Plugins => Ok(vec![feature_plugins::install(host, PluginsOptions::default())?]),
        BuiltinModuleID::Git => Ok(vec![feature_git::install(host, GitOptions::default())?]),
        BuiltinModuleID::Usage => Ok(vec![feature_usage::install(host, UsageOptions::default())?]),
        BuiltinModuleID::Meetings => Ok(vec![feature_meetings::install(host, MeetingsModuleOptions::default())?]),
    }
}

pub fn install_modules(host: &Rc<AppHost>, addons: Option<ServerAddons>, options: InstallModulesOptions) -> Result<()> {
    let addons = addons.unwrap_or_else(server_addons);
    let enabled = |id: &str| host.enabled_modules.iter().any(|own| own == id);
    let use_all = |modules: Installed| modules.into_iter().try_for_each(|module| host.r#use(module));
    if !host.enabled_modules.is_empty() {
        host.r#use(server_knowledge::module::install(host, KnowledgeOptions::default())?)?;
    }
    for id in ORDER {
        if !enabled(id.as_str()) {
            continue;
        }
        use_all(install_builtin(id, host)?)?;
        if let Some(extend) = addons.extensions.get(&id) {
            use_all(extend(host)?)?;
        }
    }
    for spec in MODULE_CATALOG.iter() {
        if BuiltinModuleID::parse(&spec.id).is_some() || !enabled(&spec.id) {
            continue;
        }
        if let Some(install) = addons.modules.get(&spec.id) {
            use_all(install(host)?)?;
        }
    }
    let changed = Some(refresh_settings_form(host));
    host.r#use(agent_base::install(host, AgentBaseOptions { probe_models: true, changed, ..AgentBaseOptions::default() })?)?;
    host.r#use(settings_form::install(host, SettingsFormOptions { auto_setup: options.auto_setup, ..SettingsFormOptions::default() })?)?;
    if host.onboarding() {
        host.r#use(onboarding::install(host, OnboardingModuleOptions::default())?)?;
    }
    host.r#use(app_update::install(host, AppUpdateSeams::real(host))?)?;
    host.r#use(terminal_packs::install(host, TerminalPacksOptions::default())?)?;
    host.r#use(terminal_cli::install(host, TerminalCliOptions::default()))?;
    host.r#use(terminal_mcp::install(host, TerminalMcpOptions::default()))?;
    host.r#use(gateway::module::install(host, &server_packs_root())?)?;
    host.r#use(cli_system::install(host)?)
}
