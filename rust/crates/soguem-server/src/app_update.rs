use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use jskit::intl::{DateOptions, Style};
use jskit::regex::RegexExt;
use jskit::rt::{self, Deferred, LocalFuture, Timer, ready};
use jskit::{Error, Result, json, re, text, time};
use serde::{Deserialize, Serialize};
use server_data::sys::{exists, homedir, join, mkdir_all, read_dir, read_text, remove, rename, write_file};
use server_data::{
    NotificationSink, ProcessRunOptions, ProcessRunning, ShellProcessRunner, failure_reason, file_sha256, succeeded, support_directory, updates_directory,
};
use server_host::{AppHost, AppModule, MeetingsSeam, Parts};
use shared_base::{date_formatter, describe_error, split_lines, t};
use shared_protocol::intents::{AppUpdateCheck, AppUpdateRestart};
use shared_protocol::{AppUpdateStateValue, AppUpdateStatus, topics};
use zodlite::{Schema, boolean, number, object, shape, string};

use crate::app_update_apply::{ApplyCommand, ApplyPlan, BACKUP_DUMP_FILE, apply_command, detach};
use crate::service::running_runtime;

pub const APP_UPDATE: &str = "update";
pub const UPDATE_MANIFEST: &str = "soguem-update.json";
pub const UPDATE_CHANNEL: &str = "desktop-latest";

const RELAUNCH_WINDOW_MS: i64 = 60_000;
const FIRST_CHECK_DELAY_MS: u64 = 60_000;
const CHECK_INTERVAL_MS: u64 = 60 * 60_000;
const DOWNLOAD_TIMEOUT_SECONDS: f64 = 15.0 * 60.0;
const VERIFY_TIMEOUT_SECONDS: f64 = 5.0 * 60.0;
const QUERY_TIMEOUT_SECONDS: f64 = 60.0;
const STAGED: &str = "staged";
const UNPACKED: &str = "staged.tmp";
const DOWNLOAD: &str = "download";
const RELEASE_FILE: &str = "release.json";
const DESIGNATED: &str = "designated => ";
pub const TRUSTED_REQUIREMENT: &str = "release-requirement";

