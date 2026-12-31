#[path = "support/daemon.rs"]
mod daemon;
#[path = "support/home.rs"]
mod home;
#[path = "support/place.rs"]
mod place;
mod support;

use std::process::Stdio;
use std::time::Duration;

use httpkit::{FetchRequest, fetch};
use jskit::rt;
use place::{Place, mode, read, write_executable};
use rusqlite::Connection;
use serde_json::{Value, json};
use server_data::postgres::cluster::postmaster_pid;
use server_data::sys::tmpdir;
use shared_protocol::{INTEGRATION_SETTINGS_ID, IntegrationSettings, control_socket_path};
use soguem_tools::app::client::{call_app_with, read_endpoint};
use soguem_tools::app::protocol::{APP_ENDPOINT_FILE, APP_OPERATIONS, AppEndpoint};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::process::{Child, ChildStdout, Command};

const DAEMON_TEST_TIMEOUT: Duration = Duration::from_secs(30);

struct Home(Place);

impl Home {
    fn new() -> Home {
        Home(Place::new("inv-home-"))
    }

    fn postgres(&self) -> Option<i64> {
        postmaster_pid(&self.0.at("database"))
    }

    fn has(&self, name: &str) -> bool {
        std::fs::exists(self.0.at(name)).unwrap()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        if let Some(pid) = self.postgres() {
            unsafe { libc::kill(pid as i32, libc::SIGQUIT) };
        }
    }
}

struct Daemon {
    child: Child,
    pid: u32,
    stdout: BufReader<ChildStdout>,
}

impl Daemon {
    fn spawn(home: &Home) -> Daemon {
        Daemon::spawn_with(home, &[])
    }

    fn spawn_with(home: &Home, env: &[(&str, &str)]) -> Daemon {
        Daemon::start(Command::new(env!("CARGO_BIN_EXE_soguem-server")), home, env)
    }

