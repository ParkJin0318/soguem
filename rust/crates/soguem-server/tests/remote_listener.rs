#[path = "support/daemon.rs"]
mod daemon;
mod support;

use std::cell::Cell;
use std::rc::Rc;

use daemon::{Client, counting};
use httpkit::{FetchRequest, Request, Response, fetch};
use jskit::rt::ready;
use jskit::{Result, Value, value};
use server_host::{HostServer, IntentHandler, RemoteListener, RemoteListenerOptions};
use soguem_server::server::{DaemonServer, DaemonServerOptions};
use support::{matches, run};

struct Phone {
    server: Rc<DaemonServer>,
    listener: Rc<dyn RemoteListener>,
}

impl Drop for Phone {
    fn drop(&mut self) {
        self.listener.stop();
        self.server.stop();
    }
}

fn everything(port: u16, page: &'static str) -> RemoteListenerOptions {
    RemoteListenerOptions {
        port,
        socket_path: "/api/stream".to_owned(),
        admit: Rc::new(|_, _| None),
        allows_topic: Rc::new(|_| true),
        allows_intent: Rc::new(|_| true),
        serve: Rc::new(move |_| ready(Response::text(200, page))),
    }
}

fn start_admitting(intents: Vec<(&str, IntentHandler)>, admit: Rc<dyn Fn(&Request, bool) -> Option<Response>>) -> Phone {
    let intents = intents.into_iter().map(|(name, handler)| (name.to_owned(), handler)).collect();
    let server = DaemonServer::new(DaemonServerOptions { intents, ..DaemonServerOptions::new("secret") }).unwrap();
    let options = RemoteListenerOptions {
        admit,
        allows_topic: Rc::new(|topic| topic.starts_with("session")),
        allows_intent: Rc::new(|name| name.starts_with("session.")),
        ..everything(0, "pwa")
    };
    let listener = server.open_remote(options).unwrap().unwrap();
    Phone { server, listener }
}

fn start(intents: Vec<(&str, IntentHandler)>) -> Phone {
    start_admitting(intents, Rc::new(|_, _| None))
}

impl Phone {
    async fn connect(&self) -> Client {
        Client::open(&format!("ws://127.0.0.1:{}/api/stream", self.listener.port())).await
    }
}

fn topics(messages: &[Value]) -> Vec<String> {
    messages.iter().filter_map(|message| message["topic"].as_str().map(str::to_owned)).collect()
}

fn asking(id: &str, name: &str) -> Value {
    value!({ "type": "intent", "id": id, "name": name, "args": {} })
}

async fn page(port: u16, path: &str) -> String {
    fetch(FetchRequest::get(format!("http://127.0.0.1:{port}{path}"))).await.unwrap().text().await.unwrap()
}

#[test]
fn 토큰_없이_붙고_고른_주제만_받는다_붙을_때의_최신_값도_그_뒤의_발행도() {
    run(async {
        let up = start(vec![]);
        up.server.publish("session:a", &value!({ "title": "a" }));
        up.server.publish("settings", &value!({ "secret": "ics" }));
        let phone = up.connect().await;
        up.server.publish("sessions.list", &[1]);
        up.server.emit("session.items:a", &value!({ "seq": 1 }));
        up.server.emit("notification", &value!({ "title": "x" }));
        phone.wait_for(|all| topics(all).contains(&"session.items:a".to_owned())).await;
        assert_eq!(topics(&phone.received()), ["session:a", "sessions.list", "session.items:a"]);
        phone.close();
    });
}

#[test]
fn 고르지_않은_의도는_실행하지_않고_오류로_답한다() {
    run(async {
        let saved = Rc::new(Cell::new(0));
        let up = start(vec![("settings.save", counting(&saved, |_| Value::Null))]);
        let phone = up.connect().await;
        phone.send(asking("1", "settings.save"));
        phone.wait_kind("reply", 1).await;
        matches(&phone.of("reply")[0], value!({ "id": "1", "ok": false }));
        assert_eq!(saved.get(), 0);
        phone.close();
    });
}

#[test]
fn 고른_의도는_화면과_같은_핸들러로_돌고_같은_id_라도_화면의_답과_섞이지_않는다() {
    run(async {
        let calls = Rc::new(Cell::new(0));
        let up = start(vec![("session.ping", counting(&calls, |call| value!(call)))]);
        let screen = Client::screen(up.server.port()).await;
        let phone = up.connect().await;
        screen.send(asking("same", "session.ping"));
        screen.wait_kind("reply", 1).await;
        phone.send(asking("same", "session.ping"));
        phone.wait_kind("reply", 1).await;
        matches(&screen.of("reply")[0], value!({ "id": "same", "ok": true, "value": 1 }));
        matches(&phone.of("reply")[0], value!({ "id": "same", "ok": true, "value": 2 }));
        screen.close();
        phone.close();
    });
}

#[test]
fn admit_이_막으면_그_답을_돌려주고_업그레이드하지_않는다() {
    run(async {
        let up = start_admitting(vec![], Rc::new(|_, _| Some(Response::text(403, "no"))));
        let response = fetch(FetchRequest::get(format!("http://127.0.0.1:{}/api/stream", up.listener.port()))).await.unwrap();
        assert_eq!(response.status, 403);
    });
}

#[test]
fn 소켓_밖의_길은_serve_가_답한다() {
    run(async {
        let up = start(vec![]);
        assert_eq!(page(up.listener.port(), "/index.html").await, "pwa");
    });
}

#[test]
fn 닫으면_포트를_놓아_같은_포트로_다시_열_수_있다() {
    run(async {
        let up = start(vec![]);
        let port = up.listener.port();
        up.listener.stop();
        let again = up.server.open_remote(everything(port, "again")).unwrap().unwrap();
        assert_eq!(page(port, "/").await, "again");
        again.stop();
    });
}

#[test]
fn 포트를_다른_리스너가_쥐고_있으면_던진다() {
    run(async {
        let up = start(vec![]);
        let taken: Result<_> = up.server.open_remote(everything(up.listener.port(), ""));
        assert!(taken.is_err());
    });
}
