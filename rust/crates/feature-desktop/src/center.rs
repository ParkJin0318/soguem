use std::cell::{Cell, RefCell};
use std::rc::Rc;

use agent_drivers::JsonObject;
use futures::future::join_all;
use indexmap::{IndexMap, IndexSet};
use jskit::intl::Collator;
use jskit::regex::RegexExt;
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Error, Result, Value, bail, json, re, text, time};
use serde_json::json as value;
use server_data::sys;
use shared_base::{error_message, t, to_iso};
use shared_protocol::{
    DESKTOP_STATUS_TOPIC, DesktopActivityTone, DesktopActivityView, DesktopAppChoice, DesktopAppView, DesktopReadiness, DesktopSessionValue,
    DesktopStatusValue, desktop_open_topic, desktop_session_topic, empty_desktop_session,
};

use crate::cli::{DesktopEnvelope, DesktopError, DesktopRunning, DesktopUnavailable, desktop_args};
use crate::permissions::permission_holder;

pub type Announce = Rc<dyn Fn(&str, &Value)>;
pub type ExecutableOf = Rc<dyn Fn(i64) -> LocalFuture<Result<Option<String>>>>;

pub struct DesktopCenterInit {
    pub cli: Rc<dyn DesktopRunning>,
    pub publish: Announce,
    pub emit: Announce,
    pub executable_of: ExecutableOf,
    pub alive: Rc<dyn Fn(i64) -> bool>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

#[derive(Debug)]
pub struct AttachedApp {
    pub key: String,
    pub name: String,
    pids: RefCell<Vec<i64>>,
    development: Cell<bool>,
    running: Cell<bool>,
}

impl AttachedApp {
    fn new(name: &str) -> Rc<Self> {
        Rc::new(Self { key: name.to_lowercase(), name: name.to_owned(), pids: RefCell::default(), development: Cell::new(false), running: Cell::new(true) })
    }

    pub fn pids(&self) -> Vec<i64> {
        self.pids.borrow().clone()
    }

    pub fn development(&self) -> bool {
        self.development.get()
    }

    pub fn running(&self) -> bool {
        self.running.get()
    }

    fn standing(&self) -> (bool, bool, Vec<i64>) {
        (self.running(), self.development(), self.pids())
    }

