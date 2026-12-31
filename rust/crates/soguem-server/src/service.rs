use std::fs;
use std::os::fd::AsFd;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::OnceLock;

use indexmap::IndexMap;
use jskit::regex::RegexExt;
use jskit::rt::{self, LocalFuture, boxed};
use jskit::{Result, bail, err, json, re, text, value};
use serde::Serialize;
use server_data::postgres::distribution::{PostgresDistribution, find_postgres, install_postgres, process_env};
use server_data::sys::{
    basename, copy_file, dirname, exists, homedir, join, mkdir_all, read_bytes, read_dir, read_link, read_text, real_path, remove, rename, stat, symlink,
    write_file,
};
use server_data::{ProcessRunOptions, ProcessRunning, ShellProcessRunner, server_cli_path, server_label, server_log_path, server_runtime_directory, succeeded};
use sha2::{Digest, Sha256};
use shared_base::{error_message, shell_quote};
use shared_protocol::{SERVER_APP, SERVER_BUILD_STAMP, parse_build_stamp, server_app_executable};

const LAUNCHCTL: &str = "/bin/launchctl";
const RUNTIME_BIN: &str = "bin";
const CURRENT: &str = "current";
const BUNDLED_PACKS: &str = "packs";
const BUNDLE_INFO: &str = "bundle.json";
const CLIENT_REQUIREMENT: &str = "SOGUEM_CLIENT_REQUIREMENT";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuntimeSource {
    Bundle { resources: String },
    Repo { root: String, server: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceSpec {
    pub label: String,
    pub program: Vec<String>,
    pub environment: IndexMap<String, String>,
    pub home: String,
    pub log: String,
}

#[derive(Clone)]
pub struct ServiceSeams {
    pub runner: Rc<dyn ProcessRunning>,
    pub uid: u32,
    pub launch_agents: String,
    pub find_postgres: Rc<dyn Fn(&str) -> Option<PostgresDistribution>>,
    pub build_postgres: Rc<dyn Fn(&str) -> Result<i32>>,
    pub sleep: Rc<dyn Fn(u64) -> LocalFuture<()>>,
}

impl ServiceSeams {
    pub fn new(runner: Rc<dyn ProcessRunning>, uid: u32, launch_agents: impl Into<String>) -> Self {
        ServiceSeams {
            runner,
            uid,
            launch_agents: launch_agents.into(),
            find_postgres: Rc::new(|home| find_postgres(home, &process_env())),
            build_postgres: Rc::new(run_build_script),
            sleep: Rc::new(|ms| boxed(rt::sleep(ms))),
        }
    }

    pub fn real() -> Self {
        Self::new(Rc::new(ShellProcessRunner), user_id(), launch_agents_directory())
    }
}

pub fn user_id() -> u32 {
    unsafe { libc::getuid() }
}

pub fn launch_agents_directory() -> String {
    join(&[&homedir(), "Library", "LaunchAgents"])
}

fn run_build_script(script: &str) -> Result<i32> {
    let errors = std::io::stderr().as_fd().try_clone_to_owned()?;
    let status = Command::new("/bin/bash").arg(script).stdin(Stdio::null()).stdout(errors).stderr(Stdio::inherit()).status()?;
    Ok(status.code().unwrap_or(1))
}

pub fn runtime_build(stamp_folder: &str, executable: &str) -> Result<String> {
    let stamped = read_text(&join(&[stamp_folder, SERVER_BUILD_STAMP])).ok().and_then(|stamp| parse_build_stamp(&stamp));
    if let Some(build) = stamped {
        return Ok(build);
    }
    let digest = Sha256::digest(read_bytes(executable)?);
    Ok(digest.iter().take(6).map(|byte| format!("{byte:02x}")).collect())
}

pub fn runtime_of(executable: &str) -> Option<String> {
    let root = executable.strip_suffix(&format!("/{}", server_app_executable(&join(&[RUNTIME_BIN, SERVER_APP.bundle]))))?;
    let current = real_path(&join(&[root, CURRENT])).ok()?;
    exists(&join(&[&current, BUNDLE_INFO])).then_some(current)
}

pub fn running_runtime() -> Option<&'static str> {
    static RUNNING: OnceLock<Option<String>> = OnceLock::new();
    RUNNING.get_or_init(|| runtime_of(&std::env::current_exe().ok()?.to_string_lossy())).as_deref()
}

pub fn running_build() -> Option<String> {
    running_runtime().map(basename)
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn plist_text(spec: &ServiceSpec) -> String {
    let program = spec.program.iter().map(|value| format!("\t\t<string>{}</string>", xml(value))).collect::<Vec<_>>().join("\n");
    let mut environment: Vec<_> = spec.environment.iter().collect();
    environment.sort();
    let environment =
        environment.into_iter().map(|(key, value)| format!("\t\t<key>{}</key>\n\t\t<string>{}</string>", xml(key), xml(value))).collect::<Vec<_>>().join("\n");
    let (label, home, log) = (xml(&spec.label), xml(&spec.home), xml(&spec.log));
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>{label}</string>
	<key>ProgramArguments</key>
	<array>
{program}
	</array>
	<key>EnvironmentVariables</key>
	<dict>
{environment}
	</dict>
	<key>WorkingDirectory</key>
	<string>{home}</string>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<dict>
		<key>SuccessfulExit</key>
		<false/>
	</dict>
	<key>ThrottleInterval</key>
	<integer>2</integer>
	<key>ProcessType</key>
	<string>Interactive</string>
	<key>StandardOutPath</key>
	<string>{log}</string>
	<key>StandardErrorPath</key>
	<string>{log}</string>
</dict>
</plist>
"#
    )
}

pub fn plist_environment_value(plist: &str, key: &str) -> Option<String> {
    let after = &plist[plist.find(&format!("<key>{}</key>", xml(key)))?..];
    let found = re!("<string>([^<]*)</string>").group(after, 1)?;
    Some(found.replace("&quot;", "\"").replace("&gt;", ">").replace("&lt;", "<").replace("&amp;", "&"))
}

fn runtime_app(home: &str) -> String {
    join(&[&server_runtime_directory(Some(home)), RUNTIME_BIN, SERVER_APP.bundle])
}

pub fn runtime_executable(home: &str) -> String {
    server_app_executable(&runtime_app(home))
}

fn legacy_runtime_bun(home: &str) -> String {
    join(&[&server_runtime_directory(Some(home)), RUNTIME_BIN, "bun"])
}

fn copy_tree(from: &str, to: &str) -> Result<()> {
    let found = fs::symlink_metadata(from)?;
    if found.is_symlink() {
        return symlink(&read_link(from)?, to);
    }
    if !found.is_dir() {
        return copy_file(from, to);
    }
    mkdir_all(to)?;
    for name in read_dir(from)? {
        copy_tree(&join(&[from, &name]), &join(&[to, &name]))?;
    }
    Ok(fs::set_permissions(to, found.permissions())?)
}

fn copy_into(from: &str, to: &str) -> Result<()> {
    mkdir_all(&dirname(to))?;
    copy_tree(from, to)
}

fn files_in(root: &str) -> Result<Vec<String>> {
    fn walk(root: &str, inside: &str, files: &mut Vec<String>) -> Result<()> {
        for name in read_dir(&join(&[root, inside]))? {
            let path = join(&[inside, &name]);
            let kind = fs::symlink_metadata(join(&[root, &path]))?;
            if kind.is_dir() {
                walk(root, &path, files)?;
            } else if kind.is_file() {
                files.push(path);
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(root, "", &mut files)?;
    Ok(files)
}

fn same_tree(left: &str, right: &str) -> Result<bool> {
    if !exists(right) {
        return Ok(false);
    }
    let files = files_in(left)?;
    if files.len() != files_in(right)?.len() {
        return Ok(false);
    }
    for file in files {
        if !same_content(&join(&[left, &file]), &join(&[right, &file]))? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn same_content(left: &str, right: &str) -> Result<bool> {
    Ok(exists(right) && stat(left)?.len() == stat(right)?.len() && read_bytes(left)? == read_bytes(right)?)
}

fn install_server_app(from: &str, home: &str) -> Result<()> {
    let target = runtime_app(home);
    if same_tree(from, &target)? {
        return Ok(());
    }
    let folder = dirname(&target);
    let staging = format!("{target}.{}", std::process::id());
    remove(&staging)?;
    copy_into(from, &staging)?;
    if exists(&target) {
        rename(&target, &format!("{staging}.old"))?;
    }
    rename(&staging, &target)?;
    for name in read_dir(&folder)? {
        if name.starts_with(&format!("{}.", SERVER_APP.bundle)) {
            remove(&join(&[&folder, &name]))?;
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledRuntime {
    pub build: String,
    pub directory: String,
}

pub fn install_runtime(resources: &str, home: &str) -> Result<InstalledRuntime> {
    let app = join(&[resources, RUNTIME_BIN, SERVER_APP.bundle]);
    let executable = server_app_executable(&app);
    if !exists(&executable) {
        bail!("번들에 서버 앱이 없습니다: {app}");
    }
    let stamp_folder = join(&[resources, "server"]);
    let build = runtime_build(&stamp_folder, &executable)?;
    let root = server_runtime_directory(Some(home));
    let directory = join(&[&root, &build]);
    install_server_app(&app, home)?;
    if !exists(&join(&[&directory, BUNDLE_INFO])) {
        let staging = format!("{directory}.tmp");
        remove(&staging)?;
        mkdir_all(&staging)?;
        let parts = [
            (join(&[resources, RUNTIME_BIN, "meeting-audio"]), join(&[RUNTIME_BIN, "meeting-audio"])),
            (join(&[resources, BUNDLED_CLI]), BUNDLED_CLI.to_owned()),
            (join(&[&stamp_folder, SERVER_BUILD_STAMP]), SERVER_BUILD_STAMP.to_owned()),
            (join(&[resources, BUNDLED_PACKS]), BUNDLED_PACKS.to_owned()),
            (join(&[resources, "meeting", "resources"]), join(&["meeting", "resources"])),
            (join(&[resources, "knowledge", "resources"]), join(&["knowledge", "resources"])),
            (join(&[resources, "pwa"]), "pwa".to_owned()),
            (join(&[resources, "build.json"]), "build.json".to_owned()),
        ];
        for (from, inside) in parts {
            if exists(&from) {
                copy_into(&from, &join(&[&staging, &inside]))?;
            }
        }
        write_file(&join(&[&staging, BUNDLE_INFO]), json::stringify(&value!({ "app": dirname(&dirname(resources)) })))?;
        remove(&directory)?;
        rename(&staging, &directory)?;
    }
    install_postgres(&join(&[resources, "postgres"]), home)?;
    let current = join(&[&root, CURRENT]);
    let previous = read_link(&current).ok();
    if previous.as_ref() != Some(&build) {
        let temporary = format!("{current}.{}", std::process::id());
        remove(&temporary)?;
        symlink(&build, &temporary)?;
        rename(&temporary, &current)?;
    }
    for name in read_dir(&root)? {
        if name != CURRENT && name != RUNTIME_BIN && name != build && Some(&name) != previous.as_ref() {
            remove(&join(&[&root, &name]))?;
        }
    }
    Ok(InstalledRuntime { build, directory })
}

pub const BUNDLED_CLI: &str = "bin/soguem";

pub fn cli_launcher_text(home: &str, source: &RuntimeSource) -> String {
    let mut lines = vec![
        "#!/bin/sh".to_owned(),
        "# soguem CLI — soguem 서버가 제 실행본과 함께 깐다(soguem-server 의 service.rs). 서버를 세울 때마다 다시 쓰니 고쳐 쓰지 않는다.".to_owned(),
        format!("home={}", shell_quote(home)),
        r#"export SOGUEM_CLI_APP_HOME="${SOGUEM_CLI_APP_HOME:-$home}""#.to_owned(),
    ];
    let cli = match source {
        RuntimeSource::Bundle { .. } => join(&[&server_runtime_directory(Some(home)), CURRENT, BUNDLED_CLI]),
        RuntimeSource::Repo { server, .. } => join(&[&dirname(server), "soguem"]),
    };
    lines.push(format!("cli={}", shell_quote(&cli)));
    let (missing, hint) = match source {
        RuntimeSource::Bundle { .. } => ("이 서버 실행본에는 soguem CLI 가 없습니다", "soguem 앱을 다시 설치해 주십시오 — CLI 를 싣기 전에 지은 빌드입니다"),
        RuntimeSource::Repo { .. } => ("soguem CLI 를 아직 짓지 않았습니다", "서버와 함께 cargo build -p soguem-cli 로 지으세요"),
    };
    lines.push(r#"if [ ! -f "$cli" ]; then"#.to_owned());
    lines.push(format!(r#"  echo "error: {missing} ($cli)" >&2"#));
    lines.push(format!(r#"  echo "hint:  {hint}" >&2"#));
    lines.push("  exit 127".to_owned());
    lines.push("fi".to_owned());
    lines.push(r#"exec "$cli" "$@""#.to_owned());
    format!("{}\n", lines.join("\n"))
}

pub fn install_cli_launcher(home: &str, source: &RuntimeSource) -> Result<String> {
    let target = server_cli_path(Some(home));
    let launcher = cli_launcher_text(home, source);
    if exists(&target) && read_text(&target)? == launcher {
        return Ok(target);
    }
    mkdir_all(&dirname(&target))?;
    let staging = format!("{target}.{}", std::process::id());
    write_file(&staging, launcher)?;
    fs::set_permissions(Path::new(&staging), fs::Permissions::from_mode(0o755))?;
    rename(&staging, &target)?;
    Ok(target)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnsureOptions {
    pub home: String,
    pub source: RuntimeSource,
    pub client_requirement: Option<String>,
    pub fresh: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnsureResult {
    pub label: String,
    pub plist: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    pub reloaded: bool,
}

pub fn service_spec(options: &EnsureOptions, requirement: Option<&str>) -> ServiceSpec {
    let home = options.home.as_str();
    let mut environment = IndexMap::from([("SOGUEM_HOME".to_owned(), home.to_owned())]);
    let program = match &options.source {
        RuntimeSource::Bundle { .. } => {
            let current = join(&[&server_runtime_directory(Some(home)), CURRENT]);
            environment.extend(
                [
                    ("MEETING_RESOURCES", join(&[&current, "meeting", "resources"])),
                    ("KNOWLEDGE_RESOURCES", join(&[&current, "knowledge", "resources"])),
                    ("PWA_RESOURCES", join(&[&current, "pwa"])),
                    ("MEETING_AUDIO_HELPER", join(&[&current, RUNTIME_BIN, "meeting-audio"])),
                ]
                .map(|(key, value)| (key.to_owned(), value)),
            );
            runtime_executable(home)
        }
        RuntimeSource::Repo { server, .. } => server.clone(),
    };
    if let Some(requirement) = requirement.filter(|requirement| !requirement.is_empty()) {
        environment.insert(CLIENT_REQUIREMENT.to_owned(), requirement.to_owned());
    }
    ServiceSpec { label: server_label(Some(home)), program: vec![program], environment, home: home.to_owned(), log: server_log_path(Some(home)) }
}

fn within(seconds: f64) -> ProcessRunOptions {
    ProcessRunOptions { timeout: Some(seconds), ..ProcessRunOptions::default() }
}

pub async fn ensure_service(options: &EnsureOptions, seams: &ServiceSeams) -> Result<EnsureResult> {
    let home = options.home.as_str();
    let build = match &options.source {
        RuntimeSource::Bundle { resources } => Some(install_runtime(resources, home)?.build),
        RuntimeSource::Repo { root, .. } => {
            ensure_repo_postgres(root, home, seams)?;
            None
        }
    };
    install_cli_launcher(home, &options.source)?;
    let label = server_label(Some(home));
    let plist = join(&[&seams.launch_agents, &format!("{label}.plist")]);
    let previous = if exists(&plist) { Some(read_text(&plist)?) } else { None };
    let kept = || previous.as_deref().and_then(|text| plist_environment_value(text, CLIENT_REQUIREMENT));
    let requirement = options.client_requirement.clone().or_else(kept);
    let spec = service_spec(options, requirement.as_deref());
    let wanted = plist_text(&spec);
    mkdir_all(&dirname(&spec.log))?;
    mkdir_all(&seams.launch_agents)?;
    let domain = format!("gui/{}", seams.uid);
    let target = format!("{domain}/{label}");
    let loaded = is_loaded(seams, &target).await?;
    let reloaded = previous.as_ref() != Some(&wanted) || !loaded;
    if reloaded {
        write_file(&plist, &wanted)?;
        if loaded {
            bootout_and_wait(seams, &target).await?;
        }
        bootstrap(seams, &domain, &plist).await?;
    } else {
        let args: &[&str] = if options.fresh { &["kickstart", "-k", &target] } else { &["kickstart", &target] };
        seams.runner.run(LAUNCHCTL, args, within(30.0)).await?;
    }
    if matches!(options.source, RuntimeSource::Bundle { .. }) {
        remove(&legacy_runtime_bun(home))?;
    }
    Ok(EnsureResult { label, plist, build, reloaded })
}

const UNLOAD_POLL_MS: u64 = 200;
const UNLOAD_WAIT_MS: u64 = 30_000;
const BOOTSTRAP_ATTEMPTS: u32 = 6;
const BOOTSTRAP_RETRY_MS: u64 = 500;
const BOOTSTRAP_EIO: i64 = 5;

async fn is_loaded(seams: &ServiceSeams, target: &str) -> Result<bool> {
    Ok(succeeded(&seams.runner.run(LAUNCHCTL, &["print", target], within(10.0)).await?))
}

async fn bootout_and_wait(seams: &ServiceSeams, target: &str) -> Result<()> {
    seams.runner.run(LAUNCHCTL, &["bootout", target], within(30.0)).await?;
    for _ in 0..UNLOAD_WAIT_MS / UNLOAD_POLL_MS {
        if !is_loaded(seams, target).await? {
            break;
        }
        (seams.sleep)(UNLOAD_POLL_MS).await;
    }
    Ok(())
}

async fn bootstrap(seams: &ServiceSeams, domain: &str, plist: &str) -> Result<()> {
    let mut attempt = 1;
    loop {
        let result = seams.runner.run(LAUNCHCTL, &["bootstrap", domain, plist], within(30.0)).await?;
        if succeeded(&result) {
            return Ok(());
        }
        if result.exit_code != BOOTSTRAP_EIO || attempt >= BOOTSTRAP_ATTEMPTS {
            let reason = match text::trim(&result.stderr) {
                "" => format!("종료 코드 {}", result.exit_code),
                said => said.to_owned(),
            };
            bail!("서버 에이전트를 싣지 못했습니다: {reason}");
        }
        (seams.sleep)(BOOTSTRAP_RETRY_MS).await;
        attempt += 1;
    }
}

fn ensure_repo_postgres(root: &str, home: &str, seams: &ServiceSeams) -> Result<()> {
    let found = || (seams.find_postgres)(home).is_some();
    if found() {
        return Ok(());
    }
    let script = join(&[root, "scripts", "build-postgres.sh"]);
    let code = (seams.build_postgres)(&script)?;
    if code != 0 || !found() {
        bail!("PostgreSQL 실행본을 짓지 못했습니다({script}, 종료 {code})");
    }
    Ok(())
}

pub async fn remove_service(home: &str, seams: &ServiceSeams) -> Result<()> {
    let label = server_label(Some(home));
    bootout_and_wait(seams, &format!("gui/{}/{label}", seams.uid)).await?;
    remove(&join(&[&seams.launch_agents, &format!("{label}.plist")]))
}

fn ensure_options(args: &[String], home: &str) -> Result<EnsureOptions> {
    let flag = |name: &str| args.iter().position(|arg| arg == name).and_then(|at| args.get(at + 1)).cloned();
    let source = match (flag("--from-bundle"), flag("--from-repo")) {
        (Some(resources), _) => RuntimeSource::Bundle { resources },
        (None, Some(root)) => RuntimeSource::Repo { root, server: std::env::current_exe()?.to_string_lossy().into_owned() },
        (None, None) => return Err(err!("--from-bundle <Resources> 나 --from-repo <레포> 가 필요합니다")),
    };
    Ok(EnsureOptions { home: home.to_owned(), source, client_requirement: flag("--client-requirement"), fresh: args.iter().any(|arg| arg == "--fresh") })
}

pub async fn run_service_command(args: &[String], home: &str, seams: &ServiceSeams) -> i32 {
    let (command, rest) = args.split_first().map_or(("", args), |(command, rest)| (command.as_str(), rest));
    let answer = async {
        match command {
            "ensure" => Ok(json::stringify(&ensure_service(&ensure_options(rest, home)?, seams).await?)),
            "remove" => {
                remove_service(home, seams).await?;
                Ok(json::stringify(&value!({ "removed": server_label(Some(home)) })))
            }
            other => Err(err!("모르는 명령입니다: service {other} — ensure·remove")),
        }
    };
    match answer.await {
        Ok(line) => {
            jskit::console_log!("{line}");
            0
        }
        Err(error) => {
            jskit::console_log!("{}", json::stringify(&value!({ "error": error_message(error) })));
            1
        }
    }
}