    fn start(mut command: Command, home: &Home, env: &[(&str, &str)]) -> Daemon {
        let mut child = command
            .env_remove("SOGUEM_CLIENT_REQUIREMENT")
            .env("SOGUEM_HOME", &home.0.path)
            .env("SOGUEM_CLI_APP_HOME", &home.0.path)
            .env("SOGUEM_CORE_TOKEN", "t")
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let (pid, stdout) = (child.id().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        Daemon { child, pid, stdout }
    }

    async fn ready(&mut self) -> u64 {
        let mut line = String::new();
        if self.stdout.read_line(&mut line).await.unwrap() == 0 {
            let mut errors = String::new();
            self.child.stderr.as_mut().unwrap().read_to_string(&mut errors).await.unwrap();
            panic!("daemon exited before ready: {errors}");
        }
        serde_json::from_str::<Value>(&line).unwrap()["port"].as_u64().unwrap()
    }

    fn terminate(&self) {
        unsafe { libc::kill(self.pid as i32, libc::SIGTERM) };
    }

    async fn exited(&mut self) -> Option<i32> {
        self.child.wait().await.unwrap().code()
    }

    async fn killed(&mut self) {
        self.child.kill().await.unwrap();
    }
}

fn daemon_test(work: impl Future<Output = ()> + 'static) {
    home::own_home();
    support::run(async move { tokio::time::timeout(DAEMON_TEST_TIMEOUT, work).await.expect("30초 안에 끝나지 않았습니다") });
}

async fn status_of(port: u64, token: &str) -> u16 {
    fetch(FetchRequest::get(format!("http://127.0.0.1:{port}/?token={token}"))).await.unwrap().status
}

mod 데몬_수명 {
    use super::*;

    #[test]
    fn 준비되면_포트를_알리고_토큰으로_붙을_수_있다() {
        daemon_test(async {
            let home = Home::new();
            let mut daemon = Daemon::spawn(&home);
            let port = daemon.ready().await;
            assert_eq!(status_of(port, "x").await, 401);
            let client = daemon::Client::try_open(&format!("ws://127.0.0.1:{port}/?token=t"), &[]).await.unwrap();
            client.close();
        });
    }

    #[test]
    fn stdin_이_닫혀도_남고_launchd_아래의_stdin_은_처음부터_닫혀_있다_sigterm_에_내려가며_락을_지운다() {
        daemon_test(async {
            let home = Home::new();
            let mut daemon = Daemon::spawn(&home);
            let port = daemon.ready().await;
            assert!(home.has("daemon.lock"));
            drop(daemon.child.stdin.take());
            rt::sleep(300).await;
            assert_eq!(status_of(port, "x").await, 401);
            assert!(home.postgres().is_some());
            daemon.terminate();
            assert_eq!(daemon.exited().await, Some(0));
            assert!(!home.has("daemon.lock"));
            for _ in 0..100 {
                if home.postgres().is_none() {
                    break;
                }
                rt::sleep(50).await;
            }
            assert_eq!(home.postgres(), None);
        });
    }

    #[test]
    fn 같은_데이터_폴더에_둘째_서버는_뜨지_않고_0_으로_끝난다_launchd_가_다시_띄우지_않는다() {
        daemon_test(async {
            let home = Home::new();
            let mut first = Daemon::spawn(&home);
            first.ready().await;
            let mut second = Daemon::spawn(&home);
            assert_eq!(second.exited().await, Some(0));
        });
    }

    #[test]
    fn 강제_종료된_데몬이_남긴_락은_다음_기동이_걷어낸다() {
        daemon_test(async {
            let home = Home::new();
            let mut first = Daemon::spawn(&home);
            first.ready().await;
            let postgres = home.postgres();
            first.killed().await;
            assert!(home.has("daemon.lock"));
            let mut second = Daemon::spawn(&home);
            second.ready().await;
            assert!(postgres.is_some());
            assert_eq!(home.postgres(), postgres);
        });
    }

    #[test]
    fn 자식_프로세스는_launchd_의_낮은_열린_파일_한도를_물려받지_않는다() {
        daemon_test(async {
            let home = Home::new();
            seed_legacy_store(&home, &IntegrationSettings { modules: vec!["meetings".to_owned()], ..IntegrationSettings::default() });
            let (helper, seen) = (home.0.at("helper.sh"), home.0.at("limit"));
            write_executable(&helper, &format!("#!/bin/sh\nulimit -Sn > '{seen}.part' && mv '{seen}.part' '{seen}'\nexec cat\n"));
            let mut low = Command::new("/bin/sh");
            low.args(["-c", "ulimit -Sn 256 && exec \"$0\"", env!("CARGO_BIN_EXE_soguem-server")]);
            let mut daemon = Daemon::start(low, &home, &[("MEETING_AUDIO_HELPER", &helper)]);
            daemon.ready().await;
            while !home.has("limit") {
                rt::sleep(50).await;
            }
            assert_eq!(read(&seen).trim(), "1048576");
        });
    }

    #[test]
    fn 화면_토큰을_주지_않으면_스스로_짓는다_디스크에는_없다() {
        daemon_test(async {
            let home = Home::new();
            let mut daemon = Daemon::spawn_with(&home, &[("SOGUEM_CORE_TOKEN", "")]);
            let port = daemon.ready().await;
            assert_eq!(status_of(port, "").await, 401);
            assert!(!read(&home.0.at(APP_ENDPOINT_FILE)).contains("\"t\""));
        });
    }
}

async fn control(home: &Home, op: &str) -> Value {
    let path = control_socket_path(&home.0.path, &tmpdir());
    for _ in 0..50 {
        if std::fs::exists(&path).unwrap() {
            break;
        }
        rt::sleep(50).await;
    }
    let mut socket = BufReader::new(UnixStream::connect(&path).await.unwrap());
    socket.write_all(format!("{}\n", json!({ "op": op })).as_bytes()).await.unwrap();
    let mut line = String::new();
    socket.read_line(&mut line).await.unwrap();
    serde_json::from_str(&line).unwrap()
}

fn own_requirement() -> String {
    let result = std::process::Command::new("/usr/bin/codesign").args(["-d", "-r-"]).arg(std::env::current_exe().unwrap()).output().unwrap();
    let told = format!("{}\n{}", String::from_utf8_lossy(&result.stdout), String::from_utf8_lossy(&result.stderr));
    told.lines().find_map(|line| line.split_once("designated =>")).map(|(_, requirement)| requirement.trim().to_owned()).unwrap_or_default()
}

mod 제어_소켓 {
    use super::*;

    #[test]
    fn 서명이_클라이언트_요건과_맞는_상대에게만_화면_접속_정보를_준다() {
        daemon_test(async {
            let home = Home::new();
            let mut daemon = Daemon::spawn_with(&home, &[("SOGUEM_CLIENT_REQUIREMENT", &own_requirement())]);
            let port = daemon.ready().await;
            let welcome = control(&home, "hello").await;
            assert_eq!(welcome["event"], "welcome", "{welcome}");
            assert_eq!(welcome["port"], port);
            assert_eq!(welcome["token"], "t");
            assert_eq!(welcome["pid"], daemon.pid);
        });
    }

    #[test]
    fn 요건이_다르거나_없으면_거절하고_ping_은_확인_없이_토큰_없이_답한다() {
        daemon_test(async {
            let home = Home::new();
            let mut daemon = Daemon::spawn_with(&home, &[("SOGUEM_CLIENT_REQUIREMENT", "identifier \"com.example.nope\"")]);
            daemon.ready().await;
            assert_eq!(control(&home, "hello").await["event"], "refused");
            let pong = control(&home, "ping").await;
            assert_eq!(pong["event"], "pong");
            assert_eq!(pong["attended"], 0);
            assert!(!pong.to_string().contains("token"));

            let bare = Home::new();
            let mut unguarded = Daemon::spawn(&bare);
            unguarded.ready().await;
            assert_eq!(control(&bare, "hello").await["event"], "refused");
        });
    }
}

fn seed_legacy_store(home: &Home, settings: &IntegrationSettings) {
    let database = Connection::open(home.0.at("soguem.sqlite3")).unwrap();
    database
        .execute_batch("CREATE TABLE entities (kind TEXT NOT NULL, id TEXT NOT NULL, json TEXT NOT NULL, updated_at TEXT NOT NULL, PRIMARY KEY (kind, id));")
        .unwrap();
    let row = ["setting", INTEGRATION_SETTINGS_ID, &jskit::json::stringify(settings), &jskit::time::iso(jskit::time::now_ms())];
    database.execute("INSERT INTO entities VALUES (?1, ?2, ?3, ?4)", row).unwrap();
}

mod cli_접속_정보 {
    use super::*;

