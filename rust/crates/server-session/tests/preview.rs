mod workspace;

use std::cell::RefCell;
use std::net::{TcpListener, TcpStream};
use std::rc::Rc;
use std::time::{Duration, Instant};

use agent_drivers::{ToolContent, ToolResult};
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, LocalFuture};
use jskit::{Result, json};
use serde_json::{Value, json};
use server_session::{
    PreviewSeams, PreviewService, PreviewServiceInit, SpawnOptions, SpawnedServer, StopSignal, SystemSeams, detect_configuration, preview_mcp_server, with_port,
};
use shared_session::{LaunchConfiguration, PreviewServerState, PreviewServerStatus, PreviewState, parse_launch_file};
use workspace::{Folder, run};

#[derive(Default)]
struct FakeServer {
    signals: RefCell<Vec<StopSignal>>,
    output: RefCell<Option<Box<dyn Fn(&str)>>>,
}

impl FakeServer {
    fn print(&self, text: &str) {
        if let Some(listener) = &*self.output.borrow() {
            listener(text);
        }
    }
}

impl SpawnedServer for FakeServer {
    fn pid(&self) -> Option<i64> {
        Some(4242)
    }

    fn on_output(&self, listener: Box<dyn Fn(&str)>) {
        self.output.replace(Some(listener));
    }

    fn on_exit(&self, _listener: Box<dyn Fn(Option<i64>)>) {}

    fn kill(&self, signal: StopSignal) {
        self.signals.borrow_mut().push(signal);
    }
}

struct Spawned {
    command: String,
    args: Vec<String>,
    options: SpawnOptions,
    server: Rc<FakeServer>,
}

#[derive(Default)]
struct FakeSeams {
    spawned: RefCell<Vec<Spawned>>,
}

impl PreviewSeams for FakeSeams {
    fn spawn(&self, command: &str, args: &[String], options: SpawnOptions) -> Result<Rc<dyn SpawnedServer>> {
        let server = Rc::new(FakeServer::default());
        self.spawned.borrow_mut().push(Spawned { command: command.to_owned(), args: args.to_vec(), options, server: server.clone() });
        Ok(server)
    }

    fn listening(&self, port: i64) -> LocalFuture<bool> {
        rt::ready(port == 3001)
    }

    fn free(&self, port: i64) -> LocalFuture<bool> {
        rt::ready(port != 3000)
    }
}

struct World {
    service: Rc<PreviewService>,
    seams: Rc<FakeSeams>,
    published: Rc<RefCell<Vec<PreviewState>>>,
}

fn service(root: &str, seams: Rc<dyn PreviewSeams>, path: &'static str) -> (Rc<PreviewService>, Rc<RefCell<Vec<PreviewState>>>) {
    let published: Rc<RefCell<Vec<PreviewState>>> = Rc::default();
    let states = published.clone();
    let service = PreviewService::new(PreviewServiceInit {
        publish: Rc::new(move |_, state| states.borrow_mut().push(state)),
        environment: Rc::new(move || rt::ready(IndexMap::from([("PATH".to_owned(), path.to_owned())]))),
        seams: Some(seams),
        ready_timeout_ms: Some(2_000),
    });
    service.track("s1", root);
    (service, published)
}

fn world(root: &Folder) -> World {
    let seams = Rc::new(FakeSeams::default());
    let (service, published) = service(root.path(), seams.clone(), "/bin");
    World { service, seams, published }
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

fn launching(name: &str, executable: &str, args: &[&str], port: i64) -> LaunchConfiguration {
    LaunchConfiguration {
        name: name.to_owned(),
        runtime_executable: Some(executable.to_owned()),
        runtime_args: Some(strings(args)),
        port: Some(port),
        ..Default::default()
    }
}

fn text(result: &ToolResult) -> String {
    let texts = result.content.iter().map(|part| match part {
        ToolContent::Text { text } => text.as_str(),
        ToolContent::Image { .. } => "",
    });
    texts.collect()
}

fn package(root: &Folder, scripts: Value) {
    root.write("package.json", &json::stringify(&json!({ "scripts": scripts })));
}

#[test]
fn 주석과_끝_쉼표를_받고_명령도_주소도_없는_설정은_버린다() {
    let parsed = parse_launch_file(
        r#"{
      // 개발 서버
      "version": "0.0.1",
      "autoVerify": false,
      "configurations": [
        { "name": "web", "runtimeExecutable": "npm", "runtimeArgs": ["run", "dev"], "port": 5173, }, /* 붙기만 */
        { "name": "remote", "url": "http://localhost:8080" },
        { "name": "broken" },
      ],
    }"#,
    )
    .unwrap();
    assert_eq!(parsed.version.as_deref(), Some("0.0.1"));
    assert_eq!(parsed.auto_verify, Some(false));
    let remote = LaunchConfiguration { name: "remote".to_owned(), url: Some("http://localhost:8080".to_owned()), ..Default::default() };
    assert_eq!(parsed.configurations, [launching("web", "npm", &["run", "dev"], 5173), remote]);
}

