mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::FutureExt;
use futures::channel::oneshot;
use serde_json::{Value, json};
use support::{World, intent, no_intents};
use ui_base::{ConnectionStatus, DaemonClient, Incoming, Reply, Subscription};

fn state(client: &DaemonClient, topic: &str) -> Option<Value> {
    client.state(topic).map(|value| value.value())
}

fn receive_state(client: &DaemonClient, topic: &str, rev: i64, value: Value) {
    client.receive(Incoming::State { topic: topic.into(), rev, value: value.into() });
}

fn seen_events(client: &DaemonClient, topic: &str) -> (Rc<RefCell<Vec<Value>>>, Subscription) {
    let seen = Rc::new(RefCell::new(Vec::new()));
    let sink = seen.clone();
    let held = client.on_event(topic, move |value| sink.borrow_mut().push(value.value()));
    (seen, held)
}

fn counter(client: &DaemonClient, topic: &str) -> (Rc<Cell<u32>>, Subscription) {
    let calls = Rc::new(Cell::new(0));
    let sink = calls.clone();
    let held = client.subscribe(topic, move || sink.set(sink.get() + 1));
    (calls, held)
}

#[test]
fn 상태_주제의_최신_값을_들고_있다가_구독자에게_알린다() {
    let world = World::new();
    let (server, client) = world.pair(no_intents());
    let (calls, _held) = counter(&client, "tasks");
    server.publish("tasks", json!([1]));
    world.until("state", || client.state("tasks").is_some());
    assert_eq!(state(&client, "tasks"), Some(json!([1])));
    assert!(calls.get() > 0);
}

#[test]
fn 상태_늦게_도착한_옛_rev_는_버린다() {
    let world = World::new();
    let (_server, client) = world.pair(no_intents());
    receive_state(&client, "x", 5, json!("새 값"));
    receive_state(&client, "x", 4, json!("옛 값"));
    assert_eq!(state(&client, "x"), Some(json!("새 값")));
}

#[test]
fn 상태_다시_붙으면_rev_가_처음부터라도_서버_값을_받는다() {
    let world = World::new();
    let (_server, client) = world.pair(no_intents());
    receive_state(&client, "x", 9, json!("옛 데몬"));
    client.reset_revisions();
    receive_state(&client, "x", 1, json!("새 데몬"));
    assert_eq!(state(&client, "x"), Some(json!("새 데몬")));
}

#[test]
fn 상태_구독을_풀면_더_알리지_않는다() {
    let world = World::new();
    let (_server, client) = world.pair(no_intents());
    let (calls, held) = counter(&client, "x");
    receive_state(&client, "x", 1, json!(1));
    held.stop();
    receive_state(&client, "x", 2, json!(2));
    assert_eq!(calls.get(), 1);
}

#[test]
fn 상태_사건은_보관하지_않고_듣는_쪽에만_넘긴다() {
    let world = World::new();
    let (server, client) = world.pair(no_intents());
    let (seen, _held) = seen_events(&client, "delta");
    world.until("open", || client.status() == ConnectionStatus::Open);
    server.emit("delta", json!({ "text": "a" }));
    world.until("event", || seen.borrow().len() == 1);
    assert_eq!(*seen.borrow(), [json!({ "text": "a" })]);
    assert!(client.state("delta").is_none());
}

#[test]
fn 접속_같은_자리에_두_번_붙어도_소켓은_하나다_사건을_한_번만_넘긴다() {
    let world = World::new();
    let (server, client) = world.pair(no_intents());
    client.connect(server.endpoint());
    let (seen, _held) = seen_events(&client, "notification");
    world.until("open", || client.status() == ConnectionStatus::Open);
    server.emit("notification", json!({ "title": "응답 완료" }));
    world.until("event", || !seen.borrow().is_empty());
    world.run_for(50);
    assert_eq!(seen.borrow().len(), 1);
}

#[test]
fn 접속_자리가_바뀌면_앞의_소켓을_닫고_새_자리의_사건만_받는다() {
    let world = World::new();
    let (first, client) = world.pair(no_intents());
    world.until("open", || client.status() == ConnectionStatus::Open);
    let second = world.server(no_intents());
    client.connect(second.endpoint());
    let (seen, _held) = seen_events(&client, "delta");
    world.until("open again", || client.status() == ConnectionStatus::Open);
    world.run_for(50);
    first.emit("delta", json!("옛 데몬"));
    second.emit("delta", json!("새 데몬"));
    world.until("event", || !seen.borrow().is_empty());
    world.run_for(50);
    assert_eq!(*seen.borrow(), [json!("새 데몬")]);
}

