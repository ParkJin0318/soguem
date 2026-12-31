mod support;

use std::cell::{Cell, RefCell};
use std::fs;
use std::rc::Rc;

use feature_remote::{RemoteOptions, install};
use httpkit::{HeaderMap, HeaderName, Method, Request, Response, header_value};
use jskit::{Result, rt};
use serde_json::{Value, json};
use server_data::LocalStore;
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, AppModule, BaseServices, HostServer, IntentHandler, RemoteListener, RemoteListenerOptions};
use shared_protocol::{RemoteStatus, intents};
use support::{FakeTailscale, korean};
use tempfile::TempDir;

struct Listener {
    port: u16,
    stopped: Cell<bool>,
}

impl RemoteListener for Listener {
    fn port(&self) -> u16 {
        self.port
    }

    fn stop(&self) {
        self.stopped.set(true);
    }
}

#[derive(Default)]
struct DoorServer {
    inner: Rc<FakeServer>,
    doors: RefCell<Vec<(Rc<RemoteListenerOptions>, Rc<Listener>)>>,
    busy: Cell<bool>,
}

impl HostServer for DoorServer {
    fn publish(&self, topic: &str, json: &Rc<str>) {
        self.inner.publish(topic, json);
    }

    fn emit(&self, topic: &str, json: &Rc<str>) {
        self.inner.emit(topic, json);
    }

    fn register_intent(&self, name: &str, handler: IntentHandler) -> Result<()> {
        self.inner.register_intent(name, handler)
    }

    fn open_remote(&self, options: RemoteListenerOptions) -> Result<Option<Rc<dyn RemoteListener>>> {
        if self.busy.get() {
            jskit::bail!("EADDRINUSE");
        }
        let port = 50_000 + self.doors.borrow().len() as u16;
        let listener = Rc::new(Listener { port, stopped: Cell::new(false) });
        self.doors.borrow_mut().push((Rc::new(options), listener.clone()));
        Ok(Some(listener))
    }
}

struct Made {
    server: Rc<DoorServer>,
    _host: Rc<AppHost>,
    _root: TempDir,
}

struct Reply {
    status: u16,
    cookie: Option<String>,
    text: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }
}

async fn start(busy: bool) -> Made {
    korean();
    let root = tempfile::Builder::new().prefix("soguem-pwa-").tempdir().unwrap();
    fs::write(root.path().join("index.html"), "<!doctype html><title>pwa</title>").unwrap();
    let server = Rc::new(DoorServer { busy: Cell::new(busy), ..DoorServer::default() });
    let init = AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), |_| Ok(BaseServices::default()));
    let host = AppHost::new(init).unwrap();
    let options = RemoteOptions {
        tailscale: Some(Rc::new(FakeTailscale::default())),
        pwa_root: Some(root.path().to_str().unwrap().to_owned()),
        port: Some(0),
        ..RemoteOptions::default()
    };
    let module = install(&host, options).unwrap();
    module.bootstrapped().await.unwrap();
    Made { server, _host: host, _root: root }
}

impl Made {
    async fn refresh(&self) -> RemoteStatus {
        self.server.inner.ask::<intents::RemoteRefresh>(&Default::default()).await.unwrap()
    }

    fn door(&self) -> Rc<RemoteListenerOptions> {
        self.server.doors.borrow().last().unwrap().0.clone()
    }

    fn request(&self, method: Method, path: &str, headers: &[(&str, &str)], body: &str) -> Request {
        let host = [("host", "127.0.0.1:50000")];
        let headers: HeaderMap =
            host.iter().chain(headers).map(|(name, value)| (HeaderName::from_bytes(name.as_bytes()).unwrap(), header_value(value).unwrap())).collect();
        Request::new(method, &format!("http://127.0.0.1:50000{path}"), headers, body.to_owned()).unwrap()
    }

