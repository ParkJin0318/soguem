mod support;

use std::rc::Rc;

use feature_remote::{RemoteOptions, install};
use jskit::regex::RegexExt;
use jskit::{Result, rt, time};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use server_data::LocalStore;
use server_host::testing::FakeServer;
use server_host::{AppHost, AppHostInit, BaseServices};
use shared_protocol::{IntegrationSettings, REMOTE_PAIR_CODE, intents};
use soguem_tools::{APP_OPERATIONS, AppRemotePair, AppRemotePairing, AppRemoteServe, AppRemoteStatus};
use support::{FakeTailscale, URL, korean};

struct Made {
    host: Rc<AppHost>,
    server: Rc<FakeServer>,
    tailscale: Rc<FakeTailscale>,
}

fn make() -> Made {
    korean();
    let server = FakeServer::new();
    let init = AppHostInit {
        default_settings: Rc::new(|| IntegrationSettings { modules: vec!["remote".to_owned()], ..IntegrationSettings::default() }),
        ..AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), |_| Ok(BaseServices::default()))
    };
    let host = AppHost::new(init).unwrap();
    let tailscale = FakeTailscale::logged_in();
    let options = RemoteOptions { tailscale: Some(tailscale.clone()), pwa_root: Some("/nonexistent".to_owned()), ..RemoteOptions::default() };
    host.r#use(install(&host, options).unwrap()).unwrap();
    Made { host, server, tailscale }
}

impl Made {
    async fn call(&self, name: &str, args: Value) -> Result<Value> {
        self.host.call_cli(name, Some(args), None).await
    }

    async fn ask<T: DeserializeOwned>(&self, name: &str, args: Value) -> T {
        serde_json::from_value(self.call(name, args).await.unwrap()).unwrap()
    }

    async fn refused(&self, name: &str) -> String {
        self.call(name, json!({})).await.unwrap_err().message()
    }
}

#[test]
fn pair_는_앱의_연결_코드와_같은_코드를_만들고_status_는_코드_없이_만료_시각만_싣는다() {
    rt::run(async {
        let made = make();
        let paired: AppRemotePair = made.ask(APP_OPERATIONS.remote_pair, json!({})).await;
        assert!(REMOTE_PAIR_CODE.test(&paired.code), "{}", paired.code);
        assert!(time::parse(&paired.expires_at).unwrap() > time::now_ms());
        assert_eq!(paired.url, None);

        let raw = made.call(APP_OPERATIONS.remote_status, json!({})).await.unwrap();
        assert!(!raw.to_string().contains(&paired.code));
        let status: AppRemoteStatus = serde_json::from_value(raw).unwrap();
        assert_eq!(status.pairing, Some(AppRemotePairing { expires_at: paired.expires_at }));
        assert_eq!(status.allowed_logins, ["me@example.com"]);

        let reset = made.server.ask::<intents::RemotePairReset>(&Default::default()).await.unwrap();
        assert_eq!(reset.pairing, None);
    });
}

#[test]
fn serve_는_confirm_없이는_미리_보기만_하고_tailscale_을_건드리지_않는다() {
    rt::run(async {
        let made = make();
        let refused = made.refused(APP_OPERATIONS.remote_serve).await;
        assert!(refused.contains("dry-run: tailscale serve 등록"), "{refused}");
        assert_eq!(made.tailscale.served.get(), 0);

        let served: AppRemoteServe = made.ask(APP_OPERATIONS.remote_serve, json!({ "confirm": true })).await;
        assert_eq!(made.tailscale.served.get(), 1);
        assert!(served.ok && served.status.serve.configured);
        assert_eq!(served.status.serve.url.as_deref(), Some(URL));
        assert_eq!(made.ask::<AppRemotePair>(APP_OPERATIONS.remote_pair, json!({})).await.url.as_deref(), Some(URL));
    });
}

#[test]
fn pair_reset_도_confirm_이_있어야_연결을_끊는다() {
    rt::run(async {
        let made = make();
        made.call(APP_OPERATIONS.remote_pair, json!({})).await.unwrap();
        let refused = made.refused(APP_OPERATIONS.remote_pair_reset).await;
        assert!(refused.contains("dry-run: 폰 연결을 모두 끊는다"), "{refused}");
        assert!(made.ask::<AppRemoteStatus>(APP_OPERATIONS.remote_status, json!({})).await.pairing.is_some());
        let reset: AppRemoteStatus = made.ask(APP_OPERATIONS.remote_pair_reset, json!({ "confirm": true })).await;
        assert_eq!(reset.pairing, None);
    });
}