    fn view(&self) -> DesktopAppView {
        DesktopAppView {
            key: self.key.clone(),
            name: self.name.clone(),
            detail: match (self.running(), self.development()) {
                (false, _) => Some(t!("Not running")),
                (true, true) => Some(t!("Development build")),
                (true, false) => None,
            },
            policy: if self.development() { t!("Actions follow the session's permission mode.") } else { t!("Asks before every action.") },
            running: self.running(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DesktopWindow {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug)]
pub struct AttachOutcome {
    pub app: Rc<AttachedApp>,
    pub launched: bool,
    pub windows: Vec<DesktopWindow>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AttachOptions {
    pub activate: bool,
    pub announce: bool,
}

struct SnapshotNote {
    app: String,
    labels: IndexMap<String, String>,
}

struct SessionState {
    roots: RefCell<Vec<String>>,
    apps: RefCell<IndexMap<String, Rc<AttachedApp>>>,
    opening: RefCell<Option<Deferred<Result<String>>>>,
    snapshots: RefCell<IndexMap<String, SnapshotNote>>,
    activity: RefCell<Vec<DesktopActivityView>>,
    cursor: Cell<bool>,
    seen: Cell<bool>,
}

impl SessionState {
    fn new() -> Rc<Self> {
        Rc::new(Self {
            roots: RefCell::default(),
            apps: RefCell::default(),
            opening: RefCell::default(),
            snapshots: RefCell::default(),
            activity: RefCell::default(),
            cursor: Cell::new(true),
            seen: Cell::new(false),
        })
    }

    fn app(&self, key: &str) -> Option<Rc<AttachedApp>> {
        self.apps.borrow().get(key).cloned()
    }

    fn apps(&self) -> Vec<Rc<AttachedApp>> {
        self.apps.borrow().values().cloned().collect()
    }

    fn opening(&self) -> Option<Deferred<Result<String>>> {
        self.opening.borrow().clone()
    }
}

struct ProcessEntry {
    name: String,
    pid: i64,
    bundle_id: Option<String>,
    presentation: Option<String>,
}

const LAUNCH_TIMEOUT_MS: i64 = 30_000;
const LAUNCH_TIMEOUT: f64 = 45.0;
const SNAPSHOT_LIMIT: usize = 64;
const LABEL_LIMIT: usize = 4000;
const ACTIVITY_LIMIT: usize = 30;
const LABEL_LENGTH: usize = 40;

fn role_name(role: &str) -> String {
    match role {
        "button" => t!("Button"),
        "textfield" | "textarea" => t!("Text field"),
        "checkbox" => t!("Checkbox"),
        "radiobutton" => t!("Radio button"),
        "link" => t!("Link"),
        "menuitem" => t!("Menu item"),
        "menubutton" => t!("Menu button"),
        "popupbutton" => t!("Pop-up button"),
        "combobox" => t!("Combo box"),
        "tab" => t!("Tab"),
        "slider" => t!("Slider"),
        "switch" => t!("Switch"),
        "treeitem" | "listitem" => t!("Item"),
        "row" => t!("Row"),
        "cell" => t!("Cell"),
        "scrollarea" => t!("Scroll area"),
        "statictext" => t!("Text"),
        "image" => t!("Image"),
        "window" => t!("Window"),
        role => role.to_owned(),
    }
}

fn element_label(role: Option<&Value>, name: Option<&Value>) -> String {
    let kind = role.and_then(Value::as_str).filter(|role| !role.is_empty()).map_or_else(|| t!("Element"), role_name);
    let spaced = jskit::regex::js(r"\s+", "").replace_with(name.and_then(Value::as_str).unwrap_or_default(), |_| " ".to_owned());
    let name = text::trim(&spaced);
    if name.is_empty() {
        return kind;
    }
    let shown = if text::len(name) > LABEL_LENGTH { format!("{}…", text::slice(name, 0, LABEL_LENGTH as i64)) } else { name.to_owned() };
    t!("{kind} \"{shown}\"", kind = kind, shown = shown)
}

fn real(path: &str) -> String {
    sys::real_path(path).unwrap_or_else(|_| sys::resolve(&[path]))
}

pub fn is_under_roots(executable: &str, roots: &[String]) -> bool {
    let path = real(executable);
    roots.iter().any(|root| {
        let base = real(root);
        base != "/" && path.starts_with(&if base.ends_with('/') { base } else { format!("{base}/") })
    })
}

fn whole(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    value.as_i64().or_else(|| value.as_f64().map(|number| number as i64))
}

fn written(entry: &JsonObject, name: &str) -> Option<String> {
    entry.get(name)?.as_str().map(str::to_owned)
}

fn process_entry(value: &Value) -> Option<ProcessEntry> {
    let entry = value.as_object()?;
    Some(ProcessEntry {
        name: written(entry, "name")?,
        pid: whole(entry.get("pid"))?,
        bundle_id: written(entry, "bundle_id"),
        presentation: written(entry, "presentation"),
    })
}

fn bundle_name(lowered: &str) -> Option<String> {
    let path = lowered.strip_suffix('/').unwrap_or(lowered);
    let name = sys::basename(path.ends_with(".app").then_some(path)?);
    Some(name.strip_suffix(".app").filter(|name| !name.is_empty()).map_or(name.clone(), str::to_owned))
}

fn matching(query: &str, all: &[ProcessEntry]) -> Vec<(String, i64)> {
    let lowered = query.to_lowercase();
    let named = |wanted: &str| all.iter().find(|entry| entry.name.to_lowercase() == wanted);
    let hit = named(&lowered)
        .or_else(|| all.iter().find(|entry| entry.bundle_id.as_ref().is_some_and(|id| id.to_lowercase() == lowered)))
        .or_else(|| named(&bundle_name(&lowered)?));
    let Some(hit) = hit else { return Vec::new() };
    all.iter().filter(|entry| entry.name == hit.name).map(|entry| (entry.name.clone(), entry.pid)).collect()
}

fn snapshot_of(reference: &str) -> Option<String> {
    re!(r"^@([A-Za-z0-9]+):e[0-9]+$").group(reference, 1)
}

type Add<'a> = dyn FnMut(Option<&Value>, Option<&Value>, Option<&Value>) + 'a;

fn walk(node: Option<&Value>, add: &mut Add) {
    let Some(entry) = node.and_then(Value::as_object) else { return };
    add(entry.get("ref_id"), entry.get("role"), entry.get("name"));
    for child in entry.get("children").and_then(Value::as_array).into_iter().flatten() {
        walk(Some(child), add);
    }
}

pub fn describe_failure(error: &DesktopError) -> String {
    format!("{}: {}", error.code(), error.message())
}

fn command(args: &[&str]) -> Vec<String> {
    desktop_args(args, &Value::Null, &[])
}

fn within_session(id: &str, args: &[String]) -> Vec<String> {
    ["--session".to_owned(), id.to_owned()].into_iter().chain(args.iter().cloned()).collect()
}

async fn end(cli: Rc<dyn DesktopRunning>, state: Rc<SessionState>) {
    let Some(opening) = state.opening() else { return };
    let Ok(id) = opening.wait().await else { return };
    if cli.run(desktop_args(&["session", "end"], &Value::Null, &[&id]), Some(20.0)).await.is_ok() {
        let _ = cli.run(command(&["session", "gc", "--ended"]), Some(30.0)).await;
    }
}

pub struct DesktopCenter {
    init: DesktopCenterInit,
    states: RefCell<IndexMap<String, Rc<SessionState>>>,
    activity_seq: Cell<u64>,
}

impl DesktopCenter {
    pub fn new(init: DesktopCenterInit) -> Rc<Self> {
        Rc::new(Self { init, states: RefCell::default(), activity_seq: Cell::new(0) })
    }

    pub async fn refresh_status(&self) -> DesktopStatusValue {
        let status = self.read_status().await;
        (self.init.publish)(DESKTOP_STATUS_TOPIC, &json::to_value(&status));
        status
    }

    async fn read_status(&self) -> DesktopStatusValue {
        let unready = |state, title: String, detail: String| DesktopStatusValue { state, title: Some(title), detail: Some(detail), version: None };
        let failed = |detail: String| unready(DesktopReadiness::Failed, t!("agent-desktop isn't responding"), detail);
        let envelope = match self.init.cli.run(command(&["status"]), Some(10.0)).await {
            Ok(envelope) => envelope,
            Err(error) if error.is::<DesktopUnavailable>() => {
                return unready(DesktopReadiness::Missing, t!("agent-desktop is missing"), t!("Install it from the setup status in Settings."));
            }
            Err(error) => return failed(error_message(error)),
        };
        if let Some(error) = envelope.error() {
            return failed(error.message());
        }
        let version = envelope.text("version").map(str::to_owned);
        let access = envelope.field("permissions").and_then(|permissions| permissions.get("accessibility")?.get("state")?.as_str());
        if access == Some("granted") {
            return DesktopStatusValue { state: DesktopReadiness::Ready, title: None, detail: None, version };
        }
        let detail = t!("Turn on {app} under Accessibility from the setup status in Settings.", app = permission_holder(None));
        DesktopStatusValue { version, ..unready(DesktopReadiness::Denied, t!("No Accessibility permission"), detail) }
    }

    pub fn track(&self, session_id: &str, roots: &[String]) {
        self.state(session_id).roots.replace(roots.iter().filter(|root| !root.is_empty()).cloned().collect());
    }

    fn state(&self, session_id: &str) -> Rc<SessionState> {
        self.states.borrow_mut().entry(session_id.to_owned()).or_insert_with(SessionState::new).clone()
    }

    fn known(&self, session_id: &str) -> Option<Rc<SessionState>> {
        self.states.borrow().get(session_id).cloned()
    }

    pub fn session(&self, session_id: &str) -> DesktopSessionValue {
        let Some(state) = self.known(session_id) else { return empty_desktop_session() };
        DesktopSessionValue { apps: state.apps().iter().map(|app| app.view()).collect(), activity: state.activity.borrow().clone(), cursor: state.cursor.get() }
    }

    fn publish(&self, session_id: &str) {
        (self.init.publish)(&desktop_session_topic(session_id), &json::to_value(self.session(session_id)));
    }

    pub fn attached(&self, session_id: &str, query: &str) -> Option<Rc<AttachedApp>> {
        self.known(session_id)?.app(&text::trim(query).to_lowercase())
    }

    pub fn scope(&self, session_id: &str, app: Option<&str>) -> Result<Rc<AttachedApp>> {
        let apps = self.known(session_id).map(|state| state.apps()).unwrap_or_default();
        let Some(first) = apps.first() else { bail!("이 세션에 붙인 앱이 없습니다. 먼저 desktop_attach 로 앱을 붙이십시오.") };
        let names = apps.iter().map(|app| app.name.as_str()).collect::<Vec<_>>().join(", ");
        let Some(app) = app.filter(|app| !text::trim(app).is_empty()) else {
            if apps.len() == 1 {
                return Ok(first.clone());
            }
            bail!("붙인 앱이 여럿입니다({names}). app 에 하나를 적으십시오.")
        };
        let Some(found) = self.attached(session_id, app) else {
            bail!("「{app}」 는 이 세션에 붙인 앱이 아닙니다(붙인 앱: {names}). desktop_attach 로 먼저 붙이십시오.")
        };
        Ok(found)
    }

    pub fn ref_owner(&self, session_id: &str, reference: &str) -> Result<Rc<AttachedApp>> {
        let owner = || {
            let state = self.known(session_id)?;
            let app = state.snapshots.borrow().get(&snapshot_of(reference)?)?.app.clone();
            state.app(&app)
        };
        let Some(app) = owner() else {
            bail!("{reference} 는 이 세션이 붙인 앱에서 찍은 snapshot 의 ref 가 아닙니다. desktop_snapshot 을 다시 찍어 그 ref 를 쓰십시오.")
        };
        Ok(app)
    }

    pub fn ref_label(&self, session_id: &str, reference: &str) -> Option<String> {
        self.known(session_id)?.snapshots.borrow().get(&snapshot_of(reference)?)?.labels.get(reference).cloned()
    }

    pub async fn choices(&self, session_id: &str) -> Result<Vec<DesktopAppChoice>> {
        let entries = self.processes().await?;
        let state = self.known(session_id);
        if let Some(state) = &state
            && self.reconcile(state, Some(&entries)).await?
        {
            self.publish(session_id);
        }
        let mut names: IndexMap<String, String> = IndexMap::new();
        for entry in entries.iter().filter(|entry| entry.presentation.as_deref() == Some("foreground")) {
            names.insert(entry.name.to_lowercase(), entry.name.clone());
        }
        let collator = Collator::new(None, true);
        names.sort_by(|_, left, _, right| collator.compare(left, right));
        let attached = |key: &str| state.as_ref().is_some_and(|state| state.app(key).is_some());
        Ok(names.into_iter().map(|(key, name)| DesktopAppChoice { attached: attached(&key), name }).collect())
    }

    pub async fn attach(&self, session_id: &str, query: &str, options: AttachOptions) -> Result<AttachOutcome> {
        let wanted = text::trim(query);
        if wanted.is_empty() {
            bail!("{}", t!("Enter the name of the app to attach."));
        }
        let state = self.state(session_id);
        let name = state.app(&wanted.to_lowercase()).map_or_else(|| wanted.to_owned(), |app| app.name.clone());
        let mut matches = matching(&name, &self.processes().await?);
        let launched = matches.is_empty();
        if launched || options.activate {
            matches = self.launch(wanted, &name, options.activate).await?;
        }
        let Some((name, _)) = matches.first() else {
            bail!("「{wanted}」 앱을 찾지 못했습니다. desktop_list_apps 가 적는 이름이나 번들 ID 를 주십시오.")
        };
        let app = AttachedApp::new(name);
        self.identify(&state, &app, &matches).await;
        let fresh = state.apps.borrow_mut().insert(app.key.clone(), app.clone()).is_none();
        if fresh {
            let label = if launched { t!("Launched and attached app") } else { t!("Attached app") };
            self.log(session_id, &label, Some(&app.name), None);
            if options.announce {
                (self.init.emit)(&desktop_open_topic(session_id), &Value::Null);
            }
        } else {
            self.publish(session_id);
        }
        let _ = self.opened(session_id).wait().await;
        let windows = self.windows(session_id, &app).await.unwrap_or_default();
        Ok(AttachOutcome { app, launched, windows })
    }

    async fn launch(&self, wanted: &str, name: &str, activate: bool) -> Result<Vec<(String, i64)>> {
        let args = desktop_args(&["launch"], &value!({ "activate": activate, "timeout": LAUNCH_TIMEOUT_MS }), &[name]);
        let envelope = self.init.cli.run(args, Some(LAUNCH_TIMEOUT)).await?;
        if let Some(error) = envelope.error() {
            bail!("{}", t!("Couldn't launch {wanted}: {message}", wanted = wanted, message = error.message()));
        }
        let name = envelope.text("app").unwrap_or(wanted);
        let matches = matching(name, &self.processes().await?);
        Ok(match whole(envelope.field("pid")) {
            Some(pid) if matches.is_empty() => vec![(name.to_owned(), pid)],
            _ => matches,
        })
    }

    pub fn detach(&self, session_id: &str, key: Option<&str>) -> Vec<Rc<AttachedApp>> {
        let Some(state) = self.known(session_id) else { return Vec::new() };
        let removed: Vec<_> = match key {
            None => state.apps(),
            Some(key) => state.app(&text::trim(key).to_lowercase()).into_iter().collect(),
        };
        for app in &removed {
            state.apps.borrow_mut().shift_remove(&app.key);
            state.snapshots.borrow_mut().retain(|_, note| note.app != app.key);
            self.log(session_id, &t!("Detached app"), Some(&app.name), None);
        }
        removed
    }

    pub async fn windows(&self, session_id: &str, app: &AttachedApp) -> Result<Vec<DesktopWindow>> {
        let envelope = self.run(session_id, desktop_args(&["list-windows"], &value!({ "app": app.name }), &[]), None).await?;
        let listed = envelope.data().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object);
        Ok(listed.filter_map(|entry| Some(DesktopWindow { id: written(entry, "id")?, title: written(entry, "title").unwrap_or_default() })).collect())
    }

    async fn processes(&self) -> Result<Vec<ProcessEntry>> {
        let envelope = self.init.cli.run(command(&["list-apps"]), Some(20.0)).await?;
        if let Some(error) = envelope.error() {
            bail!("{}", t!("Couldn't read the running apps: {message}", message = error.message()));
        }
        Ok(envelope.field("apps").and_then(Value::as_array).into_iter().flatten().filter_map(process_entry).collect())
    }

    async fn identify(&self, state: &SessionState, app: &AttachedApp, matches: &[(String, i64)]) {
        let paths = join_all(matches.iter().map(|(_, pid)| (self.init.executable_of)(*pid))).await;
        app.pids.replace(matches.iter().map(|(_, pid)| *pid).collect());
        app.running.set(!matches.is_empty());
        let roots = state.roots.borrow();
        let under = |path: &Result<Option<String>>| path.as_ref().is_ok_and(|path| path.as_ref().is_some_and(|path| is_under_roots(path, &roots)));
        app.development.set(!paths.is_empty() && !roots.is_empty() && paths.iter().all(under));
    }

    fn living(&self, app: &AttachedApp) -> bool {
        let pids = app.pids();
        !pids.is_empty() && pids.iter().all(|pid| (self.init.alive)(*pid))
    }

    async fn reconcile(&self, state: &SessionState, entries: Option<&[ProcessEntry]>) -> Result<bool> {
        let stale: Vec<_> = state.apps().into_iter().filter(|app| !app.running() || !self.living(app)).collect();
        if stale.is_empty() {
            return Ok(false);
        }
        let read;
        let all = match entries {
            Some(entries) => entries,
            None => {
                read = self.processes().await?;
                &read
            }
        };
        let mut changed = false;
        for app in stale {
            let before = app.standing();
            self.identify(state, &app, &matching(&app.name, all)).await;
            changed |= before != app.standing();
        }
        Ok(changed)
    }

    pub fn trusted(&self, app: &AttachedApp) -> bool {
        app.development() && self.living(app)
    }

    fn opened(&self, session_id: &str) -> Deferred<Result<String>> {
        let state = self.state(session_id);
        if let Some(opening) = state.opening() {
            return opening;
        }
        let name = format!("soguem-{}", text::slice(session_id, 0, 8));
        let args = desktop_args(&["session", "start"], &value!({ "name": name, "no_trace": true, "cursor": state.cursor.get() }), &[]);
        let started = self.init.cli.run(args, Some(20.0));
        let own = state.clone();
        let opening = rt::start(async move {
            let id = rt::caught(started).await.flatten().and_then(|envelope| match envelope.text("session_id") {
                Some(id) => Ok(id.to_owned()),
                None => {
                    let reason = envelope.error().map_or_else(|| t!("There's no session id."), DesktopError::message);
                    bail!("{}", t!("Couldn't open an agent-desktop session: {reason}", reason = reason))
                }
            });
            if id.is_err() {
                own.opening.take();
            }
            id
        });
        state.opening.replace(Some(opening.clone()));
        opening
    }

    pub fn plain(&self, args: Vec<String>, timeout: Option<f64>) -> LocalFuture<Result<DesktopEnvelope>> {
        self.init.cli.run(args, timeout)
    }

    pub async fn run(&self, session_id: &str, args: Vec<String>, timeout: Option<f64>) -> Result<DesktopEnvelope> {
        let state = self.state(session_id);
        if self.reconcile(&state, None).await.unwrap_or(false) {
            self.publish(session_id);
        }
        let id = self.opened(session_id).wait().await?;
        let envelope = self.init.cli.run(within_session(&id, &args), timeout).await?;
        let ended = envelope.error().and_then(DesktopError::details).is_some_and(|details| details.get("kind").is_some_and(|kind| kind == "session_ended"));
        if !ended {
            return Ok(envelope);
        }
        state.opening.take();
        state.snapshots.borrow_mut().clear();
        let id = self.opened(session_id).wait().await?;
        self.init.cli.run(within_session(&id, &args), timeout).await
    }

    pub fn remember(&self, session_id: &str, app: &AttachedApp, envelope: &DesktopEnvelope) {
        let Some(snapshot) = envelope.text("snapshot_id") else { return };
        let state = self.state(session_id);
        let mut snapshots = state.snapshots.borrow_mut();
        if !snapshots.contains_key(snapshot) {
            snapshots.insert(snapshot.to_owned(), SnapshotNote { app: app.key.clone(), labels: IndexMap::new() });
            while snapshots.len() > SNAPSHOT_LIMIT {
                snapshots.shift_remove_index(0);
            }
        }
        let labels = &mut snapshots[snapshot].labels;
        let mut add = |reference: Option<&Value>, role: Option<&Value>, name: Option<&Value>| {
            let Some(reference) = reference.and_then(Value::as_str) else { return };
            if labels.len() < LABEL_LIMIT || labels.contains_key(reference) {
                labels.insert(reference.to_owned(), element_label(role, name));
            }
        };
        walk(envelope.field("tree"), &mut add);
        for found in envelope.field("matches").and_then(Value::as_array).into_iter().flatten() {
            walk(Some(found), &mut add);
        }
        add(envelope.field("ref"), envelope.field("role"), envelope.field("text"));
    }

    pub fn note_action(&self, session_id: &str, label: &str, app: &str, outcome: std::result::Result<&DesktopEnvelope, &Error>) {
        let failure = match outcome {
            Ok(envelope) => envelope.error().map(describe_failure),
            Err(error) => Some(error_message(error)),
        };
        self.log(session_id, label, Some(app), failure);
    }

    fn log(&self, session_id: &str, label: &str, app: Option<&str>, failure: Option<String>) {
        let state = self.state(session_id);
        self.activity_seq.set(self.activity_seq.get() + 1);
        let entry = DesktopActivityView {
            id: self.activity_seq.get().to_string(),
            at: to_iso(self.init.now.as_ref().map_or_else(time::now_ms, |now| now())),
            label: label.to_owned(),
            app: app.map(str::to_owned),
            tone: if failure.is_none() { DesktopActivityTone::Neutral } else { DesktopActivityTone::Error },
            detail: failure,
        };
        let mut activity = state.activity.borrow_mut();
        activity.insert(0, entry);
        activity.truncate(ACTIVITY_LIMIT);
        drop(activity);
        self.publish(session_id);
    }

    pub async fn set_cursor(&self, session_id: &str, on: bool) -> Result<()> {
        let state = self.state(session_id);
        if state.cursor.replace(on) == on {
            return Ok(());
        }
        self.publish(session_id);
        let Some(opening) = state.opening() else { return Ok(()) };
        let args = within_session(&opening.wait().await?, &command(&["cursor-overlay", if on { "enable" } else { "disable" }]));
        if let Some(error) = self.init.cli.run(args, Some(20.0)).await?.error() {
            bail!("{}", t!("Couldn't change the cursor display: {message}", message = error.message()));
        }
        Ok(())
    }

    pub fn retain(&self, ids: &IndexSet<String>) {
        let states: Vec<_> = self.states.borrow().iter().map(|(id, state)| (id.clone(), state.clone())).collect();
        for (session_id, state) in states {
            if ids.contains(&session_id) {
                state.seen.set(true);
            } else if state.seen.get() {
                self.states.borrow_mut().shift_remove(&session_id);
                rt::spawn(end(self.init.cli.clone(), state));
            }
        }
    }

    pub fn close(&self) -> LocalFuture<()> {
        let states = self.states.take();
        let cli = self.init.cli.clone();
        rt::boxed(async move {
            join_all(states.into_values().map(|state| end(cli.clone(), state))).await;
        })
    }

    pub async fn sweep(&self) -> Result<()> {
        let listed = self.init.cli.run(command(&["session", "list"]), Some(20.0)).await?;
        let openings: Vec<_> = self.states.borrow().values().filter_map(|state| state.opening()).collect();
        let mut open = IndexSet::new();
        for opening in openings {
            open.extend(opening.wait().await.ok());
        }
        for entry in listed.field("sessions").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_object) {
            let Some(id) = entry.get("session_id").and_then(Value::as_str) else { continue };
            if open.contains(id) || !entry.get("ended_at").is_some_and(Value::is_null) {
                continue;
            }
            let _ = self.init.cli.run(desktop_args(&["session", "end"], &Value::Null, &[id]), Some(20.0)).await;
        }
        let _ = self.init.cli.run(command(&["session", "gc", "--ended"]), Some(30.0)).await;
        Ok(())
    }
}
