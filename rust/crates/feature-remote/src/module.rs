use std::cell::RefCell;
use std::rc::{Rc, Weak};

use httpkit::{Fetch, Method, Request, Response};
use jskit::rt::{self, Deferred, LocalFuture, Timer, Unsubscribe, boxed, ready};
use jskit::{Error, Result, text, time};
use serde::{Deserialize, Serialize};
use serde_json::json;
use server_data::ShellProcessRunner;
use server_host::{AppHost, AppModule, RemoteListener, RemoteListenerOptions, confirm_or_preview};
use shared_base::{error_message, t};
use shared_protocol::{
    NoArgs, REMOTE_PAIR_PATH, REMOTE_PORT, REMOTE_PUSH_PATHS, REMOTE_SOCKET_PATH, RemotePairCode, RemotePairResult, RemotePairState, RemotePushKeyReply,
    RemotePushSubscription, RemoteServe, RemoteServeReply, RemoteStatus, RemoteTailscale, intents, remote_allows_intent, remote_allows_topic, topics,
};
use soguem_tools::app::protocol::{APP_OPERATIONS, AppRemotePair, AppRemotePairing, AppRemoteServe, AppRemoteStatus, RemoteConfirmArgs};
use zodlite::{Schema, boolean, object, shape, string};

use crate::gate::{GateInput, GatePolicy, gate, header};
use crate::pairing::{RemotePairing, RemotePairingDeps, needs_pairing};
use crate::push::{PhonePush, PhonePushDeps, PushNotice, subscription_schema};
use crate::pwa_files::{pwa_available, pwa_root, serve_pwa};
use crate::tailscale::{Tailscale, TailscaleClient};

pub const REMOTE_MODULE: &str = "remote";

const REFRESH_MS: u64 = 60_000;

const PLAIN: &str = "text/plain; charset=utf-8";

#[derive(Clone, Default)]
pub struct RemoteOptions {
    pub tailscale: Option<Rc<dyn TailscaleClient>>,
    pub pwa_root: Option<String>,
    pub port: Option<u16>,
    pub fetcher: Option<Fetch>,
}

fn no_args() -> Schema {
    object(shape! {}).optional()
}

fn confirm_args() -> Schema {
    object(shape! { "confirm": boolean().optional() })
}

fn pair_schema() -> Schema {
    object(shape! { "code": string().max(20) })
}

fn resubscribe_schema() -> Schema {
    object(shape! { "oldEndpoint": string(), "subscription": subscription_schema() })
}

