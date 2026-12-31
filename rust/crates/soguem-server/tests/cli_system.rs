#[path = "../../soguem-tools/tests/support/mod.rs"]
mod cli;
#[path = "support/place.rs"]
mod place;
mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use cli::{EnvPatch, Outcome};
use jskit::rt::ready;
use jskit::{Error, Result, json, value};
use place::{Place, write};
use serde_json::Value;
use server_data::sys::join;
use server_data::{LocalStore, server_label};
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AttachedClient, BaseServices, HelperProcess, gateway_on};
use shared_protocol::{CLI_PROTOCOL, CliCall};
use soguem_server::cli_system::{CliSystemSeams, cli_system_operations};
use soguem_tools::{APP_ENDPOINT_FILE, in_process_transport, set_app_transport};
use support::{matches, run};

struct Window;

impl AttachedClient for Window {
    fn pid(&self) -> i64 {
        1
    }

    fn spawn_helper(&self, _args: &[String]) -> Result<Rc<dyn HelperProcess>> {
        Err(Error::msg("헬퍼를 띄우지 않는다"))
    }
}

type Calls = Rc<RefCell<Vec<(String, Value)>>>;
type Events = Rc<RefCell<Vec<String>>>;

struct Served {
    home: String,
    plist: String,
    calls: Calls,
    events: Events,
    restartable: Rc<Cell<bool>>,
    _host: Rc<AppHost>,
    _env: EnvPatch,
    _at: Place,
}

fn write_endpoint(home: &str, pid: u32) {
    write(&join(&[home, APP_ENDPOINT_FILE]), json::stringify(&value!({ "port": 1, "token": "t", "pid": pid })));
}

fn serve() -> Served {
    let at = Place::new("soguem-cli-system-");
    let (home, launch_agents) = (at.at("home"), at.at("LaunchAgents"));
    std::fs::create_dir_all(&home).unwrap();
    let env = cli::with_env(&[("SOGUEM_CLI_APP_HOME", Some(&home)), ("SOGUEM_HOME", Some(&home))]);
    let plist = join(&[&launch_agents, &format!("{}.plist", server_label(Some(&home)))]);
    write(&plist, "<plist/>");

    let host = AppHost::new(AppHostInit::new(FakeServer::new(), LocalStore::temporary().unwrap(), |_| Ok(BaseServices::default()))).unwrap();
    host.clients.attach(Rc::new(Window));
    host.clients.attach(Rc::new(Window));

    let (events, restartable) = (Events::default(), Rc::new(Cell::new(true)));
    let (seen, stopped, restarted, able) = (events.clone(), events.clone(), events.clone(), restartable.clone());
    let (stop_home, restart_home) = (home.clone(), home.clone());
    let seams = CliSystemSeams {
        loaded: Rc::new(move |domain| {
            seen.borrow_mut().push(format!("loaded {domain}"));
            ready(Ok(true))
        }),
        stop: Rc::new(move || {
            stopped.borrow_mut().push("stop".to_owned());
            std::fs::remove_file(join(&[&stop_home, APP_ENDPOINT_FILE])).unwrap();
        }),
        restart: Rc::new(move |_| {
            restarted.borrow_mut().push("restart".to_owned());
            if able.get() {
                write_endpoint(&restart_home, std::os::unix::process::parent_id());
            }
            able.get()
        }),
        launch_agents,
        uid: 501,
        build: Rc::new(|| Some("abc123def456".to_owned())),
        started_at: "2026-11-10T01:02:03Z".to_owned(),
    };
    cli_system_operations(&gateway_on(&host), &host, seams).unwrap();

    let calls = Calls::default();
    let (own, sent) = (host.clone(), calls.clone());
    set_app_transport(Some(in_process_transport(move |operation: String, args: Value, call: CliCall| {
        sent.borrow_mut().push((operation.clone(), args.clone()));
        let host = own.clone();
        async move { host.call_cli(&operation, Some(args), Some(call)).await }
    })));
    Served { home, plist, calls, events, restartable, _host: host, _env: env, _at: at }
}

impl Drop for Served {
    fn drop(&mut self) {
        set_app_transport(None);
    }
}

impl Served {
    fn running() -> Served {
        let served = serve();
        write_endpoint(&served.home, std::process::id());
        served
    }

    fn without_agent() -> Served {
        let served = serve();
        std::fs::remove_file(&served.plist).unwrap();
        served
    }

    fn label(&self) -> String {
        server_label(Some(&self.home))
    }

    fn operations(&self) -> Vec<String> {
        self.calls.borrow().iter().map(|(operation, _)| operation.clone()).collect()
    }

    fn events(&self) -> Vec<String> {
        self.events.borrow().clone()
    }

    fn dry_run(&self, action: &str) -> Outcome {
        done(format!("dry-run: {action}\n\n{}\n\n실제로 실행하려면 --confirm 을 붙이세요.\n", self.label()))
    }
}

fn done(stdout: String) -> Outcome {
    Outcome { code: 0, stdout, stderr: String::new() }
}

async fn run_cli(argv: &[&str]) -> Outcome {
    cli::run_cli(argv, Default::default()).await
}

mod status {
    use super::*;

