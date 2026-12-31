use std::cell::RefCell;
use std::fs;
use std::rc::Rc;
use std::sync::Once;

use agent_drivers::testing::{FakeAgent, FakeAgentInit};
use agent_drivers::{AgentConnection, AgentKind, AgentSessionSpec, AppToolServer, McpHttpEndpoints, SessionClaims};
use feature_genui::{GENUI_PACK, GenuiExtension, GenuiExtensionInit, genui_mcp_server, install};
use indexmap::IndexMap;
use jskit::rt::{self, LocalFuture, run};
use server_data::{LocalStore, ProcessResult, ProcessRunOptions, ProcessRunning};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices};
use server_session::{
    CreateSession, SessionContribution, SessionEngine, SessionEngineOptions, SessionExtension, SessionExtensionContext, SessionLaunch, SessionShellContext,
    ShellPlan, merge_contributions,
};
use shared_base::{Locale, SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_session::{TerminalLaunchTarget, TerminalLaunchTargetKind};
use tempfile::TempDir;

fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(Locale::Ko);
    });
}

fn dirs(paths: &[&str]) -> SessionContribution {
    SessionContribution { plugin_dirs: paths.iter().map(|path| (*path).to_owned()).collect(), ..SessionContribution::default() }
}

fn contributed(plugin_directory: Option<&str>) -> SessionContribution {
    let init = GenuiExtensionInit { plugin_directory: plugin_directory.map(str::to_owned) };
    GenuiExtension::new(init).contribute(&SessionExtensionContext::default())
}

#[test]
fn mcp_서버_이름이_겹치면_던진다() {
    korean();
    let one = || SessionContribution { mcp_servers: IndexMap::from([("genui".to_owned(), genui_mcp_server())]), ..SessionContribution::default() };
    let error = merge_contributions([one(), one()]).err().unwrap();
    assert!(error.message().contains("이미 실린 MCP 서버"), "{}", error.message());
}

#[test]
fn 플러그인_폴더는_뒤에_잇고_같은_폴더는_한_번만() {
    let merged = merge_contributions([dirs(&["/packs/core"]), dirs(&["/packs/soguem-genui", "/packs/core"]), dirs(&["/packs/soguem-genui"])]).unwrap();
    assert_eq!(merged.plugin_dirs, ["/packs/core", "/packs/soguem-genui"]);
}

#[test]
fn 받은_몫을_건드리지_않는다() {
    let contribution = SessionContribution { auto_allow: vec!["mcp__genui__render_table".to_owned()], ..dirs(&["/packs/core"]) };
    let other = SessionContribution { auto_allow: vec!["mcp__genui__generateSandboxedUi".to_owned()], ..dirs(&["/packs/x"]) };
    merge_contributions([contribution.clone(), other]).unwrap();
    assert_eq!(contribution.plugin_dirs, ["/packs/core"]);
    assert_eq!(contribution.auto_allow, ["mcp__genui__render_table"]);
}

#[test]
fn 도구는_늘_싣고_묻지_않으며_팩은_있을_때만_싣는다_관문은_얹지_않는다() {
    let bare = contributed(None);
    assert_eq!(bare.mcp_servers.keys().collect::<Vec<_>>(), ["genui"]);
    assert_eq!(bare.auto_allow, ["mcp__genui__generateSandboxedUi", "mcp__genui__render_table", "mcp__genui__get_trip_stop_images"]);
    assert!(bare.gates.is_empty());
    assert!(bare.plugin_dirs.is_empty());

    let full = contributed(Some("/repo/packs/soguem-genui"));
    assert!(full.gates.is_empty());
    assert_eq!(full.plugin_dirs, ["/repo/packs/soguem-genui"]);
}

#[test]
fn 세션마다_서버를_새로_만든다() {
    let extension = GenuiExtension::new(GenuiExtensionInit::default());
    let server = || -> AppToolServer { extension.contribute(&SessionExtensionContext::default()).mcp_servers.swap_remove("genui").unwrap() };
    assert!(!Rc::ptr_eq(&server().tools[0].call, &server().tools[0].call));
}

struct NoRepository;

impl ProcessRunning for NoRepository {
    fn run(&self, _executable: &str, _args: &[&str], _options: ProcessRunOptions) -> LocalFuture<jskit::Result<ProcessResult>> {
        rt::ready(Ok(ProcessResult { exit_code: 128, stdout: String::new(), stderr: "not a git repository".to_owned(), stdout_bytes: None }))
    }
}