    async fn send(&self, method: Method, path: &str, headers: &[(&str, &str)], body: &str) -> Reply {
        let door = self.door();
        let request = self.request(method, path, headers, body);
        let response: Response = match (door.admit)(&request, false) {
            Some(refused) => refused,
            None => (door.serve)(request).await,
        };
        let cookie = response.header("set-cookie").map(str::to_owned);
        Reply { status: response.status, cookie, text: response.read_text().await.unwrap() }
    }

    async fn get(&self, path: &str, headers: &[(&str, &str)]) -> Reply {
        self.send(Method::GET, path, headers, "").await
    }

    async fn pair(&self, code: &str, headers: &[(&str, &str)]) -> Reply {
        self.send(Method::POST, "/api/pair", headers, &json!({ "code": code }).to_string()).await
    }

    fn opens(&self, headers: &[(&str, &str)]) -> bool {
        (self.door().admit)(&self.request(Method::GET, "/api/stream", headers, ""), true).is_none()
    }

    async fn code(&self) -> String {
        self.server.inner.ask::<intents::RemotePairStart>(&Default::default()).await.unwrap().code
    }
}

#[test]
fn 연결하지_않은_기기는_pwa_파일만_받고_소켓과_api_는_막힌다() {
    rt::run(async {
        let made = start(false).await;
        assert_eq!(made.refresh().await.port, 50_000);
        assert_eq!(made.get("/", &[]).await.status, 200);
        assert_eq!(made.get("/api/push/key", &[]).await.status, 401);
        assert_eq!(made.get("/api/pair", &[]).await.json(), json!({ "paired": false }));
        assert!(!made.opens(&[]));
        assert!(!made.opens(&[("tailscale-user-login", "me@example.com")]));
    });
}

#[test]
fn mac_이_만든_코드로_연결하면_쿠키로_소켓이_열리고_모두_끊으면_다시_막힌다() {
    rt::run(async {
        let made = start(false).await;
        made.refresh().await;
        let code = made.code().await;

        let wrong = made.pair(if code == "000000" { "000001" } else { "000000" }, &[]).await;
        assert_eq!((wrong.status, wrong.json()), (403, json!({ "result": "wrong" })));
        assert_eq!(wrong.cookie, None);

        let paired = made.pair(&code, &[]).await;
        assert_eq!((paired.status, paired.json()), (200, json!({ "result": "paired" })));
        let cookie = paired.cookie.unwrap().split(';').next().unwrap().to_owned();
        let with_cookie = [("cookie", cookie.as_str())];
        assert_eq!(made.get("/api/pair", &with_cookie).await.json(), json!({ "paired": true }));
        assert_eq!(made.get("/api/push/key", &with_cookie).await.status, 200);
        assert!(made.opens(&with_cookie));

        let after = made.server.inner.ask::<intents::RemotePairReset>(&Default::default()).await.unwrap();
        assert!(made.server.doors.borrow()[0].1.stopped.get());
        assert_eq!(after.port, 50_001);
        assert!(!made.opens(&with_cookie));
        assert_eq!(made.get("/api/pair", &with_cookie).await.json(), json!({ "paired": false }));
    });
}

#[test]
fn 다른_출처에서_보낸_연결_요청은_코드를_보기_전에_막힌다() {
    rt::run(async {
        let made = start(false).await;
        made.refresh().await;
        let code = made.code().await;
        let reply = made.pair(&code, &[("origin", "https://evil.example")]).await;
        assert_eq!((reply.status, reply.cookie), (403, None));
    });
}

#[test]
fn 포트를_열지_못하면_까닭을_싣고_다음에_다시_연다() {
    rt::run(async {
        let made = start(true).await;
        let status = made.refresh().await;
        assert!(!status.listening);
        assert!(status.error.unwrap().contains("EADDRINUSE"));
        made.server.busy.set(false);
        let status = made.refresh().await;
        assert!(status.listening);
        assert_eq!(status.error, None);
    });
}