    #[test]
    fn 떠_있으면_서버가_제_지금을_답한다_pid_붙은_앱_실행본_시작_시각_키_차례는_예전_그대로이고_cli_가_본_계약_판이_끝에_붙는다() {
        run(async {
            let served = Served::running();
            let (label, home, pid) = (served.label(), served.home.clone(), std::process::id());
            let answered = run_cli(&["server", "status", "--format", "json"]).await;
            assert_eq!(answered.code, 0);
            let expected = value!({
                "label": label, "installed": true, "loaded": true, "home": home, "reachable": true, "pid": pid, "attended": 2,
                "startedAt": "2026-11-10T01:02:03Z", "build": "abc123def456", "protocol": { "server": CLI_PROTOCOL, "cli": CLI_PROTOCOL },
            });
            assert_eq!(answered.stdout, format!("{}\n", serde_json::to_string_pretty(&expected).unwrap()));
            assert_eq!(served.events(), [format!("loaded gui/501/{label}")]);
            let lines = [
                format!("{label}  도는 중 (pid {pid})"),
                format!("데이터 폴더  {home}"),
                "CLI·MCP 접속  됨".to_owned(),
                "붙은 앱  2개".to_owned(),
                "실행본  abc123def456".to_owned(),
                "시작  2026-11-10T01:02:03Z".to_owned(),
                format!("계약 판  {CLI_PROTOCOL} (서버·CLI 같음)"),
                String::new(),
            ];
            assert_eq!(run_cli(&["server", "status"]).await.stdout, lines.join("\n"));
            assert_eq!(served.operations(), ["system.server.status", "system.server.status"]);
        });
    }

    #[test]
    fn 내려가_있으면_깨우지_않고_접속_정보와_에이전트만_보고_알린다_연산을_부르지_않는다() {
        run(async {
            let served = serve();
            let answered = run_cli(&["server", "status", "--format", "json"]).await;
            assert_eq!(answered.code, 0);
            assert_eq!(
                json::parse(&answered.stdout).unwrap(),
                value!({ "label": served.label(), "installed": false, "loaded": false, "home": served.home, "reachable": false })
            );
            let text = run_cli(&["server", "status"]).await.stdout;
            assert!(text.starts_with(&format!("서버가 설치되어 있지 않습니다 ({})\n", served.label())), "{text}");
            assert!(served.operations().is_empty());
        });
    }
}

mod start {
    use super::*;

    #[test]
    fn 에이전트가_없으면_깨우지_않고_설치할_길을_알린다() {
        run(async {
            let served = Served::without_agent();
            let answered = run_cli(&["server", "start"]).await;
            assert_eq!(answered.code, 1);
            assert_eq!(
                answered.stderr,
                "error: 서버가 설치되어 있지 않습니다.\nhint:  앱을 한 번 열거나 soguem 레포의 scripts/install-server.sh 를 실행하세요.\n"
            );
            assert!(served.operations().is_empty());
        });
    }
}

mod stop {
    use super::*;

    #[test]
    fn confirm_이_없으면_서버가_미리보기로_멈추고_내려가지_않는다() {
        run(async {
            let served = Served::running();
            assert_eq!(run_cli(&["server", "stop"]).await, served.dry_run("서버 내리기 — 도는 세션·녹음 정리가 끊긴다"));
            assert!(served.events().is_empty());
            assert_eq!(served.calls.borrow().iter().map(|(_, args)| args.clone()).collect::<Vec<_>>(), [value!({ "confirm": false })]);
        });
    }

    #[test]
    fn confirm_이면_서버가_답한_뒤_스스로_내려가고_cli_는_그_pid_의_접속_정보가_사라질_때까지_기다린다() {
        run(async {
            let served = Served::running();
            assert_eq!(run_cli(&["server", "stop", "--confirm"]).await, done(format!("내렸습니다: {}\n", served.label())));
            assert_eq!(served.events(), ["stop"]);
            assert_eq!(*served.calls.borrow(), [("system.server.stop".to_owned(), value!({ "confirm": true }))]);
        });
    }

    #[test]
    fn 이미_내려가_있으면_내리려고_깨우지_않는다() {
        run(async {
            let served = serve();
            assert_eq!(run_cli(&["server", "stop", "--confirm"]).await, done(format!("이미 내려가 있습니다: {}\n", served.label())));
            assert!(served.operations().is_empty());
        });
    }
}

mod restart {
    use super::*;

    #[test]
    fn confirm_이_없으면_서버가_미리보기로_멈춘다() {
        run(async {
            let served = Served::running();
            let answered = run_cli(&["server", "restart", "--dry-run", "--confirm"]).await;
            assert_eq!(answered, served.dry_run("서버 다시 띄우기 — 도는 세션·녹음 정리가 끊긴다"));
            assert!(served.events().is_empty());
        });
    }

    #[test]
    fn confirm_이면_서버가_75_로_내려가_다시_뜨고_cli_는_다른_pid_의_서버가_선_뒤_그_지금을_보인다() {
        run(async {
            let served = Served::running();
            let answered = run_cli(&["server", "restart", "--confirm", "--format", "json"]).await;
            assert_eq!(answered.code, 0, "{}", answered.stderr);
            assert_eq!(served.events(), ["restart".to_owned(), format!("loaded gui/501/{}", served.label())]);
            assert_eq!(served.operations(), ["system.server.restart", "system.server.status"]);
            matches(json::parse(&answered.stdout).unwrap(), value!({ "label": served.label(), "reachable": true, "attended": 2 }));
        });
    }

    #[test]
    fn 스스로_다시_뜰_길이_없는_서버는_그렇다고_알린다() {
        run(async {
            let served = Served::running();
            served.restartable.set(false);
            let answered = run_cli(&["server", "restart", "--confirm"]).await;
            assert_eq!(answered.code, 1);
            assert!(answered.stderr.starts_with("error: 이 서버는 스스로 다시 뜰 수 없습니다.\n"), "{}", answered.stderr);
            assert_eq!(served.operations(), ["system.server.restart"]);
        });
    }
}
