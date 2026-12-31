use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use jskit::rt::{self, Deferred};
use jskit::{Result, time};
use serde_json::{Value, json};
use shared_protocol::{DaemonEndpoint, control_socket_path};
use soguem_shell::{EnsureCommand, ServerConnection, ServerConnectionOptions, ServerDownInfo, ServerLaunch, parse_requirement};
use tempfile::TempDir;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::net::UnixListener;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};

const PATIENCE_MS: u64 = 10_000;

const ENSURE_SCRIPT: &str = r#"folder=$(dirname "$0")
{ echo "home=$SOGUEM_HOME"; for argument in "$@"; do echo "$argument"; done; echo "--"; } >> "$folder/ensure.log"
echo "준비합니다"
cat "$folder/ensure.answer"
"#;

const HELPER_SCRIPT: &str = r#"#!/bin/sh
echo "args:$*"
while read -r line; do echo "heard:$line"; done
exit 7
"#;

struct Heard {
    ups: RefCell<Vec<DaemonEndpoint>>,
    downs: RefCell<Vec<ServerDownInfo>>,
}

struct Place {
    folder: TempDir,
    heard: Rc<Heard>,
}

struct Peer {
    lines: Lines<BufReader<OwnedReadHalf>>,
    writer: OwnedWriteHalf,
}

impl Place {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("ensure.sh"), ENSURE_SCRIPT).unwrap();
        let place = Place { folder, heard: Rc::new(Heard { ups: RefCell::default(), downs: RefCell::default() }) };
        place.answer_ensure("{\"ok\":true}\n");
        place
    }

    fn path(&self, name: &str) -> String {
        self.folder.path().join(name).to_str().unwrap().to_owned()
    }

    fn answer_ensure(&self, answer: &str) {
        fs::write(self.folder.path().join("ensure.answer"), answer).unwrap();
    }

    fn ensured(&self) -> Vec<Vec<String>> {
        let log = fs::read_to_string(self.folder.path().join("ensure.log")).unwrap_or_default();
        log.split("--\n").filter(|call| !call.is_empty()).map(|call| call.lines().map(str::to_owned).collect()).collect()
    }

    fn ensure_call(&self, extra: &[&str]) -> Vec<String> {
        let home = format!("home={}", self.path(""));
        let common = [home.trim_end_matches('/'), "service", "ensure", "--from-repo", "/repo"];
        common.iter().chain(extra).map(|&argument| argument.to_owned()).collect()
    }

    fn launch(&self) -> ServerLaunch {
        ServerLaunch {
            home: self.folder.path().to_str().unwrap().to_owned(),
            ensure: EnsureCommand {
                command: "/bin/sh".to_owned(),
                args: vec![self.path("ensure.sh"), "service".to_owned(), "ensure".to_owned(), "--from-repo".to_owned(), "/repo".to_owned()],
            },
            helper: None,
            bundle: self.path("no-such.app"),
            fresh: false,
            bundle_build: None,
        }
    }

    fn connect(&self, launch: ServerLaunch) -> Rc<ServerConnection> {
        let (up, down) = (self.heard.clone(), self.heard.clone());
        ServerConnection::new(ServerConnectionOptions {
            launch,
            on_up: Rc::new(move |endpoint| up.ups.borrow_mut().push(endpoint)),
            on_down: Rc::new(move |info| down.downs.borrow_mut().push(info)),
        })
    }

    fn listen(&self) -> UnixListener {
        let home = self.folder.path().to_str().unwrap();
        let path = control_socket_path(home, std::env::temp_dir().to_str().unwrap());
        let _ = fs::remove_file(&path);
        UnixListener::bind(path).unwrap()
    }

    fn helper(&self) -> String {
        use std::os::unix::fs::PermissionsExt;
        let path = self.path("meeting-audio");
        fs::write(&path, HELPER_SCRIPT).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
}

fn started(connection: &Rc<ServerConnection>) -> Deferred<Result<DaemonEndpoint>> {
    let connection = connection.clone();
    rt::start(async move { connection.ensure().await })
}

async fn soon<T>(what: &str, future: impl Future<Output = T>) -> T {
    rt::within(PATIENCE_MS, future).await.unwrap_or_else(|| panic!("기다리다 지쳤습니다: {what}"))
}

async fn until(what: &str, met: impl Fn() -> bool) {
    soon(what, async {
        while !met() {
            rt::sleep(10).await;
        }
    })
    .await;
}