    #[test]
    fn 준비되면_포트_cli_토큰_pid_를_0600_파일로_알리고_내려갈_때_지운다() {
        daemon_test(async {
            let home = Home::new();
            let mut daemon = Daemon::spawn(&home);
            let port = daemon.ready().await;
            let file = home.0.at(APP_ENDPOINT_FILE);
            let endpoint: AppEndpoint = serde_json::from_str(&read(&file)).unwrap();
            assert_eq!((endpoint.port as u64, endpoint.pid), (port, i64::from(daemon.pid)));
            assert!(endpoint.token.len() >= 40);
            assert_ne!(endpoint.token, "t");
            assert_eq!(mode(&file), 0o600);
            daemon.terminate();
            assert_eq!(daemon.exited().await, Some(0));
            assert!(!home.has(APP_ENDPOINT_FILE));
        });
    }

    #[test]
    fn 켠_모듈의_연산을_cli_클라이언트가_부르고_켜지_않은_모듈의_연산은_쓸_수_없다고_답한다() {
        daemon_test(async {
            let home = Home::new();
            seed_legacy_store(&home, &IntegrationSettings { modules: vec!["calendar".to_owned()], ..IntegrationSettings::default() });
            let mut daemon = Daemon::spawn(&home);
            daemon.ready().await;
            assert!(place::names(&home.0.path).iter().any(|name| name.starts_with("soguem.sqlite3.migrated-")));

            let endpoint = read_endpoint(&home.0.path).unwrap();
            let events = call_app_with(APP_OPERATIONS.calendar_events, &json!({ "days": 1 }), Some(endpoint.clone()), None).await.unwrap();
            assert_eq!(events["events"], json!([]), "{events}");
            let refused = call_app_with(APP_OPERATIONS.meeting_list, &json!({}), Some(endpoint), None).await.unwrap_err();
            assert!(refused.message().contains("이 서버에서 쓸 수 없는 명령입니다 (meeting.list)"), "{}", refused.message());
        });
    }

    #[test]
    fn 강제_종료된_데몬이_남긴_접속_정보는_cli_가_떠_있지_않은_것으로_읽는다() {
        daemon_test(async {
            let home = Home::new();
            let mut daemon = Daemon::spawn(&home);
            daemon.ready().await;
            daemon.killed().await;
            assert!(home.has(APP_ENDPOINT_FILE));
            let refused = read_endpoint(&home.0.path).unwrap_err();
            assert!(refused.message().contains("soguem 서버가 떠 있지 않습니다"), "{}", refused.message());
        });
    }
}