#[derive(Deserialize)]
struct PairArgs {
    code: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResubscribeArgs {
    old_endpoint: String,
    subscription: RemotePushSubscription,
}

struct ListenFailure {
    port: u16,
    detail: String,
}

impl ListenFailure {
    fn text(&self) -> String {
        t!("Couldn't open port {port}. If another program is using this port, quit it. ({detail})", port = self.port, detail = &self.detail)
    }
}

fn plain(text: String, status: u16) -> Response {
    Response::bytes(status, text).with("Content-Type", PLAIN)
}

fn unstored<T: Serialize + ?Sized>(status: u16, body: &T) -> Response {
    Response::json(status, body).with("Cache-Control", "no-store")
}

fn broken(error: Error) -> Response {
    jskit::console_error!("[remote] 요청을 처리하지 못했습니다: {error}");
    Response::empty(500)
}

fn secure_origin(request: &Request) -> bool {
    request.url.host_str().is_some_and(|host| host.ends_with(".ts.net")) || header(&request.headers, "x-forwarded-proto").as_deref() == Some("https")
}

async fn body_of<T: serde::de::DeserializeOwned>(request: &Request, schema: Schema) -> Option<T> {
    schema.decode(&request.json().await.ok()?).ok()
}

pub fn install(host: &Rc<AppHost>, options: RemoteOptions) -> Result<Rc<RemoteModule>> {
    let module = Rc::new_cyclic(|me: &Weak<RemoteModule>| {
        let (changed, origin) = (me.clone(), me.clone());
        RemoteModule {
            me: me.clone(),
            host: Rc::downgrade(host),
            tailscale: options.tailscale.unwrap_or_else(|| Rc::new(Tailscale::new(Rc::new(ShellProcessRunner)))),
            root: options.pwa_root.unwrap_or_else(|| pwa_root(server_data::sys::env)),
            port: options.port.unwrap_or(REMOTE_PORT),
            listener: RefCell::default(),
            listen_failure: RefCell::default(),
            tailnet: RefCell::default(),
            serve: RefCell::default(),
            refreshing: RefCell::default(),
            timer: RefCell::default(),
            stop_listening: RefCell::default(),
            pair_expiry: RefCell::default(),
            pairing: RemotePairing::new(RemotePairingDeps { store: host.store.clone(), now: None }),
            push: PhonePush::new(PhonePushDeps {
                store: host.store.clone(),
                changed: Rc::new(move || changed.upgrade().map_or(Ok(()), |module| module.publish())),
                origin: Rc::new(move || origin.upgrade()?.serve.borrow().url.clone()),
                fetcher: options.fetcher,
                now: None,
            }),
        }
    });
    module.register(host)?;
    Ok(module)
}

pub struct RemoteModule {
    me: Weak<RemoteModule>,
    host: Weak<AppHost>,
    tailscale: Rc<dyn TailscaleClient>,
    root: String,
    port: u16,
    listener: RefCell<Option<Rc<dyn RemoteListener>>>,
    listen_failure: RefCell<Option<ListenFailure>>,
    tailnet: RefCell<RemoteTailscale>,
    serve: RefCell<RemoteServe>,
    refreshing: RefCell<Option<Deferred<Result<RemoteStatus>>>>,
    timer: RefCell<Option<Timer>>,
    stop_listening: RefCell<Option<Unsubscribe>>,
    pair_expiry: RefCell<Option<Timer>>,
    pairing: RemotePairing,
    push: PhonePush,
}

impl RemoteModule {
    fn register(self: &Rc<Self>, host: &Rc<AppHost>) -> Result<()> {
        let me = self.clone();
        host.handle::<intents::RemoteRefresh>(async move |_| me.refresh().wait().await)?;
        let me = self.clone();
        host.handle::<intents::RemoteDeviceRemove>(async move |args| me.push.remove(&args.device_id))?;
        let me = self.clone();
        host.handle::<intents::RemotePushKey>(async move |_| Ok(RemotePushKeyReply { public_key: me.push.keys()?.public_key }))?;
        let me = self.clone();
        host.handle::<intents::RemotePushSubscribe>(async move |args| me.push.subscribe(args))?;
        let me = self.clone();
        host.handle::<intents::RemotePushTest>(async move |args| me.push.test(&args.device_id).await)?;
        let me = self.clone();
        host.handle::<intents::RemoteViewing>(async move |args| {
            me.push.set_viewing(&args.device_id, args.session_id.as_deref());
            Ok(())
        })?;
        let me = self.clone();
        host.handle::<intents::RemotePairStart>(async move |_| me.pair_start())?;
        let me = self.clone();
        host.handle::<intents::RemotePairReset>(async move |_| me.pair_reset())?;
        let me = self.clone();
        host.handle::<intents::RemoteServe>(async move |_| me.register_serve().await)?;

        let me = self.clone();
        host.cli(APP_OPERATIONS.remote_status, no_args(), async move |_: NoArgs, _| Ok(without_code(me.refresh().wait().await?)))?;
        let me = self.clone();
        host.cli(APP_OPERATIONS.remote_serve, confirm_args(), async move |args: RemoteConfirmArgs, _| {
            let target = format!("http://127.0.0.1:{}", me.open_port());
            confirm_or_preview(
                args.confirm,
                "tailscale serve 등록 — 이 맥의 https(443)를 폰 PWA 리스너로 넘긴다",
                Some(&format!(
                    "tailscale serve --bg --https=443 {target}\n이 맥의 443 에 걸린 다른 serve 설정은 덮인다. 끄려면 tailscale serve --https=443 off"
                )),
            )?;
            let reply = me.register_serve().await?;
            Ok(AppRemoteServe { ok: reply.ok, output: reply.output, status: without_code(reply.status) })
        })?;
        let me = self.clone();
        host.cli(APP_OPERATIONS.remote_pair, no_args(), async move |_: NoArgs, _| {
            let RemotePairCode { code, expires_at } = me.pair_start()?;
            Ok(AppRemotePair { code, expires_at, url: me.serve.borrow().url.clone() })
        })?;
        let me = self.clone();
        host.cli(APP_OPERATIONS.remote_pair_reset, confirm_args(), async move |args: RemoteConfirmArgs, _| {
            confirm_or_preview(args.confirm, "폰 연결을 모두 끊는다 — 연결한 기기는 새 코드로 다시 연결해야 한다", None)?;
            Ok(without_code(me.pair_reset()?))
        })
    }

    fn open_port(&self) -> i64 {
        i64::from(self.listener.borrow().as_ref().map_or(self.port, |listener| listener.port()))
    }

