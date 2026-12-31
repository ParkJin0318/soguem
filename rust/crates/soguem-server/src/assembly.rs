use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use feature_calendar::{CalendarFeedKind, CalendarFeedService, CalendarPart};
use feature_meetings::{
    EngineSummaryRunner, LocalMeetingStore, MeetingHostProfile, MeetingNotifying, MeetingPaths, NativeMeetingAssembly, NativeMeetingsInit,
    assemble_native_meetings, meeting_settings,
};
use indexmap::IndexMap;
use jskit::rt::{LocalFuture, boxed};
use jskit::{Result, text};
use server_data::sys::{dirname, exists, homedir, is_directory, join, read_text, resolve};
use server_data::wiki::store::WikiCacheTarget;
use server_data::wiki::wiki_index::{WikiIndex, WikiIndexOptions, environment_locale};
use server_data::{LocalStore, NotificationSink, expand_tilde, is_executable_file, meeting_support_directory, process_env};
use server_engine::{HeadlessRunnerOptions, headless_runner};
use server_host::{AppNotifier, AssembleInput, BaseServices, ClientRegistry, Parts};
use server_session::packs::server_packs_root;
use server_session::shell_environment::{SessionShellContext, resolve_executable};
use shared_base::t;
use shared_protocol::IntegrationSettings;

use crate::service::running_runtime;

const LOCALE_TIMEOUT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(5);

#[derive(Clone, Default)]
pub struct AssembleOverrides {
    pub audio_helper: Option<Rc<dyn Fn() -> Option<String>>>,
    pub meeting_profile: Option<MeetingHostProfile>,
}

struct MeetingNotices(Rc<AppNotifier>);

impl MeetingNotifying for MeetingNotices {
    fn notice(&self, message: &str) -> LocalFuture<Result<()>> {
        let posted = self.0.notice(message);
        boxed(async move {
            posted.await;
            Ok(())
        })
    }
}

pub fn soguem_meeting_profile(base: Option<&str>) -> MeetingHostProfile {
    let base = base.map_or_else(meeting_support_directory, str::to_owned);
    MeetingHostProfile {
        app_support_name: "soguem".to_owned(),
        display_name: "soguem".to_owned(),
        paths: MeetingPaths {
            recordings: join(&[&base, "recordings"]),
            models: join(&[&base, "models"]),
            diarization: join(&[&base, "diarization"]),
            support_directory: base,
        },
    }
}

fn vault_missing_notice() -> String {
    t!("The vault isn't mounted, so the wiki tab is empty. Check the vault path in Settings or the llm-wiki symlink in the soguem repo.")
}

