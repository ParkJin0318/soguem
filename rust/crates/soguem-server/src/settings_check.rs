use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};

use feature_browser::{browser_binary, browser_chrome, browser_setup_note};
use feature_desktop::{DesktopSetup, desktop_access_allowed, desktop_binary, desktop_setup_notes, permission_holder};
use feature_devices::{android_sdk, has_xcode_simulator};
use feature_genui::GENUI_PACK;
use feature_meetings::{MeetingEnvironment, diarization_setup, meeting_setup_notes, transcription_setup};
use indexmap::IndexSet;
use server_data::sys::{basename, dirname, exists, is_directory, is_file, join, resolve};
use server_data::{WIKI_TOOLS_SETUP_NOTE, expand_tilde, native_helper_path, support_directory, user_tool_path, wiki_tools_prepared};
use server_engine::{agent_executable_setting, executable_setting_key, which_executable};
use server_knowledge::{knowledge_problem, knowledge_setup_note};
use server_session::packs::{ENGINE_PACKS, server_packs_root};
use shared_base::{BuiltinModuleID, ModuleID, resolve_modules, t, tc};
use shared_protocol::{
    IntegrationSettings, SettingsCheckItem, SettingsSetupID, SettingsSetupJob, SettingsSetupJobState, SettingsSetupOffer, SettingsSetupOfferState,
    summary_model_ref,
};
use shared_session::AgentKind;

use crate::assembly::{soguem_meeting_profile, vault_directory};

type Found = Rc<dyn Fn() -> Option<String>>;
type Holds = Rc<dyn Fn() -> bool>;
type HoldsFor = Rc<dyn Fn(&str) -> bool>;

#[derive(Clone)]
pub struct SettingsCheckSeams {
    pub which: Rc<dyn Fn(&str) -> Option<String>>,
    pub is_directory: HoldsFor,
    pub is_file: HoldsFor,
    pub audio_helper: Found,
    pub audio_helper_build_command: Found,
    pub transcription_ready: Holds,
    pub diarization_ready: Holds,
    pub screen_capture_allowed: HoldsFor,
    pub android_sdk: Found,
    pub xcode_simulator: Holds,
    pub knowledge_problem: Found,
    pub wiki_tools_ready: Holds,
    pub packs_root: Rc<dyn Fn() -> String>,
    pub desktop_binary: Found,
    pub desktop_access_allowed: HoldsFor,
    pub browser_binary: Found,
    pub browser_chrome: Found,
}

const AUDIO_HELPER_PACKAGE: &str = "meeting-audio";
const SCREEN_ACCESS_TIMEOUT: Duration = Duration::from_millis(2000);
const SCREEN_ACCESS_POLL: Duration = Duration::from_millis(10);

pub fn audio_helper_build_command(program: Option<&str>) -> Option<String> {
    let workspace = resolve(&[env!("CARGO_MANIFEST_DIR"), "..", ".."]);
    if !exists(&join(&[&workspace, "crates", AUDIO_HELPER_PACKAGE, "Cargo.toml"])) {
        return None;
    }
    let profile = match basename(&dirname(program?)).as_str() {
        "debug" => "",
        "release" => " --release",
        _ => return None,
    };
    let manifest = join(&[&workspace, "Cargo.toml"]);
    let manifest = if manifest.contains(jskit::text::is_space) { format!("\"{manifest}\"") } else { manifest };
    Some(format!("cargo build{profile} -p {AUDIO_HELPER_PACKAGE} --manifest-path {manifest}"))
}

