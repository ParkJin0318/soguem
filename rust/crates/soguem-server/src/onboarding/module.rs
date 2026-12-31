use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use indexmap::IndexMap;
use jskit::rt::{self, LocalFuture, ready};
use jskit::{Result, Value, bail, json};
use server_data::{expand_tilde, sys};
use server_engine::{agent_executable_setting, server_agents};
use server_host::{AppHost, AppModule};
use server_session::{SessionShellContext, resolve_executable};
use shared_base::{Locale, describe_error, t};
use shared_protocol::{IntegrationSettings, SettingsCheckItem, events, integration_settings_schema, intents, topics};
use shared_session::AgentKind;

use super::chat::{
    ConnectionFactory, OnboardingChat, OnboardingChatInit, OnboardingLaunch, OnboardingLaunchOutcome, OnboardingLaunchProblem, OnboardingLauncher,
};
use super::draft::{DraftSuggestions, OnboardingDraft};
use super::scan::{ScanSeams, scan_machine};
use crate::settings_check::{SettingsCheckSeams, check_settings};
use crate::settings_suggest::{SettingsSuggestSeams, SettingsSuggester};

pub const ONBOARDING_MODULE: &str = "onboarding";

pub type SettingsChecker = Rc<dyn Fn(&IntegrationSettings) -> Vec<SettingsCheckItem>>;

#[derive(Clone, Default)]
pub struct OnboardingModuleOptions {
    pub suggestions: Option<Rc<dyn DraftSuggestions>>,
    pub check: Option<SettingsChecker>,
    pub launch: Option<OnboardingLauncher>,
    pub connection: Option<ConnectionFactory>,
}

#[derive(Clone)]
struct Conversation {
    draft: Rc<OnboardingDraft>,
    chat: Rc<OnboardingChat>,
}

struct OnboardingModule {
    host: Weak<AppHost>,
    suggestions: Rc<dyn DraftSuggestions>,
    check: SettingsChecker,
    launch: OnboardingLauncher,
    connection: Option<ConnectionFactory>,
    open: RefCell<Option<Conversation>>,
    open_requested: Cell<bool>,
    opening: Cell<bool>,
}

fn launch_with(agent: AgentKind, written: &str, environment: IndexMap<String, String>) -> Result<OnboardingLaunchOutcome> {
    let executable = if written.starts_with('/') || written.starts_with('~') {
        Some(expand_tilde(written)).filter(|path| sys::exists(path))
    } else {
        resolve_executable(written, environment.get("PATH").map(String::as_str))
    };
    if let Some(executable) = executable {
        return Ok(OnboardingLaunchOutcome::Launch(OnboardingLaunch { executable, environment }));
    }
    let name = server_agents(None).get(agent)?.label().to_owned();
    let problem = t!("Couldn't find {name}. Install it and sign in to set up soguem in a conversation.", name = name);
    Ok(OnboardingLaunchOutcome::Problem(OnboardingLaunchProblem { problem, missing: true }))
}

impl OnboardingModule {
    fn new(host: &Rc<AppHost>, options: OnboardingModuleOptions) -> Rc<Self> {
        Rc::new_cyclic(|this: &Weak<Self>| {
            let (this, shell) = (this.clone(), Rc::new(SessionShellContext::new()));
            let from_shell: OnboardingLauncher = Rc::new(move |agent| {
                let (this, shell) = (this.clone(), shell.clone());
                rt::boxed(async move {
                    let environment = shell.environment().await;
                    let open = this.upgrade().and_then(|this| this.open.borrow().clone());
                    let written = open.map(|open| agent_executable_setting(&open.draft.draft(), agent).to_owned()).filter(|written| !written.is_empty());
                    launch_with(agent, written.as_deref().unwrap_or(agent.as_str()), environment)
                })
            });
            let seams = SettingsCheckSeams::default();
            Self {
                host: Rc::downgrade(host),
                suggestions: options.suggestions.unwrap_or_else(|| SettingsSuggester::new(SettingsSuggestSeams::default())),
                check: options.check.unwrap_or_else(|| Rc::new(move |settings| check_settings(settings, &seams, &[]))),
                launch: options.launch.unwrap_or(from_shell),
                connection: options.connection,
                open: RefCell::default(),
                open_requested: Cell::new(false),
                opening: Cell::new(false),
            }
        })
    }

    fn opened(&self) -> Result<Conversation> {
        let Some(open) = self.open.borrow().clone() else { bail!("{}", t!("Onboarding isn't ready yet.")) };
        Ok(open)
    }

    fn begin(&self) {
        let Some(Conversation { draft, chat }) = self.open.borrow().clone().filter(|_| self.open_requested.get() && !self.opening.get()) else { return };
        self.opening.set(true);
        let started = draft.start();
        rt::spawn(async move {
            started.ended().await;
            if let Err(error) = chat.check_availability().await {
                jskit::console_error!("[onboarding] {}", describe_error(&error));
            }
        });
    }

