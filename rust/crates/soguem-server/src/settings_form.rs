use std::rc::{Rc, Weak};

use agent_drivers::{Agents, CatalogEntry};
use indexmap::IndexSet;
use jskit::rt::{LocalFuture, ready};
use jskit::{Result, bail};
use serde::Deserialize;
use server_data::{TerminalSeams, run_in_terminal};
use server_engine::server_agents;
use server_host::{AppHost, AppModule, MeetingsSeam, confirm_or_preview};
use server_session::PermissionModeMemory;
use shared_base::{MODULE_IDS, ModuleID, t, tc};
use shared_protocol::{
    CLAUDE_MODELS, IntegrationSettings, SESSION_NOTIFICATION_KINDS, SESSION_NOTIFICATION_LEVELS, SessionNotificationKind, SessionNotificationLevel,
    SettingsCheckValue, SettingsFormHelpOption, SettingsFormOption, SettingsFormStateValue, SettingsSetupID, SettingsSetupJob, SettingsSetupJobState,
    SettingsSetupStateValue, THEME_MODES, ThemeMode, claude_model_display_name, intents, summary_model_ref, topics,
};
use shared_session::{AgentKind, ModelRef, model_key};
use soguem_tools::{APP_OPERATIONS, AppServerSetup, AppServerSetupJob, AppServerSetupJobState};
use zodlite::{array, boolean, enumeration, object, shape, string};

use feature_meetings::{TRANSCRIPTION_LANGUAGE_OPTIONS, scheduled_prompt_lead_options, scheduled_prompt_trail_options};

use crate::onboarding::draft::DraftSuggestions;
use crate::settings_check::{SettingsCheckSeams, check_settings, missing_model_setups};
use crate::settings_packs::settings_packs;
use crate::settings_setup::{SettingsSetup, SettingsSetupHooks, SettingsSetupSeams};
use crate::settings_suggest::{SettingsSuggestSeams, SettingsSuggester};

pub const SETTINGS_FORM_TOPIC: &str = "settings.form";
pub const SETTINGS_FORM_MODULE: &str = "settingsForm";

const NO_REASSEMBLY: [SettingsSetupID; 2] = [SettingsSetupID::ScreenCapture, SettingsSetupID::WikiTools];

fn form_option(value: impl ToString, label: String) -> SettingsFormOption {
    SettingsFormOption { value: value.to_string(), label }
}

fn mode_label(mode: ThemeMode) -> String {
    match mode {
        ThemeMode::System => t!("System"),
        ThemeMode::Light => t!("Light"),
        ThemeMode::Dark => t!("Dark"),
    }
}

fn notification_kind(kind: SessionNotificationKind) -> SettingsFormHelpOption {
    let (label, help) = match kind {
        SessionNotificationKind::Permission => (t!("Permission request"), t!("When a session waits for permission to use a tool or go ahead with a plan.")),
        SessionNotificationKind::Idle => (
            t!("Response done"),
            t!(
                "When a session in the Sessions tab finishes its turn and waits for the next instruction. The body is the turn summary the session left, or the usage limit and when it resets if the turn ended on a limit."
            ),
        ),
        SessionNotificationKind::Question => (t!("Question"), t!("When a session asks you to pick an option, or an MCP server or CLI waits for input.")),
    };
    SettingsFormHelpOption { value: kind.to_string(), label, help }
}

fn notification_level(level: SessionNotificationLevel) -> String {
    match level {
        SessionNotificationLevel::Off => tc!("settings-form", "Off"),
        SessionNotificationLevel::Badge => t!("Badge"),
        SessionNotificationLevel::Banner => t!("Banner"),
    }
}

fn fixed_summary_models(kind: AgentKind) -> Option<Vec<(String, String)>> {
    match kind {
        AgentKind::Claude => Some(CLAUDE_MODELS.iter().map(|model| (model.to_string(), claude_model_display_name(*model).to_owned())).collect()),
        AgentKind::Agy | AgentKind::Local => None,
    }
}

fn summary_models(kind: AgentKind, catalog: &[CatalogEntry]) -> Vec<(String, String)> {
    fixed_summary_models(kind).unwrap_or_else(|| {
        let listed = catalog.iter().find(|entry| entry.agent == kind).map(|entry| entry.models.as_slice()).unwrap_or_default();
        listed.iter().map(|model| (model.value.clone(), model.name.clone())).collect()
    })
}