async fn peer(listener: &UnixListener) -> Peer {
    let (stream, _) = soon("연결", listener.accept()).await.unwrap();
    let (reader, writer) = stream.into_split();
    Peer { lines: BufReader::new(reader).lines(), writer }
}

impl Peer {
    async fn hear(&mut self) -> Option<Value> {
        let line = soon("한 줄", self.lines.next_line()).await.unwrap()?;
        Some(serde_json::from_str(&line).unwrap())
    }

    async fn say(&mut self, message: Value) {
        self.writer.write_all(format!("{message}\n").as_bytes()).await.unwrap();
    }

    async fn greet(&mut self, message: Value) {
        assert_eq!(self.hear().await, Some(json!({ "op": "hello" })));
        self.say(message).await;
    }
}

fn welcome(port: u16) -> Value {
    json!({ "event": "welcome", "port": port, "token": "token", "pid": 42, "build": "0123456789ab" })
}

fn endpoint(port: u16) -> DaemonEndpoint {
    DaemonEndpoint { port, token: "token".to_owned() }
}

async fn joined(place: &Place, launch: ServerLaunch) -> (Rc<ServerConnection>, UnixListener, Peer) {
    let listener = place.listen();
    let connection = place.connect(launch);
    let outcome = started(&connection);
    let mut server = peer(&listener).await;
    server.greet(welcome(5000)).await;
    assert_eq!(soon("환영", outcome.wait()).await.unwrap(), endpoint(5000));
    (connection, listener, server)
}

#[test]
fn 떠_있는_서버가_환영하면_서비스를_부르지_않고_주소를_알린다() {
    rt::run(async {
        let place = Place::new();
        let (connection, _listener, _server) = joined(&place, place.launch()).await;
        assert_eq!(connection.ensure().await.unwrap(), endpoint(5000));
        assert_eq!(*place.heard.ups.borrow(), [endpoint(5000)]);
        assert!(place.heard.downs.borrow().is_empty());
        assert!(place.ensured().is_empty());
    });
}

#[test]
fn 소켓이_없으면_서비스를_한_번_부르고_뜰_때까지_다시_붙는다() {
    rt::run(async {
        let place = Place::new();
        let connection = place.connect(place.launch());
        let outcome = started(&connection);
        until("서비스 부름", || !place.ensured().is_empty()).await;
        rt::sleep(400).await;
        let listener = place.listen();
        let mut server = peer(&listener).await;
        server.greet(welcome(5001)).await;
        assert_eq!(soon("환영", outcome.wait()).await.unwrap(), endpoint(5001));
        assert_eq!(place.ensured(), [place.ensure_call(&[])]);
    });
}

#[test]
fn 저장소에서_띄운_창은_먼저_새_빌드로_서비스를_부른다() {
    rt::run(async {
        let place = Place::new();
        let (_connection, _listener, _server) = joined(&place, ServerLaunch { fresh: true, ..place.launch() }).await;
        assert_eq!(place.ensured(), [place.ensure_call(&["--fresh"])]);
    });
}

#[test]
fn 서명한_앱은_서버가_확인할_요건을_함께_넘긴다() {
    rt::run(async {
        let place = Place::new();
        let launch = ServerLaunch { fresh: true, bundle: "/bin/ls".to_owned(), ..place.launch() };
        let (_connection, _listener, _server) = joined(&place, launch).await;
        let requirement = "identifier \"com.apple.ls\" and anchor apple";
        assert_eq!(place.ensured(), [place.ensure_call(&["--client-requirement", requirement, "--fresh"])]);
    });
}

#[test]
fn 거절당하면_서비스를_다시_부르고_두_번째_거절은_이유를_알린다() {
    rt::run(async {
        let place = Place::new();
        let listener = place.listen();
        let connection = place.connect(place.launch());
        let outcome = started(&connection);
        for _ in 0..2 {
            let mut server = peer(&listener).await;
            server.greet(json!({ "event": "refused", "reason": "서명이 다릅니다" })).await;
            assert_eq!(server.hear().await, None);
        }
        let error = soon("거절", outcome.wait()).await.unwrap_err();
        assert_eq!(error.message(), "서명이 다릅니다");
        assert_eq!(place.ensured(), [place.ensure_call(&[])]);
        let down = ServerDownInfo { code: None, signal: None, restarting: true, reason: Some("서명이 다릅니다".to_owned()) };
        assert_eq!(*place.heard.downs.borrow(), [down]);
        assert!(place.heard.ups.borrow().is_empty());
    });
}