fn screen_capture_allowed(helper: &str) -> bool {
    let spawned = Command::new(helper).arg("screen-access").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let Ok(mut child) = spawned else { return false };
    let started = Instant::now();
    while started.elapsed() < SCREEN_ACCESS_TIMEOUT {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => std::thread::sleep(SCREEN_ACCESS_POLL),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

impl Default for SettingsCheckSeams {
    fn default() -> Self {
        Self {
            which: Rc::new(|name| which_executable(name, &user_tool_path(None))),
            is_directory: Rc::new(is_directory),
            is_file: Rc::new(is_file),
            audio_helper: Rc::new(native_helper_path),
            audio_helper_build_command: Rc::new(|| {
                let program = std::env::current_exe().ok();
                audio_helper_build_command(program.as_deref().and_then(|program| program.to_str()))
            }),
            transcription_ready: Rc::new(|| transcription_setup(&soguem_meeting_profile(None).paths.support_directory).is_ready),
            diarization_ready: Rc::new(|| diarization_setup(&soguem_meeting_profile(None).paths.diarization).is_ready),
            screen_capture_allowed: Rc::new(screen_capture_allowed),
            android_sdk: Rc::new(android_sdk),
            xcode_simulator: Rc::new(has_xcode_simulator),
            knowledge_problem: Rc::new(knowledge_problem),
            wiki_tools_ready: Rc::new(|| wiki_tools_prepared(None).unwrap_or(false)),
            packs_root: Rc::new(server_packs_root),
            desktop_binary: Rc::new(|| desktop_binary(&support_directory())),
            desktop_access_allowed: Rc::new(|binary| desktop_access_allowed(binary, &support_directory())),
            browser_binary: Rc::new(|| browser_binary(&support_directory())),
            browser_chrome: Rc::new(|| browser_chrome(&support_directory())),
        }
    }
}

pub const AUTO_SETUP_IDS: [SettingsSetupID; 4] =
    [SettingsSetupID::Knowledge, SettingsSetupID::Diarization, SettingsSetupID::Transcription, SettingsSetupID::WikiTools];

fn auto_note() -> String {
    t!("If it's missing, the app installs it on its own at launch.")
}

fn setup_note(id: SettingsSetupID) -> String {
    let note = match id {
        SettingsSetupID::Knowledge => knowledge_setup_note(),
        SettingsSetupID::WikiTools => WIKI_TOOLS_SETUP_NOTE.to_owned(),
        SettingsSetupID::Desktop => desktop_setup_notes(DesktopSetup::Desktop),
        SettingsSetupID::DesktopAccess => desktop_setup_notes(DesktopSetup::DesktopAccess),
        SettingsSetupID::Browser => browser_setup_note(),
        SettingsSetupID::Transcription => meeting_setup_notes(MeetingEnvironment::Transcription),
        SettingsSetupID::Diarization => meeting_setup_notes(MeetingEnvironment::Diarization),
        SettingsSetupID::ScreenCapture => meeting_setup_notes(MeetingEnvironment::ScreenCapture),
    };
    if AUTO_SETUP_IDS.contains(&id) { format!("{note} {}", auto_note()) } else { note }
}

struct Enabled(IndexSet<ModuleID>);

impl Enabled {
    fn of(settings: &IntegrationSettings) -> Self {
        Self(resolve_modules(&settings.modules).into_iter().collect())
    }

    fn has(&self, id: BuiltinModuleID) -> bool {
        self.0.contains(id.as_str())
    }

    fn any(&self, ids: &[BuiltinModuleID]) -> Vec<ModuleID> {
        ids.iter().filter(|id| self.has(**id)).map(ToString::to_string).collect()
    }
}

pub fn missing_model_setups(settings: &IntegrationSettings, seams: &SettingsCheckSeams) -> Vec<SettingsSetupID> {
    let enabled = Enabled::of(settings);
    let meetings = enabled.has(BuiltinModuleID::Meetings);
    let wiki = enabled.has(BuiltinModuleID::Wiki);
    let missing = |id: &SettingsSetupID| match id {
        SettingsSetupID::Knowledge => (wiki || meetings) && (seams.knowledge_problem)().is_some(),
        SettingsSetupID::Diarization => meetings && !(seams.diarization_ready)(),
        SettingsSetupID::Transcription => meetings && !(seams.transcription_ready)(),
        SettingsSetupID::WikiTools => wiki && !(seams.wiki_tools_ready)(),
        _ => false,
    };
    AUTO_SETUP_IDS.into_iter().filter(missing).collect()
}

#[derive(Default)]
struct Problem {
    detail: String,
    setup: Option<SettingsSetupID>,
    command: Option<String>,
}

impl Problem {
    fn told(detail: String) -> Self {
        Self { detail, ..Self::default() }
    }

    fn installs(detail: String, setup: SettingsSetupID) -> Self {
        Self { detail, setup: Some(setup), command: None }
    }

    fn runs(detail: String, command: impl Into<String>) -> Self {
        Self { detail, setup: None, command: Some(command.into()) }
    }
}

struct Report<'a> {
    jobs: &'a [SettingsSetupJob],
    items: Vec<SettingsCheckItem>,
}

impl Report<'_> {
    fn add(&mut self, modules: Vec<ModuleID>, label: impl Into<String>, problem: Option<Problem>, found: impl Into<String>) {
        self.add_field(modules, label, problem, found, None);
    }

    fn add_field(&mut self, modules: Vec<ModuleID>, label: impl Into<String>, problem: Option<Problem>, found: impl Into<String>, field: Option<&str>) {
        if modules.is_empty() {
            return;
        }
        let (label, field) = (label.into(), field.map(str::to_owned));
        let Some(Problem { detail, setup, command }) = problem else {
            self.items.push(SettingsCheckItem { modules, label, ok: true, detail: found.into(), setup: None, command: None, field });
            return;
        };
        let job = self.jobs.iter().find(|job| Some(job.id) == setup && job.state != SettingsSetupJobState::Done);
        let state = job.map(|job| match job.state {
            SettingsSetupJobState::Failed => SettingsSetupOfferState::Failed,
            _ => SettingsSetupOfferState::Running,
        });
        self.items.push(SettingsCheckItem {
            modules,
            label,
            ok: false,
            detail: job.map_or(detail, |job| job.detail.clone()),
            setup: setup.map(|id| SettingsSetupOffer { id, note: setup_note(id), state }),
            command,
            field,
        });
    }
}