    fn allowed_logins(&self) -> Vec<String> {
        let settings = self.host.upgrade().map(|host| host.settings());
        let configured: Vec<String> = settings
            .iter()
            .flat_map(|settings| &settings.remote_allowed_logins)
            .map(|login| text::trim(login))
            .filter(|login| !login.is_empty())
            .map(str::to_owned)
            .collect();
        if configured.is_empty() { self.tailnet.borrow().login_name.iter().cloned().collect() } else { configured }
    }

    fn status(&self) -> Result<RemoteStatus> {
        Ok(RemoteStatus {
            listening: self.listener.borrow().is_some(),
            port: self.open_port(),
            error: self.listen_failure.borrow().as_ref().map(ListenFailure::text),
            pwa_available: pwa_available(&self.root),
            tailscale: self.tailnet.borrow().clone(),
            serve: self.serve.borrow().clone(),
            allowed_logins: self.allowed_logins(),
            devices: self.push.devices()?,
            pairing: self.pairing.current(),
        })
    }

    fn publish(&self) -> Result<()> {
        if let Some(host) = self.host.upgrade() {
            host.publish_topic::<topics::Remote>(&self.status()?);
        }
        Ok(())
    }

    fn watch_pair_expiry(&self) {
        if let Some(timer) = self.pair_expiry.take() {
            timer.clear();
        }
        let Some(expires_at) = self.pairing.current().and_then(|current| time::parse(&current.expires_at)) else { return };
        let me = self.me.clone();
        let timer = rt::set_timeout((expires_at - time::now_ms()).max(0) as u64 + 50, move || {
            let Some(module) = me.upgrade() else { return };
            module.pair_expiry.take();
            if let Err(error) = module.publish() {
                jskit::console_error!("[remote] 연결 코드 만료를 알리지 못했습니다: {error}");
            }
        });
        self.pair_expiry.replace(Some(timer));
    }

    fn admit(&self, request: &Request, upgrade: bool) -> Option<Response> {
        let Some(host) = self.host.upgrade() else { return Some(Response::empty(503)) };
        let policy = GatePolicy {
            allowed_logins: self.allowed_logins(),
            allow_localhost: host.settings().remote_allow_localhost,
            funnel_on: self.serve.borrow().funnel,
            trusted_hosts: self.tailnet.borrow().dns_name.iter().cloned().collect(),
        };
        if let Err(refused) = gate(GateInput { method: &request.method, headers: &request.headers, upgrade }, &policy) {
            return Some(plain(refused.reason, refused.status));
        }
        if !needs_pairing(request.path(), upgrade) {
            return None;
        }
        match self.pairing.authorized(header(&request.headers, "cookie").as_deref()) {
            Ok(true) => None,
            Ok(false) => {
                Some(plain(t!("This device isn't paired with the Mac yet. Create a pairing code in soguem Settings on the Mac and enter it here."), 401))
            }
            Err(error) => Some(broken(error)),
        }
    }

    fn listen(&self) {
        let Some(host) = self.host.upgrade().filter(|_| self.listener.borrow().is_none()) else { return };
        let (admitting, serving) = (self.me.clone(), self.me.clone());
        let opened = host.open_remote(RemoteListenerOptions {
            port: self.port,
            socket_path: REMOTE_SOCKET_PATH.to_owned(),
            admit: Rc::new(move |request, upgrade| match admitting.upgrade() {
                Some(module) => module.admit(request, upgrade),
                None => Some(Response::empty(503)),
            }),
            allows_topic: Rc::new(remote_allows_topic),
            allows_intent: Rc::new(remote_allows_intent),
            serve: Rc::new(move |request| match serving.upgrade() {
                Some(module) => boxed(async move { module.answer(&request).await.unwrap_or_else(broken) }),
                None => ready(Response::empty(503)),
            }),
        });
        match opened {
            Ok(listener) => {
                self.listener.replace(listener);
                self.listen_failure.take();
            }
            Err(error) => {
                self.listen_failure.replace(Some(ListenFailure { port: self.port, detail: error_message(error) }));
            }
        }
    }

    fn stop_listener(&self) {
        if let Some(listener) = self.listener.take() {
            listener.stop();
        }
    }