#[test]
fn 의도_답이_오면_값으로_풀린다() {
    let world = World::new();
    let (_server, client) = world.pair(intent("ping", |args| async move { Ok(json!({ "echo": args })) }));
    let reply = world.wait(client.intent("ping", json!({ "n": 1 }), None)).unwrap();
    assert_eq!(reply.value(), json!({ "echo": { "n": 1 } }));
}

#[test]
fn 의도_실패한_의도는_데몬의_메시지로_던진다() {
    let world = World::new();
    let (_server, client) = world.pair(intent("boom", |_| async { Err("실패했습니다".to_owned()) }));
    let error = world.wait(client.intent("boom", json!({}), None)).unwrap_err();
    assert_eq!(error.to_string(), "실패했습니다");
}

#[test]
fn 의도_같은_키의_의도가_진행_중이면_둘째는_보내지_않고_같은_약속을_돌려준다() {
    let world = World::new();
    let runs = Rc::new(Cell::new(0));
    let (count, clock) = (runs.clone(), world.clone());
    let (_server, client) = world.pair(intent("card.approve", move |_| {
        count.set(count.get() + 1);
        clock.sleep(50).map(|()| Ok(json!("ok")))
    }));
    let first = client.intent("card.approve", json!({ "id": "c1" }), Some("card:c1"));
    let second = client.intent("card.approve", json!({ "id": "c1" }), Some("card:c1"));
    assert!(first.is(&second));
    assert!(client.is_pending("card:c1"));
    let (first, second) = world.wait(futures::future::join(first, second));
    assert_eq!([first.unwrap().value(), second.unwrap().value()], [json!("ok"), json!("ok")]);
    assert_eq!(runs.get(), 1);
    assert!(!client.is_pending("card:c1"));
}

#[test]
fn 의도_접속_전에_보낸_의도는_붙은_뒤에_나간다() {
    let world = World::new();
    let server = world.server(intent("ping", |_| async { Ok(json!("pong")) }));
    let client = world.client();
    let reply = client.intent("ping", json!({}), None);
    client.connect(server.endpoint());
    assert_eq!(world.wait(reply).unwrap().value(), json!("pong"));
}

#[test]
fn 의도_끊겼다_붙으면_답을_못_받은_의도를_같은_id_로_다시_보낸다_실행은_한_번이다() {
    let world = World::new();
    let runs = Rc::new(Cell::new(0));
    let (release, gate) = oneshot::channel::<()>();
    let gate = gate.shared();
    let count = runs.clone();
    let (_server, client) = world.pair(intent("slow", move |_| {
        count.set(count.get() + 1);
        let (count, gate) = (count.clone(), gate.clone());
        async move {
            gate.await.map_err(|error| error.to_string())?;
            Ok(json!(count.get()))
        }
    }));
    let reply = client.intent("slow", json!({}), None);
    world.until("첫 실행", || runs.get() == 1);
    client.drop_connection();
    world.until("끊김", || client.status() == ConnectionStatus::Down);
    world.until("재접속", || client.status() == ConnectionStatus::Open);
    release.send(()).unwrap();
    assert_eq!(world.wait(reply).unwrap().value(), json!(1));
    assert_eq!(runs.get(), 1);
}

#[test]
fn 접속_스트림_주소는_이름과_값을_인코딩하고_토큰을_끝에_붙인다() {
    let world = World::new();
    let (_server, client) = world.pair(no_intents());
    assert_eq!(
        client.stream_url("a b/c", &[("path", "x y&z"), ("token", "가짜")]).as_deref(),
        Some("ws://127.0.0.1:4000/stream/a%20b%2Fc?path=x+y%26z&token=t")
    );
}

#[test]
fn 앞에_끼운_답이_서버보다_먼저_인텐트에_답한다() {
    let world = World::new();
    let (_server, client) = world.pair(intent("ping", |_| async { Ok(json!("server")) }));
    client.answer_intents_with(|name, args| (name == "fake").then(|| Reply::settled(Ok(args.clone().into()))));
    assert_eq!(world.wait(client.intent("fake", json!({ "n": 1 }), Some("k"))).unwrap().value(), json!({ "n": 1 }));
    assert!(!client.is_pending("k"));
    client.answer_intents_with(|name, _| (name == "fake").then(|| Reply::settled(Ok(json!("newer").into()))));
    assert_eq!(world.wait(client.intent("fake", json!({}), None)).unwrap().value(), json!("newer"));
    assert_eq!(world.wait(client.intent("ping", json!({}), None)).unwrap().value(), json!("server"));
}

#[test]
fn 계속_두는_구독은_붙든_것을_놓지_않는다() {
    let held = Rc::new(());
    let subscribe = || {
        let held = held.clone();
        Subscription::new(move || drop(held))
    };
    subscribe().stop();
    assert_eq!(Rc::strong_count(&held), 1);
    subscribe().keep();
    assert_eq!(Rc::strong_count(&held), 2);
}