fn found_executable(written: &str, name: &str, seams: &SettingsCheckSeams) -> Option<String> {
    if written.starts_with('/') || written.starts_with('~') {
        return Some(resolve(&[&expand_tilde(written)])).filter(|path| (seams.is_file)(path));
    }
    (seams.which)(if written.is_empty() { name } else { written })
}

fn check_agents(report: &mut Report, settings: &IntegrationSettings, enabled: &Enabled, seams: &SettingsCheckSeams) {
    let users = || enabled.any(&[BuiltinModuleID::Sessions, BuiltinModuleID::Meetings]);
    let agents: Vec<_> = AgentKind::ALL.iter().map(|kind| (*kind, found_executable(agent_executable_setting(settings, *kind), kind.as_str(), seams))).collect();
    for (kind, path) in &agents {
        if let Some(path) = path {
            report.add_field(users(), t!("{kind} executable", kind = kind.as_str()), None, path.as_str(), Some(executable_setting_key(*kind)));
        }
    }
    let none = agents.iter().all(|(_, path)| path.is_none());
    if none {
        let problem = Problem::told(t!("Not found. Install Claude Code or Antigravity (agy), or enter its path."));
        report.add_field(users(), t!("Agent executable"), Some(problem), "", Some(executable_setting_key(agents[0].0)));
    }
    let chosen = summary_model_ref(settings).agent;
    let absent = agents.iter().any(|(kind, path)| *kind == chosen && path.is_none());
    if enabled.has(BuiltinModuleID::Meetings) && absent && !none {
        let detail = t!(
            "Couldn't find the agent for the chosen model ({kind}). Without it, meetings only get a transcript. Choose the summary model again in the meeting settings.",
            kind = chosen.as_str()
        );
        report.add(enabled.any(&[BuiltinModuleID::Meetings]), t!("Meeting summary model"), Some(Problem::told(detail)), "");
    }
}

fn check_meetings(report: &mut Report, enabled: &Enabled, seams: &SettingsCheckSeams) {
    let meetings = || enabled.any(&[BuiltinModuleID::Meetings]);
    let helper = (seams.audio_helper)();
    let absent = || match (seams.audio_helper_build_command)() {
        None => Problem::told(t!("Missing. Reinstall the app.")),
        Some(command) => Problem::runs(t!("Missing. When running from source, you need to build it."), command),
    };
    let problem = helper.is_none().then(absent);
    report.add(meetings(), t!("Recording tool (meeting-audio)"), problem, helper.as_deref().unwrap_or_default());

    let transcription = || Problem::installs(t!("Missing. Without it, only the recording is kept."), SettingsSetupID::Transcription);
    report.add(meetings(), tc!("settings-check", "Transcription"), (!(seams.transcription_ready)()).then(transcription), t!("Installed."));

    let diarization = || Problem::installs(t!("Missing. Without it, speakers aren't separated."), SettingsSetupID::Diarization);
    report.add(meetings(), t!("Speaker diarization"), (!(seams.diarization_ready)()).then(diarization), t!("Installed."));

    if let Some(helper) = helper {
        let denied = || {
            let detail = t!("Not allowed. Without it, calls that aren't on your calendar are saved under the app's name instead of the meeting title.");
            Problem::installs(detail, SettingsSetupID::ScreenCapture)
        };
        report.add(
            meetings(),
            t!("Screen Recording permission"),
            (!(seams.screen_capture_allowed)(&helper)).then(denied),
            t!("Allowed. The meeting window title during a call is used as the meeting name."),
        );
    }
}

