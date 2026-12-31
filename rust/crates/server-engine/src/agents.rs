use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Once;

use agent_drivers::{
    AgentConnection, AgentKind, AgentSessionSpec, AgentUserScope, Agents, AgentsOptions, AgyAgentOptions, ClaudeAgentOptions, Env, GateCommand, HeadlessRunner,
    HeadlessRunnerInit, LocalAgentOptions, McpHttpEndpoints, agy_isolated_home, agy_workspace, create_agents, set_app_name,
};
use indexmap::IndexMap;
use jskit::Result;
use jskit::rt::LocalFuture;
use serde_json::{Map, Value, json};
use server_data::{SOGUEM_PACKS, is_executable_file, server_cli_path, skills_dir_off, support_directory, sys};
use shared_base::shell_quote;
use shared_protocol::IntegrationSettings;
use soguem_tools::SESSION_GATE_ENV;

pub const APP_NAME: &str = "soguem";

pub type ExecutableResolver = Rc<dyn Fn(&str, Option<&str>) -> Option<String>>;

const CLI_BIN_ENV: &str = "SOGUEM_CLI_BIN";
const CLI_HOME_ENV: &str = "SOGUEM_CLI_APP_HOME";

pub fn claim_app_name() {
    static CLAIMED: Once = Once::new();
    CLAIMED.call_once(|| set_app_name(APP_NAME).expect("app name"));
}

pub fn which_executable(name: &str, path: &str) -> Option<String> {
    if name.starts_with('/') {
        return Some(name.to_owned());
    }
    path.split(':').filter(|folder| !folder.is_empty()).map(|folder| sys::join(&[folder, name])).find(|file| is_executable_file(file))
}

pub fn cli_gate_command(cli: &str) -> GateCommand {
    let cli = cli.to_owned();
    Rc::new(move |agent| format!("{cli} session hook pre-tool-use --agent {agent}"))
}

pub fn gate_command_for(env: &IndexMap<String, String>, resolve: Option<&ExecutableResolver>) -> GateCommand {
    claim_app_name();
    let filled = |value: &String| !value.is_empty();
    let resolved = || match resolve {
        Some(resolve) => resolve(APP_NAME, env.get("PATH").map(String::as_str)),
        None => which_executable(APP_NAME, &sys::env("PATH").unwrap_or_default()),
    };
    let cli = env.get(CLI_BIN_ENV).cloned().filter(filled).or_else(|| resolved().filter(filled)).unwrap_or_else(|| APP_NAME.to_owned());
    cli_gate_command(&shell_quote(&cli))
}

pub const DESKTOP_ONLY_SKILLS: &[&str] = &["anthropic-skills:built-in-browser", "anthropic-skills:chrome-browser", "anthropic-skills:computer-use"];

thread_local! {
    static LOCAL_MODEL_URL: RefCell<Option<Rc<dyn Fn() -> Option<String>>>> = const { RefCell::new(None) };
}

pub fn follow_local_model_url(read: impl Fn() -> Option<String> + 'static) {
    LOCAL_MODEL_URL.set(Some(Rc::new(read)));
}

fn local_model_url() -> Option<String> {
    let read = LOCAL_MODEL_URL.with_borrow(Clone::clone)?;
    read()
}

fn claude_flag_settings() -> Map<String, Value> {
    let skills: Map<String, Value> = DESKTOP_ONLY_SKILLS.iter().map(|name| ((*name).to_owned(), json!("off"))).collect();
    Map::from_iter([("enabledPlugins".to_owned(), json!(skills_dir_off())), ("skillOverrides".to_owned(), Value::Object(skills))])
}

pub fn server_agents(workspace: Option<&str>) -> Rc<Agents> {
    claim_app_name();
    let workspace = workspace.map_or_else(|| agy_workspace(&support_directory()), str::to_owned);
    let data_directory = sys::dirname(&workspace);
    create_agents(AgentsOptions {
        claude: ClaudeAgentOptions { flag_settings: Some(Rc::new(claude_flag_settings)) },
        agy: AgyAgentOptions {
            workspace,
            known_packs: SOGUEM_PACKS.iter().map(|name| (*name).to_owned()).collect(),
            isolated_home: Some(agy_isolated_home(&data_directory)),
        },
        local: Some(LocalAgentOptions { data_directory, endpoint: Some(Rc::new(local_model_url)), ..Default::default() }),
    })
}

pub fn agent_user_scopes(home: &str, agents: Option<&Agents>) -> Vec<AgentUserScope> {
    let scopes = |agents: &Agents| agents.all().iter().flat_map(|definition| definition.places().user_scopes(home)).collect();
    agents.map_or_else(|| scopes(&server_agents(None)), scopes)
}

pub fn executable_setting_key(agent: AgentKind) -> &'static str {
    match agent {
        AgentKind::Claude => "claudeExecutable",
        AgentKind::Agy => "agyExecutable",
        AgentKind::Local => "localExecutable",
    }
}

pub fn executable_setting(settings: &IntegrationSettings, agent: AgentKind) -> &str {
    match agent {
        AgentKind::Claude => &settings.claude_executable,
        AgentKind::Agy => &settings.agy_executable,
        AgentKind::Local => &settings.local_executable,
    }
}

pub fn agent_executable_setting(settings: &IntegrationSettings, agent: AgentKind) -> &str {
    jskit::text::trim(executable_setting(settings, agent))
}

pub fn agent_executables_key(settings: &IntegrationSettings) -> String {
    [AgentKind::Claude, AgentKind::Agy, AgentKind::Local].map(|agent| agent_executable_setting(settings, agent)).join("\n")
}

#[derive(Clone, Default)]
pub struct HeadlessRunnerOptions {
    pub agents: Option<Rc<Agents>>,
    pub environment: Option<Rc<dyn Fn() -> LocalFuture<Result<Env>>>>,
    pub resolve_executable: Option<ExecutableResolver>,
    pub connection: Option<Rc<dyn Fn(&AgentSessionSpec) -> Rc<dyn AgentConnection>>>,
    pub endpoints: Option<Rc<McpHttpEndpoints>>,
}

fn host_environment(run_id: &str, base: &Env) -> Env {
    let mut environment = Env::from_iter([(CLI_HOME_ENV.to_owned(), support_directory())]);
    let cli = server_cli_path(None);
    if base.get(CLI_BIN_ENV).is_none_or(String::is_empty) && sys::exists(&cli) {
        environment.insert(CLI_BIN_ENV.to_owned(), cli);
    }
    environment.insert(SESSION_GATE_ENV.to_owned(), run_id.to_owned());
    environment
}

pub fn headless_runner(init: HeadlessRunnerOptions) -> Rc<HeadlessRunner> {
    claim_app_name();
    let HeadlessRunnerOptions { agents, environment, resolve_executable, connection, endpoints } = init;
    let resolve = resolve_executable.clone();
    HeadlessRunner::new(HeadlessRunnerInit {
        environment,
        host_environment: Some(Rc::new(host_environment)),
        gate_command: Some(Rc::new(move |env: &Env| Some(gate_command_for(env, resolve.as_ref())))),
        default_cwd: Some(support_directory()),
        resolve_executable,
        connection,
        endpoints,
        ..HeadlessRunnerInit::new(agents.unwrap_or_else(|| server_agents(None)))
    })
}