    fn converse(&self, host: &Rc<AppHost>) -> Conversation {
        let talk: Rc<RefCell<Weak<OnboardingChat>>> = Rc::default();
        let (publisher, listening) = (Rc::downgrade(host), talk.clone());
        let changed = move |value| {
            if let Some(host) = publisher.upgrade() {
                host.publish_topic::<topics::OnboardingDraft>(&value);
            }
            let chat = listening.borrow().upgrade();
            if let Some(chat) = chat {
                chat.refresh();
            }
        };
        let draft = OnboardingDraft::new((*host.settings()).clone(), self.suggestions.clone(), changed, None);
        let (scanned, suggestions, scan_check) = (draft.clone(), self.suggestions.clone(), self.check.clone());
        let (ready_draft, check) = (draft.clone(), self.check.clone());
        let (publisher, emitter) = (Rc::downgrade(host), Rc::downgrade(host));
        let chat = OnboardingChat::new(OnboardingChatInit {
            draft: draft.clone(),
            scan: Rc::new(move || {
                let seams = ScanSeams { suggestions: suggestions.clone(), check: scan_check.clone() };
                let settings = scanned.draft();
                rt::boxed(async move { scan_machine(settings, seams).await })
            }),
            readiness: Rc::new(move || check(&ready_draft.draft())),
            launch: self.launch.clone(),
            publish: Rc::new(move |value| {
                if let Some(host) = publisher.upgrade() {
                    host.publish_topic::<topics::OnboardingChat>(&value);
                }
            }),
            emit: Rc::new(move |value| {
                if let Some(host) = emitter.upgrade() {
                    host.emit_event::<events::OnboardingChatStream>(&value);
                }
            }),
            connection: self.connection.clone(),
            agent: None,
            observe: None,
            model: None,
            now: None,
        });
        talk.replace(Rc::downgrade(&chat));
        Conversation { draft, chat }
    }
}

fn accept(host: &Rc<AppHost>, module: &Rc<OnboardingModule>) -> Result<()> {
    let own = module.clone();
    host.handle::<intents::OnboardingOpen>(async move |_| {
        own.open_requested.set(true);
        own.begin();
        Ok(())
    })?;
    let own = module.clone();
    host.handle::<intents::OnboardingDraftPatch>(async move |args| {
        own.opened()?.draft.patch_fields(&args.patch)?;
        let locale = args.patch.get("locale").and_then(Value::as_str).and_then(Locale::parse);
        if let Some((host, locale)) = own.host.upgrade().zip(locale) {
            host.preview_locale(locale);
        }
        Ok(())
    })?;
    let own = module.clone();
    host.handle::<intents::OnboardingChatStart>(async move |_| own.opened()?.chat.start().wait().await)?;
    let own = module.clone();
    host.handle::<intents::OnboardingChatSend>(async move |args| own.opened()?.chat.send(&args.text))?;
    let own = module.clone();
    host.handle::<intents::OnboardingChatAction>(async move |args| own.opened()?.chat.action(&args))?;
    let own = module.clone();
    host.handle::<intents::OnboardingChatStop>(async move |_| {
        own.opened()?.chat.stop();
        Ok(())
    })?;
    let own = module.clone();
    host.handle::<intents::OnboardingStart>(async move |_| {
        let draft = own.opened()?.draft.draft();
        let settings = integration_settings_schema().decode::<IntegrationSettings>(&json::to_value(&draft))?;
        match own.host.upgrade() {
            Some(host) => host.save_settings(settings).await,
            None => Ok(()),
        }
    })
}

pub fn install(host: &Rc<AppHost>, options: OnboardingModuleOptions) -> Result<Rc<dyn AppModule>> {
    let module = OnboardingModule::new(host, options);
    accept(host, &module)?;
    Ok(module)
}

impl AppModule for OnboardingModule {
    fn name(&self) -> &str {
        ONBOARDING_MODULE
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        if let Some(host) = self.host.upgrade() {
            let open = self.converse(&host);
            self.open.replace(Some(open.clone()));
            host.publish_topic::<topics::OnboardingDraft>(&open.draft.topic());
            open.chat.refresh();
            self.begin();
        }
        ready(Ok(()))
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        let open = self.open.borrow().clone();
        if let Some(Conversation { draft, chat }) = open {
            if let Some(host) = self.host.upgrade() {
                host.publish_topic::<topics::OnboardingDraft>(&draft.topic());
            }
            chat.refresh();
        }
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        let open = self.open.borrow().clone();
        if let Some(Conversation { chat, .. }) = open {
            chat.shutdown();
        }
        ready(Ok(()))
    }
}