fn defaults_locale() -> Option<String> {
    let mut command = Command::new("/usr/bin/defaults");
    command.args(["read", "-g", "AppleLocale"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let deadline = Instant::now() + LOCALE_TIMEOUT;
    while child.try_wait().ok()?.is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(POLL);
    }
    let output = child.wait_with_output().ok().filter(|output| output.status.success())?;
    let read = String::from_utf8_lossy(&output.stdout).into_owned();
    environment_locale(&IndexMap::from([("LANG".to_owned(), text::trim(&read).to_owned())]))
}

fn system_locale() -> Option<String> {
    static READ: OnceLock<Option<String>> = OnceLock::new();
    environment_locale(&process_env()).or_else(|| READ.get_or_init(defaults_locale).clone())
}

pub fn vault_directory(settings: &IntegrationSettings) -> String {
    let direct = text::trim(&settings.vault_path);
    if !direct.is_empty() {
        return resolve(&[&expand_tilde(direct)]);
    }
    let repo = text::trim(&settings.soguem_repo_path);
    if repo.is_empty() { String::new() } else { join(&[&resolve(&[repo]), "llm-wiki"]) }
}

fn wiki_index(settings: &IntegrationSettings, store: &LocalStore) -> Option<Rc<WikiIndex>> {
    let vault_root = vault_directory(settings);
    if vault_root.is_empty() || !is_directory(&vault_root) {
        return None;
    }
    let cache = WikiCacheTarget { connection: store.connection.clone(), schema: None };
    Some(WikiIndex::new(&vault_root, Some(&cache), WikiIndexOptions { locale: system_locale() }))
}

fn assemble_meetings(
    settings: &IntegrationSettings,
    store: Rc<LocalStore>,
    notifier: Rc<AppNotifier>,
    clients: Rc<ClientRegistry>,
    overrides: AssembleOverrides,
) -> NativeMeetingAssembly {
    thread_local! {
        static SUMMARY_SHELL: Rc<SessionShellContext> = Rc::new(SessionShellContext::new());
    }
    let shell = SUMMARY_SHELL.with(Rc::clone);
    let runner = headless_runner(HeadlessRunnerOptions {
        environment: Some(Rc::new(move || {
            let read = shell.environment();
            boxed(async move { Ok(read.await) })
        })),
        resolve_executable: Some(Rc::new(resolve_executable)),
        ..HeadlessRunnerOptions::default()
    });
    assemble_native_meetings(NativeMeetingsInit {
        settings: meeting_settings(settings),
        profile: overrides.meeting_profile.unwrap_or_else(|| soguem_meeting_profile(None)),
        store: LocalMeetingStore::new(store),
        notifier: Rc::new(MeetingNotices(notifier)),
        summary_runner: Some(Rc::new(EngineSummaryRunner::new(runner))),
        audio_helper: overrides.audio_helper,
        clients: Some(clients),
    })
}

fn calendar_part(settings: &IntegrationSettings) -> CalendarPart {
    CalendarPart {
        calendar_feed: CalendarFeedService::create(&settings.calendar_ics_url, CalendarFeedKind::Events, None),
        holiday_feed: CalendarFeedService::create(&settings.holiday_ics_url, CalendarFeedKind::Holidays, None),
    }
}

pub fn assemble(input: AssembleInput) -> Result<BaseServices> {
    assemble_with(input, AssembleOverrides::default())
}

pub fn assemble_with(input: AssembleInput, overrides: AssembleOverrides) -> Result<BaseServices> {
    let AssembleInput { settings, store, notifier, modules, clients } = input;
    let uses_vault = modules.contains("wiki");
    let wiki = if uses_vault { wiki_index(&settings, &store) } else { None };
    let mut parts = Parts::new();
    let mut meeting_notices = Vec::new();
    if modules.contains("meetings") {
        let meeting = assemble_meetings(&settings, store, notifier, clients, overrides);
        parts = parts.with(Rc::new(meeting.services));
        meeting_notices = meeting.notices;
    }
    if modules.contains("calendar") {
        parts = parts.with(Rc::new(calendar_part(&settings)));
    }
    Ok(BaseServices { vault_notice: (uses_vault && wiki.is_none()).then(vault_missing_notice), wiki, packs_root: server_packs_root(), meeting_notices, parts })
}

fn checkout_candidates() -> Vec<String> {
    let mut candidates = Vec::new();
    if let Ok(program) = std::env::current_exe()
        && let Ok(root) = read_text(&join(&[&dirname(&program.to_string_lossy()), "..", "repo-root"]))
    {
        candidates.push(text::trim(&root).to_owned());
    }
    if running_runtime().is_none() {
        candidates.push(resolve(&[concat!(env!("CARGO_MANIFEST_DIR"), "/../../..")]));
    }
    candidates
}

pub fn default_settings() -> IntegrationSettings {
    default_settings_for(&homedir(), &checkout_candidates())
}

pub fn default_settings_for(home: &str, checkouts: &[String]) -> IntegrationSettings {
    let checkout = checkouts.iter().find(|path| !path.is_empty() && exists(&join(&[path, "server", "packs"])));
    let installed =
        |name: &str| [format!("{home}/.local/bin/{name}"), format!("/opt/homebrew/bin/{name}")].into_iter().find(|candidate| is_executable_file(candidate));
    let mut settings = IntegrationSettings { soguem_repo_path: checkout.cloned().unwrap_or_default(), ..IntegrationSettings::default() };
    if let Some(claude) = installed("claude") {
        settings.claude_executable = claude;
    }
    if let Some(agy) = installed("agy") {
        settings.agy_executable = agy;
    }
    settings
}
