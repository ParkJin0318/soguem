use std::rc::Rc;

use indexmap::IndexMap;
use jskit::regex::RegexExt;
use jskit::rt::{LocalFuture, boxed};
use jskit::{Value, json, re, text};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning, sys};
use shared_base::t;
use shared_protocol::{RemotePhone, RemoteServe, RemoteTailscale};
use shared_session::json_value::{jbool, jget, jobj, jstr, jstrings};

const TIMEOUT_SECONDS: f64 = 15.0;

const CANDIDATES: [&str; 3] = ["/Applications/Tailscale.app/Contents/MacOS/Tailscale", "/opt/homebrew/bin/tailscale", "/usr/local/bin/tailscale"];

const SCUTIL: &str = "/usr/sbin/scutil";

const PHONE_OS: [&str; 2] = ["iOS", "android"];

const ERROR_TEXT_LIMIT: i64 = 300;

pub fn parse_status(json: Option<&Value>) -> RemoteTailscale {
    let backend_state = jstr(jget(json, &["BackendState"]));
    let dns = jstr(jget(json, &["Self", "DNSName"])).map(|name| name.strip_suffix('.').unwrap_or(name)).filter(|name| !name.is_empty());
    let user_id = jget(json, &["Self", "UserID"]).map(json::display);
    let login = user_id.as_deref().and_then(|id| jstr(jget(json, &["User", id, "LoginName"])));
    let owned = |peer: &&Value| {
        jstr(jget(*peer, &["OS"])).is_some_and(|os| PHONE_OS.contains(&os)) && user_id.is_some() && jget(*peer, &["UserID"]).map(json::display) == user_id
    };
    let phones = jobj(jget(json, &["Peer"])).into_iter().flat_map(|peers| peers.values()).filter(owned);
    RemoteTailscale {
        installed: false,
        logged_in: backend_state == Some("Running"),
        dns_name: dns.map(str::to_owned),
        login_name: login.map(str::to_owned),
        https_enabled: !jstrings(jget(json, &["CertDomains"])).is_empty(),
        phones: phones
            .map(|peer| RemotePhone {
                name: jstr(jget(peer, &["HostName"])).or_else(|| jstr(jget(peer, &["OS"]))).map_or_else(|| t!("Phone"), str::to_owned),
                online: jbool(jget(peer, &["Online"])) == Some(true),
            })
            .collect(),
        error: None,
    }
}

pub fn tunnel_is_down(vpn_list: &str) -> bool {
    let mut tunnels = vpn_list.split('\n').filter(|line| line.contains("[VPN:io.tailscale.ipn.")).peekable();
    tunnels.peek().is_some() && !tunnels.any(|line| line.contains("(Connected)"))
}

