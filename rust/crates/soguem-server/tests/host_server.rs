#[path = "support/daemon.rs"]
mod daemon;
mod support;

use daemon::Client;
use jskit::value;
use serde::Deserialize;
use server_data::LocalStore;
use server_host::{AppHost, AppHostInit, BaseServices};
use soguem_server::server::{DaemonServer, DaemonServerOptions};
use support::run;
use zodlite::{number, object, shape};

#[derive(Deserialize)]
struct Add {
    n: f64,
}

#[test]
fn 실제_서버에서는_검증_실패가_reply_오류로_돌아간다() {
    run(async {
        let server = DaemonServer::new(DaemonServerOptions::new("secret")).unwrap();
        let init = AppHostInit::new(server.clone(), LocalStore::temporary().unwrap(), |_| {
            Ok(BaseServices { packs_root: "/packs".to_owned(), ..BaseServices::default() })
        });
        let host = AppHost::new(init).unwrap();
        host.intent("t.add", object(shape! { "n": number() }), async |args: Add| Ok(args.n + 1.0)).unwrap();
        let client = Client::screen(server.port()).await;
        client.send(value!({ "type": "intent", "id": "1", "name": "t.add", "args": { "n": "x" } }));
        client.send(value!({ "type": "intent", "id": "2", "name": "t.add", "args": { "n": 1 } }));
        client.wait_kind("reply", 2).await;
        client.close();
        let replies = client.of("reply");
        let by_id = |id: &str| replies.iter().find(|reply| reply["id"] == id).unwrap().clone();
        assert_eq!(by_id("1")["ok"], value!(false));
        assert!(by_id("1")["error"].as_str().unwrap().contains("잘못된 인자입니다 (t.add)"));
        assert_eq!(by_id("2"), value!({ "type": "reply", "id": "2", "ok": true, "value": 2 }));
        server.stop();
    });
}