struct World {
    _folder: TempDir,
    root: String,
    host: Rc<AppHost>,
    engine: Rc<SessionEngine>,
    module: Rc<dyn AppModule>,
    specs: Rc<RefCell<Vec<AgentSessionSpec>>>,
}

async fn world(with_pack: bool) -> World {
    korean();
    let folder = tempfile::Builder::new().prefix("soguem-genui-module-").tempdir().unwrap();
    let root = fs::canonicalize(folder.path()).unwrap().to_str().unwrap().to_owned();
    let (home, packs_root) = (format!("{root}/home"), format!("{root}/packs"));
    for made in [&home, &packs_root, &format!("{root}/work")] {
        fs::create_dir_all(made).unwrap();
    }
    if with_pack {
        fs::create_dir(format!("{packs_root}/{GENUI_PACK}")).unwrap();
    }
    let init = AppHostInit::new(FakeServer::new(), LocalStore::temporary().unwrap(), move |_| {
        Ok(BaseServices { packs_root: packs_root.clone(), ..BaseServices::default() })
    });
    let host = AppHost::new(AppHostInit { home: Some(home.clone()), data_directory: Some(format!("{root}/data")), ..init }).unwrap();
    let specs: Rc<RefCell<Vec<AgentSessionSpec>>> = Rc::default();
    let (seen, shell_home) = (specs.clone(), home.clone());
    let options = SessionEngineOptions {
        make_connection: Some(Rc::new(move |spec, open| {
            seen.borrow_mut().push(spec.clone());
            FakeAgent::new(FakeAgentInit { spec: Some(spec.clone()), open: Some(open.clone()), ..FakeAgentInit::default() }) as Rc<dyn AgentConnection>
        })),
        shell: Some(Rc::new(SessionShellContext::with(
            Rc::new(|_, _, _, _| rt::ready(None)),
            move || ShellPlan { shell: "/bin/zsh".to_owned(), environment: [("HOME".to_owned(), shell_home.clone())].into() },
            &home,
        ))),
        home: Some(home),
        claims: Some(SessionClaims::new(|_| Ok(false))),
        runner: Some(Rc::new(NoRepository)),
        agy_workspace: Some(format!("{root}/agy")),
        browser_shim_root: Some(format!("{root}/browser")),
        resolve_executable: Some(Rc::new(|_, _| None)),
        ..SessionEngineOptions::default()
    };
    let engine = server_session::install(&host, options).unwrap();
    let module = install(&engine);
    host.r#use(engine.clone()).unwrap();
    host.r#use(module.clone()).unwrap();
    host.bootstrap().wait().await;
    McpHttpEndpoints::shared().configure(|| Some("http://127.0.0.1:47600".to_owned()));
    World { _folder: folder, root, host, engine, module, specs }
}

impl World {
    async fn opened(&self) -> AgentSessionSpec {
        let target = TerminalLaunchTarget {
            kind: TerminalLaunchTargetKind::Repo,
            label: "work".to_owned(),
            directory: format!("{}/work", self.root),
            worktree_of: None,
        };
        self.engine.create_session(CreateSession::new(target, SessionLaunch::new(AgentKind::Claude))).await.unwrap();
        self.specs.borrow().last().unwrap().clone()
    }
}

fn serves(spec: &AgentSessionSpec) -> bool {
    spec.mcp_servers.iter().any(|server| server.name == "genui")
}

#[test]
fn 조립이_끝나면_모든_세션에_도구와_팩을_싣고_꺼질_때_뗀다() {
    run(async {
        let world = world(true).await;
        assert_eq!(world.module.name(), "genui");
        let spec = world.opened().await;
        assert!(serves(&spec));
        assert_eq!(spec.packs, [format!("{}/packs/{GENUI_PACK}", world.root)]);

        world.module.clone().shutdown().await.unwrap();
        let bare = world.opened().await;
        assert!(!serves(&bare));
        assert!(bare.packs.is_empty());
        world.host.shutdown().await;
    });
}

#[test]
fn 팩_폴더가_없으면_도구만_싣는다() {
    run(async {
        let world = world(false).await;
        let spec = world.opened().await;
        assert!(serves(&spec));
        assert!(spec.packs.is_empty());
        world.host.shutdown().await;
    });
}
