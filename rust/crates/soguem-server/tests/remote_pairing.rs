#[path = "support/daemon.rs"]
mod daemon;
#[path = "support/place.rs"]
mod place;
mod support;

use std::rc::Rc;

use daemon::Client;
use feature_remote::{RegisteredServe, RemoteModule, RemoteOptions, TailscaleClient, install};
use httpkit::{FetchRequest, FetchResponse, fetch};
use jskit::Error;
use jskit::rt::{LocalFuture, ready};
use place::{Place, write};
use serde_json::{Value, json};
use server_data::LocalStore;
use server_host::{AppHost, AppHostInit, AppModule};
use shared_protocol::{REMOTE_INTENTS, RemoteServe, RemoteTailscale};
use soguem_server::server::{DaemonServer, DaemonServerOptions};
use support::run;

struct NoTailscale;

impl TailscaleClient for NoTailscale {
    fn status(&self) -> LocalFuture<RemoteTailscale> {
        ready(RemoteTailscale::default())
    }

    fn serve_status(&self, _port: i64) -> LocalFuture<RemoteServe> {
        ready(RemoteServe::default())
    }

    fn register_serve(&self, _port: i64) -> LocalFuture<RegisteredServe> {
        ready(RegisteredServe { ok: false, output: String::new(), serve: RemoteServe::default() })
    }
}

struct Listening {
    server: Rc<DaemonServer>,
    module: Rc<RemoteModule>,
    store: Rc<LocalStore>,
    _host: Rc<AppHost>,
    _root: Place,
}

async fn start() -> Listening {
    let root = Place::new("soguem-pwa-");
    write(&root.at("index.html"), "<!doctype html><title>pwa</title>");
    let store = LocalStore::temporary().unwrap();
    let server = DaemonServer::new(DaemonServerOptions::new("secret")).unwrap();
    let host = AppHost::new(AppHostInit::new(server.clone(), store.clone(), |_| Err(Error::msg("쓰지 않는다")))).unwrap();
    let options = RemoteOptions { tailscale: Some(Rc::new(NoTailscale)), pwa_root: Some(root.path.clone()), port: Some(0), ..RemoteOptions::default() };
    let module = install(&host, options).unwrap();
    module.clone().bootstrapped().await.unwrap();
    Listening { server, module, store, _host: host, _root: root }
}

impl Listening {
    async fn intent(&self, name: &str) -> Value {
        let client = Client::screen(self.server.port()).await;
        let id = uuid::Uuid::new_v4().to_string();
        client.send(json!({ "type": "intent", "id": id, "name": name, "args": {} }));
        client.wait_kind("reply", 1).await;
        let reply = client.of("reply").into_iter().find(|reply| reply["id"] == id.as_str()).unwrap();
        client.close();
        assert_eq!(reply["ok"], true, "{reply}");
        reply["value"].clone()
    }

    async fn remote_port(&self) -> u64 {
        self.intent(REMOTE_INTENTS.refresh).await["port"].as_u64().unwrap()
    }

    async fn close(self) {
        self.module.shutdown().await.unwrap();
        self.server.stop();
        self.store.close();
    }
}

async fn get(url: &str, headers: &[(&'static str, &str)]) -> FetchResponse {
    let request = headers.iter().fold(FetchRequest::get(url), |request, (name, value)| request.header(*name, value));
    fetch(request).await.unwrap()
}

async fn opens(url: &str, headers: &[(&'static str, &str)]) -> Option<Client> {
    Client::try_open(url, headers).await.ok()
}

async fn post(base: &str, code: &str) -> FetchResponse {
    fetch(FetchRequest::post(format!("{base}/api/pair")).json(&json!({ "code": code }))).await.unwrap()
}

mod 폰_리스너의_연결 {
    use super::*;

    #[test]
    fn 연결하지_않은_기기는_pwa_파일만_받고_소켓과_api_는_막힌다() {
        run(async {
            let listening = start().await;
            let port = listening.remote_port().await;
            let base = format!("http://127.0.0.1:{port}");
            assert_eq!(get(&format!("{base}/"), &[]).await.status, 200);
            assert_eq!(get(&format!("{base}/api/push/key"), &[]).await.status, 401);
            assert_eq!(get(&format!("{base}/api/pair"), &[]).await.json().await.unwrap(), json!({ "paired": false }));
            let stream = format!("ws://127.0.0.1:{port}/api/stream");
            assert!(opens(&stream, &[]).await.is_none());
            assert!(opens(&stream, &[("tailscale-user-login", "me@example.com")]).await.is_none());
            listening.close().await;
        });
    }

    #[test]
    fn mac_이_만든_코드로_연결하면_쿠키로_소켓이_열리고_모두_끊으면_다시_막힌다() {
        run(async {
            let listening = start().await;
            let port = listening.remote_port().await;
            let base = format!("http://127.0.0.1:{port}");
            let code = listening.intent(REMOTE_INTENTS.pair_start).await["code"].as_str().unwrap().to_owned();

            let wrong = post(&base, if code == "000000" { "000001" } else { "000000" }).await;
            assert_eq!((wrong.status, wrong.json().await.unwrap()), (403, json!({ "result": "wrong" })));

            let paired = post(&base, &code).await;
            let cookie = paired.header("set-cookie").unwrap().split(';').next().unwrap().to_owned();
            assert_eq!((paired.status, paired.json().await.unwrap()), (200, json!({ "result": "paired" })));
            assert_eq!(get(&format!("{base}/api/pair"), &[("cookie", &cookie)]).await.json().await.unwrap(), json!({ "paired": true }));

            let phone = opens(&format!("ws://127.0.0.1:{port}/api/stream"), &[("cookie", &cookie)]).await.unwrap();

            let after = listening.intent(REMOTE_INTENTS.pair_reset).await["port"].as_u64().unwrap();
            phone.inbox.closed.wait().await;
            assert!(opens(&format!("ws://127.0.0.1:{after}/api/stream"), &[("cookie", &cookie)]).await.is_none());
            let state = get(&format!("http://127.0.0.1:{after}/api/pair"), &[("cookie", &cookie)]).await;
            assert_eq!(state.json().await.unwrap(), json!({ "paired": false }));
            listening.close().await;
        });
    }

    #[test]
    fn 다른_출처에서_보낸_연결_요청은_코드를_보기_전에_막힌다() {
        run(async {
            let listening = start().await;
            let port = listening.remote_port().await;
            let code = listening.intent(REMOTE_INTENTS.pair_start).await["code"].as_str().unwrap().to_owned();
            let request = FetchRequest::post(format!("http://127.0.0.1:{port}/api/pair")).header("origin", "https://evil.example");
            let response = fetch(request.json(&json!({ "code": code }))).await.unwrap();
            assert_eq!(response.status, 403);
            assert_eq!(response.header("set-cookie"), None);
            listening.close().await;
        });
    }
}