fn check_knowledge(report: &mut Report, enabled: &Enabled, seams: &SettingsCheckSeams) {
    let users = enabled.any(&[BuiltinModuleID::Wiki, BuiltinModuleID::Meetings]);
    let problem = if users.is_empty() { None } else { (seams.knowledge_problem)() };
    report.add(
        users,
        t!("Knowledge search models"),
        problem.map(|detail| Problem::installs(detail, SettingsSetupID::Knowledge)),
        t!("Installed. Searches by meaning and reranks results."),
    );
    if enabled.has(BuiltinModuleID::Wiki) {
        let absent = || {
            let detail =
                t!("Missing. Without them, the first extraction or transcription takes a few minutes to download the environment and models (about 3 GB).");
            Problem::installs(detail, SettingsSetupID::WikiTools)
        };
        report.add(
            enabled.any(&[BuiltinModuleID::Wiki]),
            t!("Document extraction and transcription tools"),
            (!(seams.wiki_tools_ready)()).then(absent),
            t!("Installed. Extracts documents with OCR and transcribes audio right away."),
        );
    }
}

fn check_session_packs(report: &mut Report, settings: &IntegrationSettings, enabled: &Enabled, seams: &SettingsCheckSeams, packs: &str) {
    let off = |pack: &str| settings.packs_off.iter().any(|name| name == pack);
    let missing: Vec<&str> = ENGINE_PACKS.iter().copied().filter(|pack| !off(pack) && !(seams.is_directory)(&join(&[packs, pack]))).collect();
    let absent = || {
        Problem::told(t!(
            "{packs} is missing the {missingPacks} {missingPacksCount, plural, one {pack} other {packs}}. Without them, sessions start without those skills (soguem CLI usage and design guidelines).",
            packs = packs,
            missingPacks = missing.join(", "),
            missingPacksCount = missing.len(),
            missingPacks2 = missing.join("·")
        ))
    };
    report.add(enabled.any(&[BuiltinModuleID::Sessions]), t!("soguem skill packs"), (!missing.is_empty()).then(absent), packs);

    if enabled.has(BuiltinModuleID::Genui) && !off(GENUI_PACK) {
        let pack = join(&[packs, GENUI_PACK]);
        let absent = || {
            Problem::told(t!(
                "{genuiPack} doesn't exist. Screens still render without it, but sessions build them without the authoring guidelines.",
                genuiPack = pack.as_str()
            ))
        };
        let problem = (!(seams.is_directory)(&pack)).then(absent);
        report.add(enabled.any(&[BuiltinModuleID::Genui]), t!("Generated UI skill pack"), problem, pack.as_str());
    }
}

fn check_devices(report: &mut Report, enabled: &Enabled, seams: &SettingsCheckSeams) {
    let devices = || enabled.any(&[BuiltinModuleID::Devices]);
    let sdk = (seams.android_sdk)();
    let no_sdk = || Problem::told(t!("Not found. Without it, Android emulators don't start. Install Android Emulator with the SDK Manager in Android Studio."));
    report.add(devices(), t!("Android emulator"), sdk.is_none().then(no_sdk), sdk.as_deref().unwrap_or_default());
    let no_simulator = || Problem::told(t!("Couldn't find Xcode's simctl. Without it, iOS simulators don't start."));
    let simulator = (!(seams.xcode_simulator)()).then(no_simulator);
    report.add(devices(), t!("Xcode simulator"), simulator, tc!("settings-check", "Installed."));
    let baguette = (seams.which)("baguette");
    let no_baguette = || Problem::runs(t!("Missing. Without it, the iOS simulator screen can't be shown."), "brew install baguette");
    report.add(devices(), "baguette", baguette.is_none().then(no_baguette), baguette.as_deref().unwrap_or_default());
}