fn signer_changes() -> String {
    t!(
        "Its signing identity differs from builds made on this device, so macOS may ask again for microphone, system audio and screen recording permission the first time it opens."
    )
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BuildStamp {
    version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    build: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    committed_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bundle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReleaseManifest {
    version: String,
    build: i64,
    commit: String,
    committed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bundle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    local: Option<bool>,
    tag: String,
    asset: String,
    sha256: String,
    size: i64,
}

fn build_stamp_schema() -> Schema {
    object(shape! {
        "version": string(),
        "build": number().int().optional(),
        "commit": string().optional(),
        "committedAt": string().optional(),
        "bundleId": string().js_regex(r"^[A-Za-z0-9.-]+$").optional(),
        "repo": string().optional(),
        "local": boolean().optional(),
    })
}

fn release_manifest_schema() -> Schema {
    build_stamp_schema().extend(shape! {
        "build": number().int(),
        "commit": string(),
        "committedAt": string(),
        "tag": string(),
        "asset": string(),
        "sha256": string(),
        "size": number().int(),
    })
}

#[derive(Clone)]
pub struct AppUpdateSeams {
    pub runner: Rc<dyn ProcessRunning>,
    pub bundle_path: Option<String>,
    pub directory: String,
    pub data_directory: String,
    pub backup_directory: String,
    pub snapshot: Rc<dyn Fn(&str) -> Result<Option<String>>>,
    pub now: Rc<dyn Fn() -> i64>,
    pub detach: Rc<dyn Fn(&ApplyCommand, &str) -> Result<()>>,
}

impl AppUpdateSeams {
    pub fn real(host: &Rc<AppHost>) -> Self {
        let host = Rc::downgrade(host);
        AppUpdateSeams {
            runner: Rc::new(ShellProcessRunner),
            bundle_path: running_bundle(running_runtime()),
            directory: updates_directory(),
            data_directory: support_directory(),
            backup_directory: join(&[&homedir(), "soguem-backup"]),
            snapshot: Rc::new(move |directory| {
                let Some(host) = host.upgrade() else { return Ok(None) };
                remove(directory)?;
                mkdir_all(directory)?;
                Ok(host.backup(&join(&[directory, BACKUP_DUMP_FILE]))?.then(|| directory.to_owned()))
            }),
            now: Rc::new(time::now_ms),
            detach: Rc::new(detach),
        }
    }
}

pub struct AppUpdateHooks {
    pub changed: Rc<dyn Fn(&AppUpdateStateValue)>,
    pub ready: Rc<dyn Fn(&str)>,
    pub busy: Rc<dyn Fn() -> Option<String>>,
}

pub fn running_bundle(directory: Option<&str>) -> Option<String> {
    let info = json::parse(&read_text(&join(&[directory?, "bundle.json"])).ok()?)?;
    let app = info.get("app")?.as_str()?;
    (app.ends_with(".app") && exists(app)).then(|| app.to_owned())
}

fn resource(bundle: &str, name: &str) -> String {
    join(&[bundle, "Contents", "Resources", name])
}

fn read_stamp(bundle: &str) -> Option<BuildStamp> {
    let raw = json::parse(&read_text(&resource(bundle, "build.json")).ok()?)?;
    build_stamp_schema().decode(&raw).ok()
}

fn has_live_marker(bundle: &str) -> bool {
    exists(&resource(bundle, "live"))
}

fn app_in(directory: &str) -> Option<String> {
    read_dir(directory).ok()?.into_iter().find(|name| name.ends_with(".app"))
}

fn is_newer(release: &ReleaseManifest, current: &BuildStamp) -> bool {
    let since = current.committed_at.as_deref().and_then(time::parse).unwrap_or(0);
    current.commit.as_ref() != Some(&release.commit) && time::parse(&release.committed_at).is_some_and(|at| at > since)
}

fn short(commit: &str) -> &str {
    text::slice(commit, 0, 7)
}

fn build_label(release: &ReleaseManifest) -> String {
    t!("Build {build} ({commit})", build = release.build, commit = short(&release.commit))
}

fn clock(ms: i64) -> String {
    let options = DateOptions { hour: Some(Style::TwoDigit), minute: Some(Style::TwoDigit), hour12: Some(false), ..DateOptions::default() };
    date_formatter(&options, ms)
}

fn unsigned(requirement: &str) -> bool {
    re!(r"\bcdhash\b").test(requirement)
}

fn within_seconds(timeout: f64) -> ProcessRunOptions {
    ProcessRunOptions { timeout: Some(timeout), ..ProcessRunOptions::default() }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Release,
    Local,
}

type Text = Rc<dyn Fn() -> String>;

pub struct AppUpdater {
    hooks: AppUpdateHooks,
    seams: AppUpdateSeams,
    stamp: RefCell<Option<BuildStamp>>,
    mode: Cell<Option<Mode>>,
    requirement: RefCell<Option<String>>,
    live: Cell<bool>,
    status: Cell<AppUpdateStatus>,
    detail: RefCell<Text>,
    staged: RefCell<Option<ReleaseManifest>>,
    announced: RefCell<Option<String>>,
    relaunch_until: Cell<i64>,
    checking: RefCell<Option<Deferred<()>>>,
}

impl AppUpdater {
    pub fn new(hooks: AppUpdateHooks, seams: AppUpdateSeams) -> Rc<Self> {
        Rc::new(AppUpdater {
            hooks,
            seams,
            stamp: RefCell::default(),
            mode: Cell::new(None),
            requirement: RefCell::default(),
            live: Cell::new(false),
            status: Cell::new(AppUpdateStatus::Off),
            detail: RefCell::new(Rc::new(|| t!("Checking whether to receive updates."))),
            staged: RefCell::default(),
            announced: RefCell::default(),
            relaunch_until: Cell::new(0),
            checking: RefCell::default(),
        })
    }

    pub fn value(&self) -> AppUpdateStateValue {
        let (status, detail) = (self.status.get(), self.detail.borrow().clone());
        AppUpdateStateValue {
            current: self.current_label(),
            status,
            detail: detail(),
            can_check: self.receiving() && status != AppUpdateStatus::Checking && status != AppUpdateStatus::Downloading,
            can_restart: self.staged.borrow().is_some(),
        }
    }

    pub fn receiving(&self) -> bool {
        self.mode.get().is_some()
    }

    pub async fn start(&self) {
        let Some(bundle) = self.seams.bundle_path.clone() else {
            return self.set(AppUpdateStatus::Off, || t!("This is a development run, so it doesn't receive updates."));
        };
        self.stamp.replace(read_stamp(&bundle));
        let Some(stamp) = self.stamp.borrow().clone() else {
            return self.set(AppUpdateStatus::Off, || t!("Couldn't read the bundle's build info (build.json), so it doesn't receive updates."));
        };
        if stamp.local == Some(true) {
            if stamp.repo.is_none() || stamp.bundle_id.is_none() {
                return self.set(AppUpdateStatus::Off, || {
                    t!("This build was made on this device and has no release to receive, so it doesn't receive updates. It was built with a changed bundle ID, or from a checkout without the GitHub remote the release branch came from.")
                });
            }
            self.mode.set(Some(Mode::Local));
            self.requirement.replace(self.trusted_requirement());
        } else {
            if stamp.repo.is_none() {
                return self.set(AppUpdateStatus::Off, || {
                    t!("This is an older build made on this device, so it doesn't receive updates. Rebuild and install it from the current code (scripts/install-app.sh) and it receives releases on its own from then on.")
                });
            }
            let requirement = match self.designated(&bundle).await {
                Ok(requirement) => requirement,
                Err(error) => {
                    let reason = describe_error(&error);
                    return self.set(AppUpdateStatus::Off, move || {
                        t!("Couldn't read this bundle's signature, so it doesn't receive updates. {reason}", reason = reason.as_str())
                    });
                }
            };
            if unsigned(&requirement) {
                return self.set(AppUpdateStatus::Off, || {
                    t!("This build has no signing identity, so new builds' signatures can't be verified and it doesn't receive updates. Reinstall a release build.")
                });
            }
            self.mode.set(Some(Mode::Release));
            self.trust(&requirement);
            self.requirement.replace(Some(requirement));
        }
        self.live.set(has_live_marker(&bundle));
        self.restore_staged(&stamp);
        if self.staged.borrow().is_some() {
            self.set_ready();
        } else {
            self.set(AppUpdateStatus::Idle, || t!("Checking for a new build soon."));
        }
    }

    pub fn check(self: &Rc<Self>) -> Deferred<()> {
        if !self.receiving() {
            return Deferred::resolved(());
        }
        let running = self.checking.borrow().clone();
        running.unwrap_or_else(|| {
            let run = Deferred::new();
            self.checking.replace(Some(run.clone()));
            self.set(AppUpdateStatus::Checking, || t!("Checking for a new build."));
            let (updater, settle) = (self.clone(), run.clone());
            rt::spawn(async move {
                let _ = rt::caught(updater.run_check()).await;
                updater.checking.take();
                settle.resolve(());
            });
            run
        })
    }

    pub fn restart(&self) -> Result<()> {
        if self.staged.borrow().is_none() {
            return Err(Error::msg(t!("There's no downloaded build.")));
        }
        if let Some(busy) = (self.hooks.busy)() {
            return Err(Error::msg(busy));
        }
        self.relaunch_until.set((self.seams.now)() + RELAUNCH_WINDOW_MS);
        Ok(())
    }

    pub fn hand_off(&self, client_pid: i64) -> Result<bool> {
        let Some(target) = self.seams.bundle_path.clone().filter(|_| self.staged.borrow().is_some()) else { return Ok(false) };
        let directory = &self.seams.directory;
        let copied = (self.seams.snapshot)(&join(&[directory, "db-snapshot"]))?;
        let command = apply_command(&ApplyPlan {
            shell_pid: client_pid,
            daemon_pid: client_pid,
            directory: directory.clone(),
            target,
            data_directory: copied.unwrap_or_else(|| self.seams.data_directory.clone()),
            backup_directory: self.seams.backup_directory.clone(),
            relaunch: (self.seams.now)() <= self.relaunch_until.get(),
            wait_ticks: None,
        });
        (self.seams.detach)(&command, &join(&[directory, "apply.log"]))?;
        Ok(true)
    }

    async fn run_check(&self) {
        let Some((current, repo)) = self.stamp.borrow().clone().and_then(|stamp| stamp.repo.clone().map(|repo| (stamp, repo))) else { return };
        let release = match self.latest(&repo).await {
            Ok(release) => release,
            Err(reason) => return self.fail_check(reason),
        };
        let staged = self.staged.borrow().as_ref().map(|staged| staged.commit.clone());
        if staged.as_ref() == Some(&release.commit) {
            return self.set_ready();
        }
        if staged.is_some() {
            self.drop_staged();
        }
        if !is_newer(&release, &current) {
            let checked_at = (self.seams.now)();
            return self.set(AppUpdateStatus::Idle, move || t!("Up to date. Checked at {checkedAt}.", checkedAt = clock(checked_at)));
        }

        let coming = release.clone();
        self.set(AppUpdateStatus::Downloading, move || t!("Downloading {release}.", release = build_label(&coming)));
        let refused = self.fetch(&release, &repo, &current).await.unwrap_or_else(|error| Some(describe_error(&error)));
        self.clean(&[DOWNLOAD, UNPACKED]);
        if let Some(reason) = refused {
            return self
                .set(AppUpdateStatus::Failed, move || t!("Didn't download {release}. {reason}", release = build_label(&release), reason = reason.as_str()));
        }
        self.set_ready();
        if self.announced.borrow().as_ref() != Some(&release.commit) {
            self.announced.replace(Some(release.commit.clone()));
            let message = t!("Downloaded a new build (build {build}). It takes effect when you quit the app.", build = release.build);
            (self.hooks.ready)(&self.with_signer_note(message));
        }
    }

    async fn latest(&self, repo: &str) -> std::result::Result<ReleaseManifest, String> {
        let args = ["release", "download", UPDATE_CHANNEL, "--repo", repo, "--pattern", UPDATE_MANIFEST, "--output", "-"];
        let result = self.seams.runner.run("gh", &args, within_seconds(QUERY_TIMEOUT_SECONDS)).await.map_err(|error| describe_error(&error))?;
        if !succeeded(&result) {
            return Err(failure_reason(&result));
        }
        let release = json::parse(&result.stdout).and_then(|raw| release_manifest_schema().decode(&raw).ok());
        release.ok_or_else(|| t!("Couldn't read the release manifest."))
    }

    async fn fetch(&self, release: &ReleaseManifest, repo: &str, current: &BuildStamp) -> Result<Option<String>> {
        let (directory, runner) = (&self.seams.directory, &self.seams.runner);
        let download = join(&[directory, DOWNLOAD]);
        let unpacked = join(&[directory, UNPACKED]);
        self.clean(&[DOWNLOAD, UNPACKED]);
        mkdir_all(&download)?;
        let args = ["release", "download", &release.tag, "--repo", repo, "--pattern", &release.asset, "--dir", &download, "--clobber"];
        let fetched = runner.run("gh", &args, within_seconds(DOWNLOAD_TIMEOUT_SECONDS)).await?;
        if !succeeded(&fetched) {
            return Ok(Some(failure_reason(&fetched)));
        }
        let zip = join(&[&download, &release.asset]);
        if file_sha256(&zip).await? != release.sha256.to_lowercase() {
            return Ok(Some(t!("The downloaded file's checksum doesn't match the manifest.")));
        }
        let verify = || within_seconds(VERIFY_TIMEOUT_SECONDS);
        let unzip = runner.run("ditto", &["-x", "-k", &zip, &unpacked], verify()).await?;
        if !succeeded(&unzip) {
            return Ok(Some(t!("Couldn't unzip it. {unzip}", unzip = failure_reason(&unzip))));
        }
        let Some(name) = app_in(&unpacked) else { return Ok(Some(t!("The downloaded file has no app bundle."))) };
        let app = join(&[&unpacked, &name]);
        runner.run("xattr", &["-dr", "com.apple.quarantine", &app], within_seconds(QUERY_TIMEOUT_SECONDS)).await?;
        let sealed = runner.run("codesign", &["--verify", "--deep", "--strict", &app], verify()).await?;
        if !succeeded(&sealed) {
            return Ok(Some(t!("The signature isn't intact. {sealed}", sealed = failure_reason(&sealed))));
        }
        let trusted = self.requirement.borrow().clone();
        let requirement = match &trusted {
            Some(requirement) => requirement.clone(),
            None => {
                let identifier = format!("=identifier \"{}\"", current.bundle_id.as_deref().unwrap_or("undefined"));
                let id = runner.run("codesign", &["--verify", "-R", &identifier, &app], verify()).await?;
                if !succeeded(&id) {
                    return Ok(Some(t!("The bundle ID differs from this installation.")));
                }
                let requirement = match self.designated(&app).await {
                    Ok(requirement) => requirement,
                    Err(error) => return Ok(Some(t!("Couldn't read the downloaded bundle's signature. {error}", error = describe_error(&error)))),
                };
                if unsigned(&requirement) {
                    return Ok(Some(t!("The build has no signing identity.")));
                }
                requirement
            }
        };
        let same = runner.run("codesign", &["--verify", "-R", &format!("={requirement}"), &app], verify()).await?;
        if !succeeded(&same) {
            return Ok(Some(match self.mode.get() {
                Some(Mode::Local) => t!("The signature differs from the release identity this Mac trusts."),
                _ => t!("The signature differs from this installation."),
            }));
        }
        if read_stamp(&app).and_then(|stamp| stamp.commit).as_ref() != Some(&release.commit) {
            return Ok(Some(t!("The bundle's build info doesn't match the manifest.")));
        }
        if has_live_marker(&app) != self.live.get() {
            return Ok(Some(t!("The live data folder marker differs from this installation.")));
        }

        let staged = join(&[directory, STAGED]);
        remove(&staged)?;
        mkdir_all(&staged)?;
        rename(&app, &join(&[&staged, &name]))?;
        write_file(&join(&[&staged, RELEASE_FILE]), json::stringify(release))?;
        self.staged.replace(Some(release.clone()));
        if trusted.is_none() {
            self.trust(&requirement);
            self.requirement.replace(Some(requirement));
        }
        Ok(None)
    }

    fn restore_staged(&self, current: &BuildStamp) {
        self.clean(&[DOWNLOAD, UNPACKED]);
        let staged = join(&[&self.seams.directory, STAGED]);
        let release: Option<ReleaseManifest> =
            read_text(&join(&[&staged, RELEASE_FILE])).ok().and_then(|raw| json::parse(&raw)).and_then(|raw| release_manifest_schema().decode(&raw).ok());
        match release.filter(|release| app_in(&staged).is_some() && is_newer(release, current)) {
            Some(release) => {
                self.announced.replace(Some(release.commit.clone()));
                self.staged.replace(Some(release));
            }
            None => self.drop_staged(),
        }
    }

    fn drop_staged(&self) {
        self.staged.take();
        self.clean(&[STAGED]);
    }

    async fn designated(&self, bundle: &str) -> Result<String> {
        let result = self.seams.runner.run("codesign", &["-d", "-r-", bundle], within_seconds(QUERY_TIMEOUT_SECONDS)).await?;
        let line = split_lines(&result.stdout, true).into_iter().find_map(|line| line.strip_prefix(DESIGNATED));
        match line.filter(|_| succeeded(&result)) {
            Some(requirement) => Ok(text::trim(requirement).to_owned()),
            None => Err(Error::msg(failure_reason(&result))),
        }
    }

    fn trusted_requirement(&self) -> Option<String> {
        let saved = read_text(&join(&[&self.seams.directory, TRUSTED_REQUIREMENT])).ok()?;
        Some(text::trim(&saved)).filter(|text| !text.is_empty()).map(str::to_owned)
    }

    fn trust(&self, requirement: &str) {
        if self.trusted_requirement().as_deref() == Some(requirement) {
            return;
        }
        let path = join(&[&self.seams.directory, TRUSTED_REQUIREMENT]);
        let _ = mkdir_all(&self.seams.directory).and_then(|()| write_file(&path, format!("{requirement}\n")));
    }

    fn with_signer_note(&self, message: String) -> String {
        if self.mode.get() == Some(Mode::Local) { format!("{message} {}", signer_changes()) } else { message }
    }

    fn clean(&self, names: &[&str]) {
        for name in names {
            if let Err(error) = remove(&join(&[&self.seams.directory, name])) {
                jskit::console_error!("[update] {name} 폴더를 지우지 못했습니다: {error}");
            }
        }
    }

    fn set_ready(&self) {
        let Some(staged) = self.staged.borrow().clone() else { return };
        let local = self.mode.get() == Some(Mode::Local);
        self.set(AppUpdateStatus::Ready, move || {
            let message = t!("{staged} is downloaded. It takes effect when you quit the app.", staged = build_label(&staged));
            if local { format!("{message} {}", signer_changes()) } else { message }
        });
    }

    fn fail_check(&self, reason: String) {
        self.set(AppUpdateStatus::Failed, move || t!("Couldn't check. {reason}", reason = reason.as_str()));
    }

    fn set(&self, status: AppUpdateStatus, detail: impl Fn() -> String + 'static) {
        self.status.set(status);
        self.detail.replace(Rc::new(detail));
        (self.hooks.changed)(&self.value());
    }

    fn current_label(&self) -> String {
        if self.seams.bundle_path.is_none() {
            return t!("Development run");
        }
        let stamp = self.stamp.borrow();
        let Some(stamp) = stamp.as_ref() else { return t!("Unknown build") };
        let mut parts = vec![stamp.version.clone()];
        if let Some(build) = stamp.build {
            parts.push(t!("Build {build}", build = build));
        }
        if let Some(commit) = &stamp.commit {
            parts.push(short(commit).to_owned());
        }
        if stamp.local == Some(true) || stamp.repo.is_none() {
            parts.push(t!("Built on this device"));
        }
        parts.join(" · ")
    }
}

pub struct AppUpdateModule {
    host: Weak<AppHost>,
    updater: Rc<AppUpdater>,
    timers: RefCell<Vec<Timer>>,
    closed: Cell<bool>,
}

impl AppUpdateModule {
    pub fn hand_off(&self, client_pid: i64, relaunch: bool) -> Result<bool> {
        if relaunch {
            let _ = self.updater.restart();
        }
        self.updater.hand_off(client_pid)
    }

    fn watch(&self) {
        if self.closed.get() || !self.updater.receiving() {
            return;
        }
        let (first, every) = (self.updater.clone(), self.updater.clone());
        self.timers.replace(vec![
            rt::set_timeout(FIRST_CHECK_DELAY_MS, move || drop(first.check())),
            rt::set_interval(CHECK_INTERVAL_MS, move || drop(every.check())),
        ]);
    }
}

impl AppModule for AppUpdateModule {
    fn name(&self) -> &str {
        APP_UPDATE
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<AppUpdateModule>(self)
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        if let Some(host) = self.host.upgrade() {
            host.publish_topic::<topics::AppUpdate>(&self.updater.value());
        }
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.closed.set(true);
        for timer in self.timers.take() {
            timer.clear();
        }
        ready(Ok(()))
    }
}

pub fn busy_with_meeting(host: &Rc<AppHost>) -> Option<String> {
    let meetings = host.module::<dyn MeetingsSeam>("meetings")?;
    if meetings.is_recording() {
        return Some(t!("A meeting is recording. Stop the recording, then try again."));
    }
    meetings.is_processing().then(|| t!("A meeting is being transcribed and summarized. Try again when it's done."))
}

pub fn install(host: &Rc<AppHost>, seams: AppUpdateSeams) -> Result<Rc<AppUpdateModule>> {
    let (changed, notice, busy) = (Rc::downgrade(host), Rc::downgrade(host), Rc::downgrade(host));
    let updater = AppUpdater::new(
        AppUpdateHooks {
            changed: Rc::new(move |state| {
                if let Some(host) = changed.upgrade() {
                    host.publish_topic::<topics::AppUpdate>(state);
                }
            }),
            ready: Rc::new(move |message| {
                if let Some(host) = notice.upgrade() {
                    drop(host.notifier.notice(message));
                }
            }),
            busy: Rc::new(move || busy_with_meeting(&busy.upgrade()?)),
        },
        seams,
    );
    let (check, restart) = (updater.clone(), updater.clone());
    host.handle::<AppUpdateCheck>(async move |_| {
        drop(check.check());
        Ok(())
    })?;
    host.handle::<AppUpdateRestart>(async move |_| restart.restart())?;
    let module = Rc::new(AppUpdateModule { host: Rc::downgrade(host), updater: updater.clone(), timers: RefCell::default(), closed: Cell::new(false) });
    let watching = module.clone();
    rt::spawn(async move {
        let _ = rt::caught(updater.start()).await;
        watching.watch();
    });
    Ok(module)
}