#[test]
fn 한_번_거절당해도_서비스를_다시_부른_뒤_환영하면_붙는다() {
    rt::run(async {
        let place = Place::new();
        let listener = place.listen();
        let connection = place.connect(place.launch());
        let outcome = started(&connection);
        peer(&listener).await.greet(json!({ "event": "refused", "reason": "서명이 다릅니다" })).await;
        let mut server = peer(&listener).await;
        server.greet(welcome(5002)).await;
        assert_eq!(soon("환영", outcome.wait()).await.unwrap(), endpoint(5002));
        assert_eq!(place.ensured().len(), 1);
        assert!(place.heard.downs.borrow().is_empty());
    });
}

#[test]
fn 서비스가_오류로_답하면_그_말을_알리고_잠시_뒤_다시_부른다() {
    rt::run(async {
        let place = Place::new();
        place.answer_ensure("{\"error\":\"launchd 에 올리지 못했습니다\"}\n");
        let connection = place.connect(place.launch());
        let error = soon("오류", connection.ensure()).await.unwrap_err();
        assert_eq!(error.message(), "launchd 에 올리지 못했습니다");
        assert_eq!(place.heard.downs.borrow()[0].reason.as_deref(), Some("launchd 에 올리지 못했습니다"));
        assert!(place.heard.downs.borrow()[0].restarting);
        place.answer_ensure("{\"ok\":true}\n");
        let listener = place.listen();
        let since = time::now_ms();
        let mut server = peer(&listener).await;
        assert!(time::now_ms() - since >= 800);
        server.greet(welcome(5003)).await;
        until("다시 붙음", || !place.heard.ups.borrow().is_empty()).await;
        assert_eq!(*place.heard.ups.borrow(), [endpoint(5003)]);
    });
}

#[test]
fn 서버가_내려가면_알리고_새_주소로_다시_붙는다() {
    rt::run(async {
        let place = Place::new();
        let (connection, listener, server) = joined(&place, place.launch()).await;
        drop(server);
        until("끊김", || !place.heard.downs.borrow().is_empty()).await;
        assert_eq!(*place.heard.downs.borrow(), [ServerDownInfo { code: None, signal: None, restarting: true, reason: None }]);
        let mut server = peer(&listener).await;
        server.greet(welcome(5004)).await;
        until("다시 붙음", || place.heard.ups.borrow().len() == 2).await;
        assert_eq!(connection.ensure().await.unwrap(), endpoint(5004));
        assert!(place.ensured().is_empty());
    });
}

#[test]
fn 서버_빌드가_앱과_다르면_서비스를_새로_부르고_다시_뜨라고_한다() {
    rt::run(async {
        let place = Place::new();
        let launch = ServerLaunch { bundle_build: Some("ba9876543210".to_owned()), ..place.launch() };
        let (_connection, _listener, mut server) = joined(&place, launch).await;
        assert_eq!(server.hear().await, Some(json!({ "op": "restart" })));
        assert_eq!(place.ensured(), [place.ensure_call(&[])]);
    });
}

#[test]
fn 서버_빌드가_앱과_같으면_그대로_둔다() {
    rt::run(async {
        let place = Place::new();
        let launch = ServerLaunch { bundle_build: Some("0123456789ab".to_owned()), ..place.launch() };
        let (connection, _listener, mut server) = joined(&place, launch).await;
        let leaving = rt::start(async move { connection.shutdown(false).await });
        assert_eq!(server.hear().await, Some(json!({ "op": "quitting", "relaunch": false })));
        server.say(json!({ "event": "quit-ready" })).await;
        soon("끝", leaving.wait()).await;
        assert!(place.ensured().is_empty());
    });
}

#[test]
fn 녹음_헬퍼의_말을_서버와_주고받고_끝난_코드를_알린다() {
    rt::run(async {
        let place = Place::new();
        let launch = ServerLaunch { helper: Some(place.helper()), ..place.launch() };
        let (_connection, _listener, mut server) = joined(&place, launch).await;
        server.say(json!({ "event": "helper.spawn", "id": "rec", "args": ["record", "--rate", "16000"] })).await;
        assert_eq!(server.hear().await, Some(json!({ "op": "helper.stdout", "id": "rec", "data": "args:record --rate 16000\n" })));
        server.say(json!({ "event": "helper.stdin", "id": "rec", "data": "멈춤\n" })).await;
        assert_eq!(server.hear().await, Some(json!({ "op": "helper.stdout", "id": "rec", "data": "heard:멈춤\n" })));
        server.say(json!({ "event": "helper.close", "id": "rec" })).await;
        assert_eq!(server.hear().await, Some(json!({ "op": "helper.exit", "id": "rec", "code": 7 })));
    });
}

