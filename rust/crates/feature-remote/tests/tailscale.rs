mod support;

use std::cell::RefCell;
use std::rc::Rc;

use feature_remote::{Tailscale, TailscaleClient, parse_serve_status, parse_status, tunnel_is_down};
use jskit::Result;
use jskit::rt::{self, LocalFuture, ready};
use serde_json::{Value, json};
use server_data::{ProcessResult, ProcessRunOptions, ProcessRunning};
use shared_protocol::{RemotePhone, RemoteServe, RemoteTailscale};
use support::korean;

const NOT_CONNECTED: &str = "Tailscale 이 연결돼 있지 않습니다.";

fn status() -> Value {
    json!({
        "BackendState": "Running",
        "Self": { "DNSName": "mac.tail1234.ts.net.", "UserID": 7 },
        "User": { "7": { "LoginName": "me@example.com" }, "9": { "LoginName": "colleague@example.com" } },
        "CertDomains": ["mac.tail1234.ts.net"],
        "Peer": {
            "a": { "OS": "iOS", "HostName": "iPhone", "UserID": 7, "Online": true },
            "b": { "OS": "iOS", "HostName": "colleague-phone", "UserID": 9, "Online": true },
            "c": { "OS": "linux", "HostName": "server", "UserID": 7, "Online": true },
        },
    })
}

#[test]
fn 로그인_magicdns_이름_https_와_이_맥_소유자의_폰만_센다() {
    let expected = RemoteTailscale {
        installed: false,
        logged_in: true,
        dns_name: Some("mac.tail1234.ts.net".to_owned()),
        login_name: Some("me@example.com".to_owned()),
        https_enabled: true,
        phones: vec![RemotePhone { name: "iPhone".to_owned(), online: true }],
        error: None,
    };
    assert_eq!(parse_status(Some(&status())), expected);
}

#[test]
fn serve_가_이_포트로_프록시하면_pwa_주소를_낸다_443_은_포트를_붙이지_않는다() {
    let json = json!({ "Web": { "mac.tail1234.ts.net:443": { "Handlers": { "/": { "Proxy": "http://127.0.0.1:47615" } } } } });
    let expected = RemoteServe { configured: true, funnel: false, url: Some("https://mac.tail1234.ts.net".to_owned()) };
    assert_eq!(parse_serve_status(Some(&json), 47615), expected);
    assert_eq!(parse_serve_status(Some(&json), 5173), RemoteServe::default());
}

#[test]
fn funnel_이_하나라도_켜져_있으면_알린다() {
    assert!(parse_serve_status(Some(&json!({ "AllowFunnel": { "mac.tail1234.ts.net:443": true } })), 47615).funnel);
}

fn vpn(state: &str) -> String {
    format!(
        "Available network connection services in the current set (*=enabled):\n* ({state})      3A869AF2-14CC-45D9-88B1-A865504838A6 VPN (io.tailscale.ipn.macos) \"Tailscale\"                      [VPN:io.tailscale.ipn.macos]\n"
    )
}

#[test]
fn 앱의_vpn_이_연결되기_전이면_내려간_것으로_본다() {
    assert!(!tunnel_is_down(&vpn("Connected")));
    for state in ["Connecting", "Disconnected", "Disconnecting"] {
        assert!(tunnel_is_down(&vpn(state)), "{state}");
    }
}

#[test]
fn 앱의_vpn_이_목록에_없으면_tailscaled_만_쓰는_맥_막지_않는다() {
    assert!(!tunnel_is_down(""));
    assert!(!tunnel_is_down("* (Disconnected)  X VPN (com.example.vpn) \"Work\" [VPN:com.example.vpn]"));
}

struct Call {
    args: Vec<String>,
    environment: Option<Vec<(String, String)>>,
}

struct Runner {
    stdout: String,
    vpn_list: String,
    calls: RefCell<Vec<Call>>,
}

impl ProcessRunning for Runner {
    fn run(&self, executable: &str, args: &[&str], options: ProcessRunOptions) -> LocalFuture<Result<ProcessResult>> {
        let answer = |stdout: &str| ready(Ok(ProcessResult { stdout: stdout.to_owned(), ..ProcessResult::default() }));
        if executable == "/usr/sbin/scutil" {
            return answer(&self.vpn_list);
        }
        self.calls.borrow_mut().push(Call {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            environment: options.environment.map(|environment| environment.into_iter().collect()),
        });
        answer(&self.stdout)
    }
}

fn runner(stdout: &str, state: &str) -> Rc<Runner> {
    korean();
    Rc::new(Runner { stdout: stdout.to_owned(), vpn_list: vpn(state), calls: RefCell::default() })
}

fn tailscale(runner: &Rc<Runner>, exists: impl Fn(&str) -> bool + 'static) -> Tailscale {
    Tailscale::new(runner.clone()).exists(exists).path_env(|| Some(String::new()))
}

#[test]
fn 설치되지_않았으면_부르지_않고_없다고_답한다() {
    rt::run(async {
        let run = runner("{}", "Connected");
        assert_eq!(tailscale(&run, |_| false).status().await, RemoteTailscale::default());
        assert!(run.calls.borrow().is_empty());
    });
}

#[test]
fn cli_로_뜨게_tailscale_be_cli_를_넘긴다_launchd_가_띄운_서버에는_term_이_없다() {
    rt::run(async {
        let run = runner(&status().to_string(), "Connected");
        let read = tailscale(&run, |path| path == "/opt/homebrew/bin/tailscale").status().await;
        assert!(read.installed && read.logged_in);
        let calls = run.calls.borrow();
        assert_eq!(calls[0].args, ["status", "--json"]);
        assert_eq!(calls[0].environment, Some(vec![("TAILSCALE_BE_CLI".to_owned(), "1".to_owned())]));
    });
}

#[test]
fn 터널이_붙기_전에는_cli_를_한_번도_부르지_않는다_부르면_tailscale_이_꺼진다() {
    rt::run(async {
        let run = runner(&status().to_string(), "Connecting");
        let tailscale = tailscale(&run, |_| true);
        let read = tailscale.status().await;
        assert_eq!((read.installed, read.logged_in, read.error.as_deref()), (true, false, Some(NOT_CONNECTED)));
        assert_eq!(tailscale.serve_status(47615).await, RemoteServe::default());
        let served = tailscale.register_serve(47615).await;
        assert_eq!((served.ok, served.output.as_str()), (false, NOT_CONNECTED));
        assert!(run.calls.borrow().is_empty());
    });
}

#[test]
fn status_가_json_이_아니면_그_글을_까닭으로_싣는다() {
    rt::run(async {
        let read = tailscale(&runner("not json", "Connected"), |_| true).status().await;
        assert_eq!((read.installed, read.logged_in, read.error.as_deref()), (true, false, Some("not json")));
    });
}