    async fn answer(&self, request: &Request) -> Result<Response> {
        let (path, get, post) = (request.path(), request.method == Method::GET, request.method == Method::POST);
        if path == REMOTE_PAIR_PATH && get {
            let paired = self.pairing.authorized(header(&request.headers, "cookie").as_deref())?;
            return Ok(unstored(200, &RemotePairState { paired }));
        }
        if path == REMOTE_PAIR_PATH && post {
            let args: Option<PairArgs> = body_of(request, pair_schema()).await;
            let result = args.map_or(RemotePairResult::Wrong, |args| self.pairing.redeem(text::trim(&args.code)));
            self.watch_pair_expiry();
            self.publish()?;
            let reply = json!({ "result": result });
            if result != RemotePairResult::Paired {
                return Ok(unstored(403, &reply));
            }
            return Ok(unstored(200, &reply).with("Set-Cookie", &self.pairing.cookie(secure_origin(request))?));
        }
        if path == REMOTE_PUSH_PATHS.key && get {
            return Ok(unstored(200, &RemotePushKeyReply { public_key: self.push.keys()?.public_key }));
        }
        if path == REMOTE_PUSH_PATHS.resubscribe && post {
            let Some(args) = body_of::<ResubscribeArgs>(request, resubscribe_schema()).await else {
                return Ok(Response::json(400, &json!({ "ok": false })));
            };
            let ok = self.push.resubscribe(&args.old_endpoint, args.subscription)?;
            return Ok(Response::json(if ok { 200 } else { 404 }, &json!({ "ok": ok })));
        }
        Ok(serve_pwa(&self.root, request))
    }

    pub fn refresh(self: &Rc<Self>) -> Deferred<Result<RemoteStatus>> {
        if let Some(running) = self.refreshing.borrow().clone() {
            return running;
        }
        let done = Deferred::new();
        self.refreshing.replace(Some(done.clone()));
        self.listen();
        let (me, settled) = (self.clone(), done.clone());
        rt::spawn(async move {
            let result = rt::caught(me.read_tailnet()).await.flatten();
            me.refreshing.take();
            settled.resolve(result);
        });
        done
    }

    async fn read_tailnet(&self) -> Result<RemoteStatus> {
        let tailnet = self.tailscale.status().await;
        self.tailnet.replace(tailnet);
        let serve = self.tailscale.serve_status(self.open_port()).await;
        self.serve.replace(serve);
        self.publish()?;
        self.status()
    }

    fn refresh_quietly(self: &Rc<Self>) {
        let done = self.refresh();
        rt::spawn(async move {
            if let Err(error) = done.wait().await {
                jskit::console_error!("[remote] 상태를 새로 읽지 못했습니다: {error}");
            }
        });
    }

    fn pair_start(&self) -> Result<RemotePairCode> {
        let code = self.pairing.start();
        self.watch_pair_expiry();
        self.publish()?;
        Ok(code)
    }

    fn pair_reset(&self) -> Result<RemoteStatus> {
        self.pairing.reset()?;
        self.watch_pair_expiry();
        self.stop_listener();
        self.listen();
        self.publish()?;
        self.status()
    }

    async fn register_serve(self: &Rc<Self>) -> Result<RemoteServeReply> {
        let result = self.tailscale.register_serve(self.open_port()).await;
        self.serve.replace(result.serve);
        let status = self.refresh().wait().await?;
        Ok(RemoteServeReply { ok: result.ok, output: result.output, status })
    }

    fn notify(self: &Rc<Self>, notice: &PushNotice) {
        let (me, notice) = (self.clone(), notice.clone());
        rt::spawn(async move {
            if let Err(error) = me.push.notify(&notice).await {
                jskit::console_error!("[remote] 폰에 알림을 보내지 못했습니다: {error}");
            }
        });
    }
}

fn without_code(status: RemoteStatus) -> AppRemoteStatus {
    AppRemoteStatus {
        listening: status.listening,
        port: status.port,
        error: status.error,
        pwa_available: status.pwa_available,
        tailscale: status.tailscale,
        serve: status.serve,
        allowed_logins: status.allowed_logins,
        devices: status.devices,
        pairing: status.pairing.map(|code| AppRemotePairing { expires_at: code.expires_at }),
    }
}

impl AppModule for RemoteModule {
    fn name(&self) -> &str {
        REMOTE_MODULE
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        if let Some(host) = self.host.upgrade() {
            let me = self.me.clone();
            self.stop_listening.replace(Some(host.notifier.on_session_attention(move |notice| {
                if let Some(module) = me.upgrade() {
                    module.notify(notice);
                }
            })));
        }
        self.listen();
        if let Err(error) = self.publish() {
            return ready(Err(error));
        }
        self.refresh_quietly();
        let me = self.me.clone();
        let timer = rt::set_interval(REFRESH_MS, move || {
            if let Some(module) = me.upgrade() {
                module.refresh_quietly();
            }
        });
        self.timer.replace(Some(timer));
        ready(Ok(()))
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        ready(self.publish())
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        if let Some(stop) = self.stop_listening.take() {
            stop();
        }
        if let Some(timer) = self.timer.take() {
            timer.clear();
        }
        if let Some(timer) = self.pair_expiry.take() {
            timer.clear();
        }
        self.stop_listener();
        ready(Ok(()))
    }
}