pub fn summary_model_options(settings: &IntegrationSettings, agents: &Agents, catalog: &[CatalogEntry]) -> Result<Vec<SettingsFormOption>> {
    let mut options = Vec::new();
    for definition in agents.all() {
        let agent = definition.kind();
        for (model, label) in summary_models(agent, catalog) {
            options.push(form_option(model_key(&ModelRef { agent, model }), format!("{} · {label}", definition.label())));
        }
    }
    let current = summary_model_ref(settings);
    let key = model_key(&current);
    if !options.iter().any(|option| option.value == key) {
        options.push(form_option(key, format!("{} · {}", agents.get(current.agent)?.label(), current.model)));
    }
    Ok(options)
}

pub type CatalogSource = Rc<dyn Fn() -> Vec<CatalogEntry>>;

#[derive(Clone, Default)]
pub struct SettingsFormOptions {
    pub check: SettingsCheckSeams,
    pub catalog: Option<CatalogSource>,
    pub suggest: SettingsSuggestSeams,
    pub setup: SettingsSetupSeams,
    pub terminal: TerminalSeams,
    pub auto_setup: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServerSetup {
    vault_path: Option<String>,
    modules: Option<Vec<ModuleID>>,
    models: Option<bool>,
    confirm: Option<bool>,
}

fn setup_job(job: SettingsSetupJob) -> AppServerSetupJob {
    let state = match job.state {
        SettingsSetupJobState::Running => AppServerSetupJobState::Running,
        SettingsSetupJobState::Done => AppServerSetupJobState::Done,
        SettingsSetupJobState::Failed => AppServerSetupJobState::Failed,
    };
    AppServerSetupJob { id: job.id.to_string(), state, detail: job.detail }
}

async fn set_up_server(host: &Rc<AppHost>, setup: &Rc<SettingsSetup>, args: ServerSetup) -> Result<AppServerSetup> {
    let mut changes = Vec::new();
    if let Some(path) = &args.vault_path {
        changes.push(format!("vault {path}"));
    }
    if let Some(modules) = &args.modules {
        changes.push(format!("모듈 {}", modules.join(", ")));
    }
    if args.models == Some(true) {
        changes.push("모델 설치".to_owned());
    }
    if !changes.is_empty() {
        confirm_or_preview(args.confirm, "서버 설정 — 켠 모듈이 바뀌면 서버가 다시 뜬다", Some(&changes.join("\n")))?;
    }
    let saved = args.vault_path.is_some() || args.modules.is_some();
    let mut restarting = false;
    if saved {
        let mut next = (*host.settings()).clone();
        let kept = if host.onboarding() { Vec::new() } else { std::mem::take(&mut next.modules) };
        let wanted: IndexSet<ModuleID> = kept.into_iter().chain(args.modules.unwrap_or_default()).collect();
        next.modules = wanted.into_iter().collect();
        next.vault_path = args.vault_path.unwrap_or(next.vault_path);
        restarting = host.onboarding() || next.modules != host.enabled_modules;
        host.save_settings(next).await?;
    }
    if args.models == Some(true) {
        setup.start(SettingsSetupID::Knowledge);
    }
    let settings = host.settings();
    Ok(AppServerSetup {
        saved,
        restarting,
        vault_path: settings.vault_path.clone(),
        modules: settings.modules.clone(),
        jobs: setup.value().into_iter().map(setup_job).collect(),
    })
}

struct SettingsFormModule {
    host: Weak<AppHost>,
    setup: Rc<SettingsSetup>,
    agents: Rc<Agents>,
    catalog: CatalogSource,
    check: SettingsCheckSeams,
    auto_setup: bool,
}

impl SettingsFormModule {
    fn publish(&self, host: &AppHost) -> Result<()> {
        host.publish_topic::<topics::SettingsForm>(&SettingsFormStateValue {
            recording: host.module::<dyn MeetingsSeam>("meetings").is_some_and(|meetings| meetings.is_recording()),
            model_options: summary_model_options(&host.settings(), &self.agents, &(self.catalog)())?,
            language_options: TRANSCRIPTION_LANGUAGE_OPTIONS.iter().map(|option| form_option(option.value, (option.label)())).collect(),
            scheduled_prompt_lead_options: scheduled_prompt_lead_options(),
            scheduled_prompt_trail_options: scheduled_prompt_trail_options(),
            theme_mode_options: THEME_MODES.iter().map(|mode| form_option(mode, mode_label(*mode))).collect(),
            session_notification_kinds: SESSION_NOTIFICATION_KINDS.iter().copied().map(notification_kind).collect(),
            session_notification_levels: SESSION_NOTIFICATION_LEVELS.iter().map(|level| form_option(level, notification_level(*level))).collect(),
        });
        publish_setup(host, self.setup.value());
        Ok(())
    }
}

fn publish_setup(host: &AppHost, jobs: Vec<SettingsSetupJob>) {
    host.publish_topic::<topics::SettingsSetup>(&SettingsSetupStateValue { jobs });
}

fn setup_hooks(host: &Rc<AppHost>) -> SettingsSetupHooks {
    let (publisher, assembler) = (Rc::downgrade(host), Rc::downgrade(host));
    SettingsSetupHooks {
        changed: Rc::new(move |jobs| {
            if let Some(host) = publisher.upgrade() {
                publish_setup(&host, jobs);
            }
        }),
        finished: Rc::new(move |id| match assembler.upgrade() {
            Some(host) if !NO_REASSEMBLY.contains(&id) => jskit::rt::boxed(async move { host.reassemble().await }),
            _ => ready(Ok(())),
        }),
    }
}

pub fn install(host: &Rc<AppHost>, options: SettingsFormOptions) -> Result<Rc<dyn AppModule>> {
    let SettingsFormOptions { check, catalog, suggest, setup, terminal, auto_setup } = options;
    let suggester = SettingsSuggester::new(suggest);
    host.handle::<intents::SettingsSuggest>(async move |args| suggester.suggest(args).await)?;
    host.handle::<intents::SettingsPacks>(async move |_| Ok(settings_packs(None)))?;
    let setup = SettingsSetup::new(setup_hooks(host), setup);
    let own = setup.clone();
    host.handle::<intents::SettingsSetup>(async move |args| {
        own.start(args.id);
        Ok(())
    })?;
    let schema = object(shape! {
        "vaultPath": string().optional(),
        "modules": array(enumeration(MODULE_IDS.iter())).optional(),
        "models": boolean().optional(),
        "confirm": boolean().optional(),
    });
    let (own, owner) = (setup.clone(), Rc::downgrade(host));
    host.cli(APP_OPERATIONS.server_setup, schema, async move |args: ServerSetup, _| match owner.upgrade() {
        Some(host) => set_up_server(&host, &own, args).await,
        None => bail!("server is gone"),
    })?;
    let (own, seams) = (setup.clone(), check.clone());
    host.handle::<intents::SettingsCheck>(async move |args| Ok(SettingsCheckValue { items: check_settings(&args.settings, &seams, &own.value()) }))?;
    let seams = check.clone();
    host.handle::<intents::SettingsTerminal>(async move |args| {
        if !check_settings(&args.settings, &seams, &[]).iter().any(|item| item.command.as_ref() == Some(&args.command)) {
            bail!("{}", t!("That command is not in the setup status."));
        }
        run_in_terminal(&args.command, terminal.clone()).await
    })?;
    let store = host.store.clone();
    let remembered: CatalogSource = Rc::new(move || PermissionModeMemory::new(store.clone()).catalog().unwrap_or_default());
    Ok(Rc::new(SettingsFormModule { host: Rc::downgrade(host), setup, agents: server_agents(None), catalog: catalog.unwrap_or(remembered), check, auto_setup }))
}

impl AppModule for SettingsFormModule {
    fn name(&self) -> &str {
        SETTINGS_FORM_MODULE
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        ready(self.host.upgrade().map_or(Ok(()), |host| self.publish(&host)))
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        if let Some(host) = self.host.upgrade().filter(|host| self.auto_setup && !host.onboarding()) {
            self.setup.provision(&missing_model_setups(&host.settings(), &self.check));
        }
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.setup.shutdown();
        ready(Ok(()))
    }
}