fn check_desktop(report: &mut Report, enabled: &Enabled, seams: &SettingsCheckSeams) {
    let desktop = || enabled.any(&[BuiltinModuleID::Desktop]);
    let binary = (seams.desktop_binary)();
    let absent = || Problem::installs(t!("Missing. Without it, sessions can't read or operate desktop apps."), SettingsSetupID::Desktop);
    report.add(desktop(), "agent-desktop", binary.is_none().then(absent), binary.as_deref().unwrap_or_default());
    if let Some(binary) = binary {
        let denied = || {
            let detail = t!("{app} isn't allowed. Without it, app screens can't be read.", app = permission_holder(None));
            Problem::installs(detail, SettingsSetupID::DesktopAccess)
        };
        report.add(
            desktop(),
            t!("Accessibility permission"),
            (!(seams.desktop_access_allowed)(&binary)).then(denied),
            t!("Allowed. Reads and operates the screens of attached apps."),
        );
    }
}

fn check_browser(report: &mut Report, enabled: &Enabled, seams: &SettingsCheckSeams) {
    let browser = || enabled.any(&[BuiltinModuleID::Browser]);
    let binary = (seams.browser_binary)();
    let absent =
        || Problem::installs(t!("Missing. Without it, the built-in browser doesn't open and sessions can't check web pages."), SettingsSetupID::Browser);
    report.add(browser(), "agent-browser", binary.is_none().then(absent), binary.as_deref().unwrap_or_default());
    if binary.is_some() {
        let chrome = (seams.browser_chrome)();
        let absent = || Problem::installs(t!("Missing. Without it, the built-in browser doesn't open."), SettingsSetupID::Browser);
        report.add(browser(), "Chrome for Testing", chrome.is_none().then(absent), chrome.as_deref().unwrap_or_default());
    }
}

pub fn check_settings(settings: &IntegrationSettings, seams: &SettingsCheckSeams, jobs: &[SettingsSetupJob]) -> Vec<SettingsCheckItem> {
    let enabled = Enabled::of(settings);
    let mut report = Report { jobs, items: Vec::new() };
    check_agents(&mut report, settings, &enabled, seams);

    let vault = vault_directory(settings);
    let no_vault = || {
        Problem::told(if vault.is_empty() { t!("Enter the vault path.") } else { t!("{vault} doesn't exist. Enter the vault path.", vault = vault.as_str()) })
    };
    let problem = (!(seams.is_directory)(&vault)).then(no_vault);
    report.add_field(enabled.any(&[BuiltinModuleID::Wiki]), t!("vault folder"), problem, vault.as_str(), Some("vaultPath"));

    if enabled.has(BuiltinModuleID::Meetings) {
        check_meetings(&mut report, &enabled, seams);
    }
    check_knowledge(&mut report, &enabled, seams);

    let packs = (seams.packs_root)();
    check_session_packs(&mut report, settings, &enabled, seams, &packs);
    if enabled.has(BuiltinModuleID::Devices) {
        check_devices(&mut report, &enabled, seams);
    }
    if enabled.has(BuiltinModuleID::Desktop) {
        check_desktop(&mut report, &enabled, seams);
    }
    if enabled.has(BuiltinModuleID::Browser) {
        check_browser(&mut report, &enabled, seams);
    }

    let no_packs =
        || Problem::told(t!("{packs} doesn't exist. If this app was built before packs were bundled, update to a new build.", packs = packs.as_str()));
    let problem = (!(seams.is_directory)(&packs)).then(no_packs);
    report.add(enabled.any(&[BuiltinModuleID::Plugins]), t!("Skill pack folder"), problem, packs.as_str());

    let git = if enabled.has(BuiltinModuleID::Git) { (seams.which)("git") } else { None };
    let no_git = || Problem::runs(t!("Missing."), "xcode-select --install");
    report.add(enabled.any(&[BuiltinModuleID::Git]), "git", git.is_none().then(no_git), git.as_deref().unwrap_or_default());

    let no_calendar = || Problem::told(t!("Empty. The Calendar tab shows setup instructions."));
    let problem = jskit::text::trim(&settings.calendar_ics_url).is_empty().then(no_calendar);
    report.add_field(enabled.any(&[BuiltinModuleID::Calendar]), t!("Calendar ICS URL"), problem, t!("Entered."), Some("calendarICSURL"));
    report.items
}