#[test]
fn 파일이_없으면_package_json_의_dev_스크립트와_프레임워크_포트로_짐작한다() {
    let root = Folder::new();
    package(&root, json!({ "dev": "vite", "build": "vite build" }));
    root.write("bun.lock", "");
    let expected = LaunchConfiguration { auto_port: Some(true), ..launching("dev", "bun", &["run", "dev"], 5173) };
    assert_eq!(detect_configuration(root.path()), Some(expected));
    let args = strings(&["run", "dev", "--port", "5173", "--host"]);
    assert_eq!(with_port(&args, 5174), ["run", "dev", "--port", "5174", "--host"]);
}

#[test]
fn 포트가_차_있으면_다음_빈_포트로_띄우고_port_를_그_포트로_준다_짐작한_설정은_파일로_남는다() {
    run(async {
        let root = Folder::new();
        package(&root, json!({ "dev": "next dev --port 3000" }));
        let World { service, seams, published } = world(&root);
        let state = service.state("s1");
        assert_eq!((state.configurations, state.detected), (strings(&["dev"]), true));
        let server = service.start("s1", None).await.unwrap();
        let running = PreviewServerState {
            name: "dev".to_owned(),
            status: PreviewServerStatus::Running,
            url: Some("http://localhost:3001".to_owned()),
            port: Some(3001),
            error: None,
        };
        assert_eq!(server, running);
        {
            let spawned = seams.spawned.borrow();
            assert_eq!((spawned[0].command.as_str(), &spawned[0].args), ("npm", &strings(&["run", "dev"])));
            assert_eq!(spawned[0].options.cwd, root.path());
            assert_eq!(spawned[0].options.env.get("PATH").map(String::as_str), Some("/bin"));
            assert_eq!(spawned[0].options.env.get("PORT").map(String::as_str), Some("3001"));
        }
        let written: Value = serde_json::from_str(&root.read(".claude/launch.json")).unwrap();
        assert_eq!(written["configurations"][0]["name"], "dev");
        let fake = seams.spawned.borrow()[0].server.clone();
        fake.print("ready in 300ms\nlocal: http://localhost:3001\n");
        assert_eq!(service.logs("s1", None, 100).unwrap(), "ready in 300ms\nlocal: http://localhost:3001");
        assert_eq!(service.stop("s1", None).unwrap().iter().map(|state| state.status).collect::<Vec<_>>(), [PreviewServerStatus::Stopped]);
        assert_eq!(*fake.signals.borrow(), [StopSignal::Terminate]);
        assert!(published.borrow().iter().any(|state| state.servers.first() == Some(&running)));
    });
}

#[test]
fn preview_start_는_여는_길이_있으면_그_세션의_브라우저에_열고_없으면_주소만_알린다() {
    run(async {
        let root = Folder::new();
        root.write(".claude/launch.json", r#"{"configurations":[{"name":"app","url":"http://localhost:4000"}]}"#);
        let World { service, .. } = world(&root);
        let tools = preview_mcp_server("s1", &service);
        let start = tools.tools.iter().find(|each| each.name == "preview_start").unwrap();

        let closed = start.call(json!({ "name": "app" })).await.unwrap();
        assert!(!closed.failed());
        assert!(text(&closed).contains("not open anywhere"), "{}", text(&closed));
        assert!(!service.can_open());

        let opened: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
        let seen = opened.clone();
        service.set_opener(Some(Rc::new(move |session, url| {
            seen.borrow_mut().push((session.to_owned(), url.to_owned()));
            true
        })));
        let open = text(&start.call(json!({ "name": "app" })).await.unwrap());
        assert!(open.contains("open in the browser panel"), "{open}");
        assert_eq!(*opened.borrow(), [("s1".to_owned(), "http://localhost:4000".to_owned())]);

        service.set_opener(None);
        assert!(!service.open("s1", "http://localhost:4000"));
    });
}

#[test]
fn 그_자리를_쓰는_세션이_다_닫히면_서버를_내린다() {
    run(async {
        let root = Folder::new();
        package(&root, json!({ "start": "node server.js" }));
        let World { service, seams, .. } = world(&root);
        service.start("s1", None).await.unwrap();
        service.retain(&IndexSet::new());
        assert_eq!(*seams.spawned.borrow()[0].server.signals.borrow(), [StopSignal::Terminate]);
    });
}

fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port()
}