pub fn parse_serve_status(json: Option<&Value>, port: i64) -> RemoteServe {
    let entries = |json: Option<&Value>| jobj(json).cloned().unwrap_or_default();
    let funnel = entries(jget(json, &["AllowFunnel"])).values().any(|value| jbool(value) == Some(true));
    let mut url = None;
    for (host_port, site) in entries(jget(json, &["Web"])) {
        for handler in entries(jget(&site, &["Handlers"])).values() {
            let proxy = jstr(jget(handler, &["Proxy"])).unwrap_or_default();
            if !re!(r"^(http://)?(127\.0\.0\.1|localhost):[0-9]+/?$").test(proxy) || !proxy.contains(&format!(":{port}")) {
                continue;
            }
            let mut parts = host_port.split(':');
            let host = parts.next().unwrap_or_default();
            url = Some(match parts.next() {
                None | Some("443") => format!("https://{host}"),
                Some(serve_port) => format!("https://{host}:{serve_port}"),
            });
        }
    }
    RemoteServe { configured: url.is_some(), funnel, url }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RegisteredServe {
    pub ok: bool,
    pub output: String,
    pub serve: RemoteServe,
}

pub trait TailscaleClient {
    fn status(&self) -> LocalFuture<RemoteTailscale>;
    fn serve_status(&self, port: i64) -> LocalFuture<RemoteServe>;
    fn register_serve(&self, port: i64) -> LocalFuture<RegisteredServe>;
}

#[derive(Clone)]
pub struct Tailscale {
    runner: Rc<dyn ProcessRunning>,
    exists: Rc<dyn Fn(&str) -> bool>,
    path_env: Rc<dyn Fn() -> Option<String>>,
    candidates: Vec<String>,
}

impl Tailscale {
    pub fn new(runner: Rc<dyn ProcessRunning>) -> Tailscale {
        Tailscale { runner, exists: Rc::new(sys::exists), path_env: Rc::new(|| sys::env("PATH")), candidates: CANDIDATES.map(str::to_owned).to_vec() }
    }

    pub fn exists(self, exists: impl Fn(&str) -> bool + 'static) -> Tailscale {
        Tailscale { exists: Rc::new(exists), ..self }
    }

    pub fn path_env(self, path_env: impl Fn() -> Option<String> + 'static) -> Tailscale {
        Tailscale { path_env: Rc::new(path_env), ..self }
    }

    pub fn candidates(self, candidates: &[&str]) -> Tailscale {
        Tailscale { candidates: candidates.iter().map(|path| (*path).to_owned()).collect(), ..self }
    }

    pub fn binary(&self) -> Option<String> {
        let path = (self.path_env)().unwrap_or_default();
        let from_path = path.split(':').filter(|directory| !directory.is_empty()).map(|directory| format!("{directory}/tailscale"));
        self.candidates.iter().cloned().chain(from_path).find(|candidate| (self.exists)(candidate))
    }

    async fn read_status(&self) -> RemoteTailscale {
        let Some(binary) = self.binary() else { return RemoteTailscale::default() };
        let unread = |error: String| RemoteTailscale { installed: true, error: Some(error), ..RemoteTailscale::default() };
        if self.tunnel_down().await {
            return unread(t!("Tailscale isn't connected."));
        }
        let result = self.call(&binary, &["status", "--json"]).await;
        let Some(json) = json::parse(&result.stdout) else {
            let said = if result.stderr.is_empty() { &result.stdout } else { &result.stderr };
            let reason = text::slice(text::trim(said), 0, ERROR_TEXT_LIMIT);
            return unread(if reason.is_empty() { t!("Couldn't read tailscale status.") } else { reason.to_owned() });
        };
        RemoteTailscale { installed: true, ..parse_status(Some(&json)) }
    }

    async fn read_serve_status(&self, port: i64) -> RemoteServe {
        let Some(binary) = self.binary() else { return RemoteServe::default() };
        if self.tunnel_down().await {
            return RemoteServe::default();
        }
        let result = self.call(&binary, &["serve", "status", "--json"]).await;
        parse_serve_status(json::parse(&result.stdout).as_ref(), port)
    }

    async fn serve(&self, port: i64) -> RegisteredServe {
        let refused = |output: String| RegisteredServe { ok: false, output, serve: RemoteServe::default() };
        let Some(binary) = self.binary() else { return refused(t!("Tailscale isn't installed.")) };
        if self.tunnel_down().await {
            return refused(t!("Tailscale isn't connected."));
        }
        let result = self.call(&binary, &["serve", "--bg", "--https=443", &format!("http://127.0.0.1:{port}")]).await;
        let serve = self.read_serve_status(port).await;
        RegisteredServe { ok: result.exit_code == 0 && serve.configured, output: text::trim(&format!("{}{}", result.stdout, result.stderr)).to_owned(), serve }
    }

    async fn tunnel_down(&self) -> bool {
        tunnel_is_down(&self.call(SCUTIL, &["--nc", "list"]).await.stdout)
    }

    async fn call(&self, binary: &str, args: &[&str]) -> ProcessResult {
        let options = ProcessRunOptions {
            environment: Some(IndexMap::from([("TAILSCALE_BE_CLI".to_owned(), "1".to_owned())])),
            timeout: Some(TIMEOUT_SECONDS),
            ..ProcessRunOptions::default()
        };
        self.runner.run(binary, args, options).await.unwrap_or_else(|error| ProcessResult {
            exit_code: 127,
            stderr: error.message(),
            ..ProcessResult::default()
        })
    }
}

impl TailscaleClient for Tailscale {
    fn status(&self) -> LocalFuture<RemoteTailscale> {
        let me = self.clone();
        boxed(async move { me.read_status().await })
    }

    fn serve_status(&self, port: i64) -> LocalFuture<RemoteServe> {
        let me = self.clone();
        boxed(async move { me.read_serve_status(port).await })
    }

    fn register_serve(&self, port: i64) -> LocalFuture<RegisteredServe> {
        let me = self.clone();
        boxed(async move { me.serve(port).await })
    }
}