#[test]
fn 녹음_헬퍼가_없으면_없다고_답한다() {
    rt::run(async {
        let place = Place::new();
        let launch = ServerLaunch { helper: Some(place.path("no-helper")), ..place.launch() };
        let (_connection, _listener, mut server) = joined(&place, launch).await;
        server.say(json!({ "event": "helper.spawn", "id": "rec", "args": [] })).await;
        let error = "이 앱에 녹음 헬퍼(meeting-audio)가 없습니다";
        assert_eq!(server.hear().await, Some(json!({ "op": "helper.exit", "id": "rec", "code": -1, "error": error })));
    });
}

#[test]
fn 서버가_끊기면_떠_있던_녹음_헬퍼의_입력을_닫고_새_연결에는_알리지_않는다() {
    rt::run(async {
        let place = Place::new();
        let finished = place.path("finished");
        let helper = place.helper();
        fs::write(&helper, format!("#!/bin/sh\necho up\ncat > /dev/null\ntouch '{finished}'\n")).unwrap();
        let (connection, listener, mut server) = joined(&place, ServerLaunch { helper: Some(helper), ..place.launch() }).await;
        server.say(json!({ "event": "helper.spawn", "id": "rec", "args": [] })).await;
        assert_eq!(server.hear().await, Some(json!({ "op": "helper.stdout", "id": "rec", "data": "up\n" })));
        drop(server);
        until("헬퍼 끝", || Path::new(&finished).exists()).await;
        let mut server = peer(&listener).await;
        server.greet(welcome(5005)).await;
        until("다시 붙음", || place.heard.ups.borrow().len() == 2).await;
        let leaving = rt::start(async move { connection.shutdown(true).await });
        assert_eq!(server.hear().await, Some(json!({ "op": "quitting", "relaunch": true })));
        server.say(json!({ "event": "quit-ready" })).await;
        soon("끝", leaving.wait()).await;
        assert_eq!(server.hear().await, None);
    });
}

#[test]
fn 앱이_끝날_때는_서버의_준비_답을_기다리고_다시_붙지_않는다() {
    rt::run(async {
        let place = Place::new();
        let (connection, listener, mut server) = joined(&place, place.launch()).await;
        let leaving = {
            let connection = connection.clone();
            rt::start(async move { connection.shutdown(false).await })
        };
        assert_eq!(server.hear().await, Some(json!({ "op": "quitting", "relaunch": false })));
        rt::sleep(200).await;
        assert!(!leaving.settled());
        server.say(json!({ "event": "quit-ready" })).await;
        soon("끝", leaving.wait()).await;
        assert_eq!(server.hear().await, None);
        drop(server);
        assert!(rt::within(700, listener.accept()).await.is_none());
        assert!(place.heard.downs.borrow().is_empty());
    });
}

#[test]
fn 준비_답_없이_서버가_끊겨도_앱은_끝난다() {
    rt::run(async {
        let place = Place::new();
        let (connection, _listener, mut server) = joined(&place, place.launch()).await;
        let leaving = rt::start(async move { connection.shutdown(false).await });
        assert!(server.hear().await.is_some());
        let since = time::now_ms();
        drop(server);
        soon("끝", leaving.wait()).await;
        assert!(time::now_ms() - since < 3000);
    });
}

#[test]
fn 서명_정보에서_요건_한_줄만_뽑는다() {
    let signed = "Executable=/Applications/soguem.app/Contents/MacOS/soguem\ndesignated => identifier \"dev.jinpark.soguem\" and certificate leaf = H\"ab\"\n";
    assert_eq!(parse_requirement(signed).as_deref(), Some("identifier \"dev.jinpark.soguem\" and certificate leaf = H\"ab\""));
    assert_eq!(parse_requirement("# designated => cdhash H\"cd\"").as_deref(), Some("cdhash H\"cd\""));
    assert_eq!(parse_requirement("code object is not signed at all"), None);
    assert_eq!(parse_requirement("designated => "), None);
}