fn shell_server(root: &Folder, body: &str) -> u16 {
    let port = free_port();
    let app = json!({ "name": "app", "runtimeExecutable": "/bin/sh", "runtimeArgs": ["-c", body], "port": port });
    root.write(".claude/launch.json", &json::stringify(&json!({ "configurations": [app] })));
    port
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(5), "{what}");
        rt::sleep(10).await;
    }
}

#[test]
fn 진짜_프로세스가_포트를_열기_전에_끝나면_마지막_줄로_까닭을_말한다() {
    run(async {
        let root = Folder::new();
        shell_server(&root, "echo first; echo broken >&2; exit 3");
        let (service, _) = service(root.path(), Rc::new(SystemSeams), "/usr/bin:/bin");
        let server = service.start("s1", None).await.unwrap();
        assert_eq!(server.status, PreviewServerStatus::Failed, "{server:?}");
        let error = server.error.unwrap();
        assert!(error.contains("broken") && error.contains('3'), "{error}");
        let logs = service.logs("s1", None, 100).unwrap();
        assert!(logs.contains("first") && logs.contains("broken"), "{logs}");
    });
}

#[test]
fn 진짜_서버는_포트가_열리면_뜬_것이고_멈추면_자식까지_내려간다() {
    run(async {
        let root = Folder::new();
        root.write("server.pl", SERVER);
        let port = shell_server(&root, "/usr/bin/perl server.pl & wait");
        let (service, _) = service(root.path(), Rc::new(SystemSeams), "/usr/bin:/bin");
        let server = service.start("s1", None).await.unwrap();
        assert_eq!(server.status, PreviewServerStatus::Running, "{server:?} {:?}", service.logs("s1", None, 100));
        assert_eq!(service.url("s1", None).as_deref(), Some(format!("http://localhost:{port}").as_str()));
        until("서버의 출력", || service.logs("s1", None, 100).unwrap().contains("listening")).await;
        service.stop("s1", None).unwrap();
        until("자식까지 내려간다", || TcpStream::connect(("127.0.0.1", port)).is_err()).await;
    });
}

const SERVER: &str = r#"use IO::Socket::INET;
$| = 1;
my $server = IO::Socket::INET->new(LocalAddr => "127.0.0.1", LocalPort => $ENV{PORT}, Listen => 5, ReuseAddr => 1) or die $!;
print "listening\n";
while (my $client = $server->accept()) { close $client }
"#;

#[test]
fn 띄우지_못한_까닭을_출력으로_알리고_끝났다는_알림은_없다() {
    run(async {
        let refused = |program: &'static str, cwd: &'static str| async move {
            let env = IndexMap::from([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]);
            let server = SystemSeams.spawn(program, &[], SpawnOptions { cwd: cwd.to_owned(), env }).unwrap();
            let (output, ended): (Rc<RefCell<String>>, Rc<RefCell<bool>>) = Default::default();
            let (heard, over) = (output.clone(), ended.clone());
            server.on_output(Box::new(move |text| heard.borrow_mut().push_str(text)));
            server.on_exit(Box::new(move |_| *over.borrow_mut() = true));
            rt::sleep(20).await;
            assert_eq!((server.pid(), *ended.borrow()), (None, false));
            output.take()
        };
        assert_eq!(refused("no-such-thing-x", "/").await, "Executable not found in $PATH: \"no-such-thing-x\"\n");
        assert_eq!(refused("/no/such/thing", "/").await, "ENOENT: no such file or directory, posix_spawn '/no/such/thing'\n");
        assert_eq!(refused("ls", "/no/such/dir").await, "ENOENT: no such file or directory, posix_spawn 'ls'\n");
        assert_eq!(refused("/etc/hosts", "/").await, "EACCES: permission denied, posix_spawn '/etc/hosts'\n");
    });
}
