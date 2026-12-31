#[path = "support/daemon.rs"]
mod daemon;
mod support;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use daemon::{Client, Inbox, answering, counting, of_kind, until};
use httpkit::{Bytes, FetchRequest, FetchResponse, SocketOptions, connect_socket, fetch};
use indexmap::IndexMap;
use jskit::rt::{self, LocalFuture, boxed, ready};
use jskit::{Result, Value, err, value};
use server_host::{HostServer, IntentHandler, StreamPeer, StreamSession};
use shared_protocol::{AuthError, CLI_CALL_HEADERS, CLI_PROTOCOL, CLI_PROTOCOL_HEADER, CLI_STREAM_TYPE, DryRunAbort};
use soguem_server::server::{DaemonServer, DaemonServerOptions};
use support::{matches, run};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

type Intents = Vec<(&'static str, IntentHandler)>;

fn options(intents: Intents) -> DaemonServerOptions {
    let intents = intents.into_iter().map(|(name, handler)| (name.to_owned(), handler)).collect();
    DaemonServerOptions { intents, ..DaemonServerOptions::new("secret") }
}

struct Started(Rc<DaemonServer>);

impl std::ops::Deref for Started {
    type Target = Rc<DaemonServer>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        self.0.stop();
    }
}

fn open(options: DaemonServerOptions) -> Started {
    Started(DaemonServer::new(options).unwrap())
}

fn start(intents: Intents) -> Started {
    open(options(intents))
}

async fn status(server: &DaemonServer, path: &str) -> u16 {
    fetch(FetchRequest::get(format!("http://127.0.0.1:{}{path}", server.port()))).await.unwrap().status
}

async fn connect(server: &DaemonServer) -> Client {
    Client::screen(server.port()).await
}

mod 접속_인증 {
    use super::*;

    #[test]
    fn 토큰이_틀리면_401_이고_업그레이드하지_않는다() {
        run(async {
            let server = start(vec![]);
            assert_eq!(status(&server, "/?token=wrong").await, 401);
        });
    }

    #[test]
    fn 토큰이_없으면_401() {
        run(async {
            let server = start(vec![]);
            assert_eq!(status(&server, "/").await, 401);
        });
    }

    #[test]
    fn 토큰이_맞으면_붙는다() {
        run(async {
            let server = start(vec![]);
            let client = connect(&server).await;
            assert!(client.ws.is_open());
            client.close();
        });
    }

    #[test]
    fn 토큰이_맞아도_업그레이드가_아니면_426_이다() {
        run(async {
            let server = start(vec![]);
            assert_eq!(status(&server, "/?token=secret").await, 426);
        });
    }
}

mod 상태_발행 {
    use super::*;

    #[test]
    fn 접속하면_지금까지_발행된_주제의_최신_값을_받는다() {
        run(async {
            let server = start(vec![]);
            server.publish("tasks", &[1]);
            server.publish("tasks", &[1, 2]);
            server.publish("cards", &value!([]));
            let client = connect(&server).await;
            client.wait_for(|all| of_kind(all, "state").len() == 2).await;
            let tasks = client.of("state").into_iter().find(|message| message["topic"] == "tasks").unwrap();
            matches(tasks, value!({ "type": "state", "topic": "tasks", "value": [1, 2] }));
            client.close();
        });
    }

    #[test]
    fn 접속_뒤의_발행은_붙어_있는_클라이언트_전부에_간다() {
        run(async {
            let server = start(vec![]);
            let a = connect(&server).await;
            let b = connect(&server).await;
            server.publish("tasks", &["x"]);
            a.wait_kind("state", 1).await;
            b.wait_kind("state", 1).await;
            a.close();
            b.close();
        });
    }

    #[test]
    fn rev_는_주제마다_발행할_때_오른다() {
        run(async {
            let server = start(vec![]);
            let client = connect(&server).await;
            server.publish("tasks", &1);
            server.publish("tasks", &2);
            client.wait_for(|all| all.len() == 2).await;
            let revs: Vec<i64> = client.received().iter().map(|message| message["rev"].as_i64().unwrap_or(-1)).collect();
            assert!(revs[1] > revs[0]);
            client.close();
        });
    }

    #[test]
    fn emit_은_흘려보내기만_하고_새_접속에_다시_주지_않는다() {
        run(async {
            let server = start(vec![]);
            let early = connect(&server).await;
            server.emit("session.delta", &value!({ "text": "a" }));
            early.wait_kind("event", 1).await;
            let late = connect(&server).await;
            server.publish("tasks", &value!([]));
            late.wait_kind("state", 1).await;
            assert!(late.of("event").is_empty());
            early.close();
            late.close();
        });
    }
}

struct SlowClient {
    socket: TcpStream,
    buffer: Vec<u8>,
    received: Vec<Value>,
}

impl SlowClient {
    async fn open(server: &DaemonServer) -> SlowClient {
        let mut socket = TcpStream::connect(("127.0.0.1", server.port())).await.unwrap();
        let hello = "GET /?token=secret HTTP/1.1\r\nHost: 127.0.0.1\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
            Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n";
        socket.write_all(hello.as_bytes()).await.unwrap();
        let mut client = SlowClient { socket, buffer: Vec::new(), received: Vec::new() };
        loop {
            client.read(2000).await.expect("upgrade timeout");
            if let Some(end) = client.buffer.windows(4).position(|window| window == b"\r\n\r\n") {
                client.buffer.drain(..end + 4);
                client.take_frames();
                return client;
            }
        }
    }

    async fn read(&mut self, ms: u64) -> Option<usize> {
        let mut chunk = vec![0; 64 * 1024];
        let size = rt::within(ms, self.socket.read(&mut chunk)).await?.unwrap();
        self.buffer.extend_from_slice(&chunk[..size]);
        Some(size)
    }

    fn take_frames(&mut self) {
        loop {
            let buffer = &self.buffer;
            if buffer.len() < 2 {
                return;
            }
            let (length, offset) = match buffer[1] & 0x7f {
                126 if buffer.len() < 4 => return,
                127 if buffer.len() < 10 => return,
                126 => (usize::from(u16::from_be_bytes([buffer[2], buffer[3]])), 4),
                127 => (u64::from_be_bytes(buffer[2..10].try_into().unwrap()) as usize, 10),
                short => (usize::from(short), 2),
            };
            if buffer.len() < offset + length {
                return;
            }
            if buffer[0] & 0x0f == 1 {
                self.received.push(serde_json::from_slice(&buffer[offset..offset + length]).unwrap());
            }
            self.buffer.drain(..offset + length);
        }
    }

    async fn send(&mut self, message: Value) {
        let body = message.to_string();
        assert!(body.len() < 126, "짧은 메시지만 보낸다");
        let mut frame = vec![0x81, 0x80 | body.len() as u8, 0, 0, 0, 0];
        frame.extend_from_slice(body.as_bytes());
        self.socket.write_all(&frame).await.unwrap();
    }

    async fn wait_for(&mut self, predicate: impl Fn(&[Value]) -> bool) {
        let until = jskit::time::now_ms() + 3000;
        while !predicate(&self.received) {
            assert!(jskit::time::now_ms() < until, "timeout: 받은 것 {}건", self.received.len());
            self.read(20).await;
            self.take_frames();
        }
    }
}

mod 밀린_접속 {
    use super::*;

    fn flood(server: &DaemonServer) {
        let filler = "x".repeat(30_000);
        for index in 0..400 {
            server.publish(&format!("filler.{}", index % 8), &format!("{index}{filler}"));
        }
    }

    fn last_state(all: &[Value], topic: &str) -> Option<Value> {
        all.iter().rev().find(|message| message["type"] == "state" && message["topic"] == topic).map(|message| message["value"].clone())
    }

    fn narrow(intents: Intents) -> Started {
        open(DaemonServerOptions { backpressure_limit: Some(64 * 1024), ..options(intents) })
    }

    #[test]
    fn 한도를_넘겨_버린_주제는_밀린_것이_다_나가면_최신_값으로_다시_온다() {
        run(async {
            let server = narrow(vec![]);
            let mut client = SlowClient::open(&server).await;
            server.publish("session:a", &value!({ "phase": "working" }));
            client.wait_for(|all| last_state(all, "session:a").is_some()).await;
            flood(&server);
            server.publish("session:a", &value!({ "phase": "ready" }));
            client.wait_for(|all| last_state(all, "session:a").is_some_and(|value| value["phase"] == "ready")).await;
            client.wait_for(|all| last_state(all, "filler.7").is_some_and(|value| value.as_str().unwrap().starts_with("399"))).await;
        });
    }

    #[test]
    fn 밀리는_사이_버린_의도의_답도_다시_보낸다() {
        run(async {
            let server = narrow(vec![("task.ping", answering(async |_, _| Ok(value!("pong"))))]);
            let mut client = SlowClient::open(&server).await;
            flood(&server);
            client.send(value!({ "type": "intent", "id": "i-lag", "name": "task.ping", "args": null })).await;
            rt::sleep(100).await;
            let reply = |all: &[Value]| all.iter().find(|message| message["type"] == "reply" && message["id"] == "i-lag").cloned();
            client.wait_for(|all| reply(all).is_some()).await;
            matches(reply(&client.received).unwrap(), value!({ "ok": true, "value": "pong" }));
        });
    }
}

mod 의도 {
    use super::*;

    fn asking(id: &str, name: &str) -> Value {
        value!({ "type": "intent", "id": id, "name": name, "args": {} })
    }

    #[test]
    fn 핸들러의_반환값을_reply_로_돌려준다() {
        run(async {
            let server = start(vec![("task.rename", answering(async |args, _| Ok(value!({ "renamed": args.unwrap()["title"] }))))]);
            let client = connect(&server).await;
            client.send(value!({ "type": "intent", "id": "i1", "name": "task.rename", "args": { "title": "새 제목" } }));
            client.wait_kind("reply", 1).await;
            assert_eq!(client.of("reply")[0], value!({ "type": "reply", "id": "i1", "ok": true, "value": { "renamed": "새 제목" } }));
            client.close();
        });
    }

    #[test]
    fn 같은_id_의_의도는_한_번만_실행하고_같은_답을_돌려준다() {
        run(async {
            let runs = Rc::new(Cell::new(0));
            let own = runs.clone();
            let approve = answering(move |_, _| {
                own.set(own.get() + 1);
                let runs = own.clone();
                async move {
                    rt::sleep(30).await;
                    Ok(value!(runs.get()))
                }
            });
            let server = start(vec![("card.approve", approve)]);
            let client = connect(&server).await;
            client.send(asking("dup", "card.approve"));
            client.send(asking("dup", "card.approve"));
            client.wait_for(|all| of_kind(all, "reply").len() == 2).await;
            assert_eq!(runs.get(), 1);
            assert_eq!(client.of("reply").iter().map(|reply| reply["value"].clone()).collect::<Vec<_>>(), [value!(1), value!(1)]);
            client.close();
        });
    }

    #[test]
    fn 다른_접속이_같은_id_를_다시_보내도_실행은_한_번이다() {
        run(async {
            let runs = Rc::new(Cell::new(0));
            let server = start(vec![("card.approve", counting(&runs, |run| value!(run)))]);
            let a = connect(&server).await;
            a.send(asking("same", "card.approve"));
            a.wait_kind("reply", 1).await;
            let b = connect(&server).await;
            b.send(asking("same", "card.approve"));
            b.wait_kind("reply", 1).await;
            assert_eq!(runs.get(), 1);
            a.close();
            b.close();
        });
    }

    #[test]
    fn 보관한_답의_글자_수가_상한을_넘으면_오래된_답부터_버린다_방금_답은_남긴다() {
        run(async {
            let runs = Rc::new(Cell::new(0));
            let intents = vec![("wiki.image", counting(&runs, |_| value!("가".repeat(600))))];
            let server = open(DaemonServerOptions { reply_cache_characters: Some(1000), ..options(intents) });
            let client = connect(&server).await;
            let ask = async |id: &str| {
                let before = client.of("reply").len();
                client.send(asking(id, "wiki.image"));
                client.wait_for(|all| of_kind(all, "reply").len() == before + 1).await;
            };
            ask("a").await;
            ask("b").await;
            assert_eq!(runs.get(), 2);
            ask("b").await;
            assert_eq!(runs.get(), 2);
            ask("a").await;
            assert_eq!(runs.get(), 3);
            client.close();
        });
    }

    #[test]
    fn 상한보다_큰_답_하나도_방금_것이면_보관한다_답을_못_받고_다시_보낸_의도를_두_번_실행하지_않는다() {
        run(async {
            let runs = Rc::new(Cell::new(0));
            let intents = vec![("card.approve", counting(&runs, |_| value!("가".repeat(600))))];
            let server = open(DaemonServerOptions { reply_cache_characters: Some(100), ..options(intents) });
            let client = connect(&server).await;
            client.send(asking("big", "card.approve"));
            client.wait_for(|all| of_kind(all, "reply").len() == 1).await;
            client.send(asking("big", "card.approve"));
            client.wait_for(|all| of_kind(all, "reply").len() == 2).await;
            assert_eq!(runs.get(), 1);
            client.close();
        });
    }

    #[test]
    fn 핸들러가_던지면_ok_false_와_메시지를_돌려준다() {
        run(async {
            let server = start(vec![("boom", answering(async |_, _| Err(err!("실패했습니다"))))]);
            let client = connect(&server).await;
            client.send(asking("e1", "boom"));
            client.wait_kind("reply", 1).await;
            assert_eq!(client.of("reply")[0], value!({ "type": "reply", "id": "e1", "ok": false, "error": "실패했습니다" }));
            client.close();
        });
    }

    #[test]
    fn 모르는_의도는_ok_false() {
        run(async {
            let server = start(vec![]);
            let client = connect(&server).await;
            client.send(asking("u1", "nope"));
            client.wait_kind("reply", 1).await;
            matches(&client.of("reply")[0], value!({ "ok": false }));
            client.close();
        });
    }

    #[test]
    fn 형식이_깨진_메시지는_무시하고_접속을_유지한다() {
        run(async {
            let server = start(vec![("ping", answering(async |_, _| Ok(value!("pong"))))]);
            let client = connect(&server).await;
            client.ws.send_text("not json");
            client.send(asking("p1", "ping"));
            client.wait_kind("reply", 1).await;
            assert!(client.ws.is_open());
            client.close();
        });
    }
}

mod cli_입구 {
    use super::*;

    fn with_token(intents: Intents, cli_token: Option<&str>) -> Started {
        open(DaemonServerOptions { cli_token: cli_token.map(str::to_owned), ..options(intents) })
    }

    fn with_cli(intents: Intents) -> Started {
        with_token(intents, Some("cli-secret"))
    }

    fn address(server: &DaemonServer, operation: &str) -> String {
        format!("http://127.0.0.1:{}/cli/{operation}", server.port())
    }

    async fn post(server: &DaemonServer, operation: &str, body: Value, token: &str) -> FetchResponse {
        let request = FetchRequest::post(address(server, operation)).header("authorization", &format!("Bearer {token}")).body(body.to_string());
        fetch(request).await.unwrap()
    }

    async fn call(server: &DaemonServer, operation: &str, body: Value) -> FetchResponse {
        post(server, operation, body, "cli-secret").await
    }

    fn list(calls: &Rc<Cell<i64>>) -> Intents {
        vec![("cli:board.list", counting(calls, |_| value!([])))]
    }

    fn empty_list() -> Intents {
        list(&Rc::default())
    }

    #[test]
    fn cli_의도를_부르고_답을_ok_value_로_돌려준다() {
        run(async {
            let seen = Rc::new(RefCell::new(None));
            let own = seen.clone();
            let create = answering(move |args, _| {
                *own.borrow_mut() = args;
                async { Ok(value!({ "id": "A" })) }
            });
            let server = with_cli(vec![("cli:board.create", create)]);
            let res = call(&server, "board.create", value!({ "title": "할 일" })).await;
            assert_eq!(res.status, 200);
            assert_eq!(res.json().await.unwrap(), value!({ "ok": true, "value": { "id": "A" } }));
            assert_eq!(*seen.borrow(), Some(value!({ "title": "할 일" })));
        });
    }

    #[test]
    fn 연산의_실패는_200_에_ok_false_로_싣는다() {
        run(async {
            let server = with_cli(vec![("cli:board.show", answering(async |_, _| Err(err!("없는 카드 id 입니다: X"))))]);
            let res = call(&server, "board.show", value!({ "project": "X" })).await;
            assert_eq!(res.status, 200);
            assert_eq!(res.json().await.unwrap(), value!({ "ok": false, "error": "없는 카드 id 입니다: X" }));
        });
    }

    #[test]
    fn 토큰이_틀리거나_없으면_401_화면의_토큰으로도_열리지_않는다() {
        run(async {
            let calls = Rc::new(Cell::new(0));
            let server = with_cli(list(&calls));
            assert_eq!(post(&server, "board.list", value!({}), "wrong").await.status, 401);
            assert_eq!(post(&server, "board.list", value!({}), "secret").await.status, 401);
            assert_eq!(fetch(FetchRequest::post(address(&server, "board.list"))).await.unwrap().status, 401);
            assert_eq!(calls.get(), 0);
        });
    }

    #[test]
    fn cli_토큰을_주지_않은_서버는_cli_입구가_닫혀_있다() {
        run(async {
            let server = with_token(empty_list(), None);
            assert_eq!(post(&server, "board.list", value!({}), "").await.status, 401);
            assert_eq!(post(&server, "board.list", value!({}), "undefined").await.status, 401);
        });
    }

    #[test]
    fn 화면의_의도는_cli_로_부를_수_없다_외부_발신_착수가_그쪽에_있다() {
        run(async {
            let executed = Rc::new(Cell::new(0));
            let server = with_cli(vec![("work.execute", counting(&executed, |_| Value::Null))]);
            let res = call(&server, "work.execute", value!({ "eventID": "gh-1" })).await;
            assert_eq!(res.status, 404);
            assert_eq!(res.json().await.unwrap(), value!({ "ok": false, "error": "알 수 없는 연산입니다: work.execute" }));
            assert_eq!(executed.get(), 0);
        });
    }

    #[test]
    fn 토큰을_통과한_답에는_계약_판을_싣는다_값_흐르는_답_없는_연산_모두_토큰이_틀린_답에는_싣지_않는다() {
        run(async {
            let server = with_cli(empty_list());
            let expected = CLI_PROTOCOL.to_string();
            let protocol = |res: &FetchResponse| res.header(CLI_PROTOCOL_HEADER).map(str::to_owned);
            assert_eq!(protocol(&call(&server, "board.list", value!({})).await).as_ref(), Some(&expected));
            assert_eq!(protocol(&call(&server, "meeting.list", value!({})).await).as_ref(), Some(&expected));
            let request =
                FetchRequest::post(address(&server, "board.list")).header("authorization", "Bearer cli-secret").header("accept", CLI_STREAM_TYPE).body("{}");
            let streamed = fetch(request).await.unwrap();
            assert_eq!(protocol(&streamed).as_ref(), Some(&expected));
            streamed.text().await.unwrap();
            assert_eq!(protocol(&post(&server, "board.list", value!({}), "wrong").await), None);
        });
    }

    #[test]
    fn 깨진_퍼센트_인코딩의_연산_이름은_없는_연산이다() {
        run(async {
            let server = with_cli(empty_list());
            assert_eq!(call(&server, "%E0%A4%A", value!({})).await.status, 404);
        });
    }

    #[test]
    fn cli_토큰으로는_ws_에_붙지_못한다() {
        run(async {
            let server = with_cli(vec![]);
            assert_eq!(status(&server, "/?token=cli-secret").await, 401);
        });
    }

    #[test]
    fn post_만_받고_본문이_json_이_아니면_400() {
        run(async {
            let server = with_cli(empty_list());
            let get = fetch(FetchRequest::get(address(&server, "board.list")).header("authorization", "Bearer cli-secret")).await.unwrap();
            assert_eq!(get.status, 405);
            let broken = fetch(FetchRequest::post(address(&server, "board.list")).header("authorization", "Bearer cli-secret").body("{")).await.unwrap();
            assert_eq!(broken.status, 400);
        });
    }

    #[test]
    fn 우리_오류는_종료_코드_안내를_싣고_confirm_없는_멈춤은_dry_run_으로_싣는다() {
        run(async {
            let server = with_cli(vec![
                ("cli:docs.get", answering(async |_, _| Err(AuthError::new("문서 서비스 자격증명이 없습니다", Some("`soguem doctor`")).into()))),
                ("cli:docs.comment", answering(async |_, _| Err(DryRunAbort::new("dry-run: 코멘트를 단다").into()))),
            ]);
            assert_eq!(
                call(&server, "docs.get", value!({ "page": "1" })).await.json().await.unwrap(),
                value!({ "ok": false, "error": "문서 서비스 자격증명이 없습니다", "hint": "`soguem doctor`", "exitCode": 3 })
            );
            assert_eq!(
                call(&server, "docs.comment", value!({})).await.json().await.unwrap(),
                value!({ "ok": false, "error": "dry-run: 코멘트를 단다", "exitCode": 0, "dryRun": true })
            );
        });
    }

    #[test]
    fn 흐르는_답을_받겠다고_하면_진행_줄을_그때그때_흘리고_끝에_답을_붙인다_요청_머리가_호출의_곁이_된다() {
        run(async {
            let seen = Rc::new(RefCell::new(None));
            let own = seen.clone();
            let extract = answering(move |_, call| {
                let call = call.unwrap();
                *own.borrow_mut() = call.cwd.clone();
                (call.log)("▸ 쪽 1/2");
                (call.log)("▸ 쪽 2/2");
                async { Ok(value!({ "pages": 2 })) }
            });
            let server = with_cli(vec![("cli:wiki.extract", extract)]);
            let cwd = percent_encoding::utf8_percent_encode("/Users/a/문서", percent_encoding::NON_ALPHANUMERIC).to_string();
            let request = FetchRequest::post(address(&server, "wiki.extract"))
                .header("authorization", "Bearer cli-secret")
                .header("accept", CLI_STREAM_TYPE)
                .header(CLI_CALL_HEADERS.cwd, &cwd)
                .body("{}");
            let res = fetch(request).await.unwrap();
            assert_eq!(res.header("content-type"), Some(CLI_STREAM_TYPE));
            let text = res.text().await.unwrap();
            let lines: Vec<Value> = text.trim().lines().map(|line| serde_json::from_str(line).unwrap()).collect();
            assert_eq!(lines, [value!({ "log": "▸ 쪽 1/2" }), value!({ "log": "▸ 쪽 2/2" }), value!({ "ok": true, "value": { "pages": 2 } })]);
            assert_eq!(seen.borrow().as_deref(), Some("/Users/a/문서"));
        });
    }

    #[test]
    fn 화면의_ws_는_cli_의도를_부르지_못한다() {
        run(async {
            let calls = Rc::new(Cell::new(0));
            let server = with_cli(list(&calls));
            let client = connect(&server).await;
            client.send(value!({ "type": "intent", "id": "c1", "name": "cli:board.list", "args": {} }));
            client.wait_kind("reply", 1).await;
            assert_eq!(client.of("reply")[0], value!({ "type": "reply", "id": "c1", "ok": false, "error": "알 수 없는 의도입니다: cli:board.list" }));
            assert_eq!(calls.get(), 0);
            client.close();
        });
    }
}

mod 바이너리_흐름 {
    use super::*;

    struct Silent;

    impl StreamSession for Silent {}

    fn silent() -> server_host::StreamHandler {
        Rc::new(|_, _| ready(Ok(Rc::new(Silent) as Rc<dyn StreamSession>)))
    }

    #[derive(Default)]
    struct Noted {
        received: RefCell<Vec<String>>,
        closed: Cell<bool>,
    }

    impl StreamSession for Noted {
        fn message(&self, text: &str) {
            self.received.borrow_mut().push(text.to_owned());
        }

        fn close(&self) {
            self.closed.set(true);
        }
    }

    async fn open_stream(server: &DaemonServer, name: &str, query: &str) -> Client {
        Client::open(&format!("ws://127.0.0.1:{}/stream/{name}?{query}", server.port())).await
    }

    #[test]
    fn 토큰이_틀리면_401_이다() {
        run(async {
            let server = start(vec![]);
            server.register_stream("screen", silent()).unwrap();
            assert_eq!(status(&server, "/stream/screen?token=wrong").await, 401);
        });
    }

    #[test]
    fn 꽂히지_않은_이름은_404_다() {
        run(async {
            let server = start(vec![]);
            assert_eq!(status(&server, "/stream/nothing?token=secret").await, 404);
        });
    }

    #[test]
    fn 핸들러가_인자를_받고_바이너리를_내리고_글을_받는다_토큰은_인자에_싣지_않는다() {
        run(async {
            let server = start(vec![]);
            let params = Rc::new(RefCell::new(IndexMap::new()));
            let session = Rc::new(Noted::default());
            let (seen, own) = (params.clone(), session.clone());
            let screen = move |query: IndexMap<String, String>, peer: Rc<dyn StreamPeer>| {
                *seen.borrow_mut() = query;
                peer.send(Bytes::from_static(&[1, 2, 3]));
                peer.send_text("{\"type\":\"meta\"}");
                ready(Ok(own.clone() as Rc<dyn StreamSession>))
            };
            server.register_stream("screen", Rc::new(screen)).unwrap();
            let client = open_stream(&server, "screen", "token=secret&device=A&width=400").await;
            until(|| client.inbox.binary.borrow().len() == 1 && client.inbox.text.borrow().len() == 1).await;
            let expected: IndexMap<String, String> = [("device", "A"), ("width", "400")].map(|(name, value)| (name.to_owned(), value.to_owned())).into();
            assert_eq!(*params.borrow(), expected);
            assert_eq!(client.inbox.binary.borrow()[0], [1, 2, 3]);
            client.ws.send_text("{\"type\":\"touch\"}");
            until(|| session.received.borrow().len() == 1).await;
            assert_eq!(*session.received.borrow(), ["{\"type\":\"touch\"}"]);
            client.close();
            until(|| session.closed.get()).await;
        });
    }

    #[test]
    fn 흐름_소켓은_주제_발행을_받지_않는다() {
        run(async {
            let server = start(vec![]);
            server.register_stream("screen", silent()).unwrap();
            let client = open_stream(&server, "screen", "token=secret").await;
            server.publish("tasks", &[1]);
            server.emit("session.delta", &value!({}));
            rt::sleep(50).await;
            assert!(client.inbox.text.borrow().is_empty());
            client.close();
        });
    }

    #[test]
    fn 핸들러가_던지면_그_까닭으로_닫는다() {
        run(async {
            let server = start(vec![]);
            let failing = |_, _| boxed(async { Result::<Rc<dyn StreamSession>>::Err(err!("기기를 찾지 못했습니다")) });
            server.register_stream("screen", Rc::new(failing)).unwrap();
            let inbox = Rc::new(Inbox::default());
            let url = format!("ws://127.0.0.1:{}/stream/screen?token=secret", server.port());
            let _socket = connect_socket(&url, inbox.clone(), SocketOptions::default()).await.unwrap();
            assert_eq!(inbox.closed.wait().await, (1011, "기기를 찾지 못했습니다".to_owned()));
        });
    }

    #[test]
    fn 같은_이름을_두_번_꽂으면_던진다() {
        run(async {
            let server = start(vec![]);
            server.register_stream("screen", silent()).unwrap();
            assert!(server.register_stream("screen", silent()).is_err());
        });
    }
}

mod 패닉 {
    use super::*;

    fn at_once() -> IntentHandler {
        Rc::new(|_, _| -> LocalFuture<Result<Value>> { panic!("부르자마자 깨집니다") })
    }

    fn later() -> IntentHandler {
        answering(async |_, _| -> Result<Value> {
            rt::tick().await;
            panic!("도는 중에 깨집니다")
        })
    }

    #[test]
    fn 의도가_패닉해도_실패로_답하고_다음_의도는_돈다() {
        run(async {
            let server = start(vec![("now", at_once()), ("later", later()), ("ping", answering(async |_, _| Ok(value!("pong"))))]);
            let client = connect(&server).await;
            for name in ["now", "later", "ping"] {
                client.send(value!({ "type": "intent", "id": name, "name": name, "args": {} }));
            }
            client.wait_kind("reply", 3).await;
            let answered = |name: &str| client.of("reply").iter().any(|reply| reply["id"] == name && reply["ok"] == true);
            assert_eq!(["now", "later", "ping"].map(answered), [false, false, true]);
            client.close();
        });
    }

    #[test]
    fn cli_연산이_패닉해도_실패로_답하고_흐르는_답을_닫는다() {
        run(async {
            let intents = vec![("cli:now", at_once()), ("cli:later", later())];
            let server = open(DaemonServerOptions { cli_token: Some("cli-secret".to_owned()), ..options(intents) });
            for operation in ["now", "later"] {
                for accept in ["application/json", CLI_STREAM_TYPE] {
                    let request = FetchRequest::post(format!("http://127.0.0.1:{}/cli/{operation}", server.port()))
                        .header("authorization", "Bearer cli-secret")
                        .header("accept", accept)
                        .body("{}");
                    let text = rt::within(2000, async { fetch(request).await.unwrap().text().await.unwrap() }).await.unwrap();
                    let reply: Value = serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
                    assert_eq!(reply["ok"], false, "{operation} {accept}");
                }
            }
        });
    }

    async fn broken() -> Result<Rc<dyn StreamSession>> {
        rt::tick().await;
        panic!("여는 중에 깨집니다")
    }

    #[test]
    fn 흐름을_열다_패닉하면_1011_로_닫는다() {
        run(async {
            let server = start(vec![]);
            let now = |_, _| -> LocalFuture<Result<Rc<dyn StreamSession>>> { panic!("열자마자 깨집니다") };
            server.register_stream("now", Rc::new(now)).unwrap();
            server.register_stream("later", Rc::new(|_, _| boxed(broken()))).unwrap();
            for name in ["now", "later"] {
                let inbox = Rc::new(Inbox::default());
                let url = format!("ws://127.0.0.1:{}/stream/{name}?token=secret", server.port());
                let _socket = connect_socket(&url, inbox.clone(), SocketOptions::default()).await.unwrap();
                let closed = rt::within(2000, inbox.closed.wait()).await;
                assert_eq!(closed.map(|(code, _)| code), Some(1011), "{name}");
            }
        });
    }

    #[derive(Default)]
    struct Fragile {
        received: RefCell<Vec<String>>,
        closed: Cell<bool>,
    }

    impl StreamSession for Fragile {
        fn message(&self, text: &str) {
            assert_ne!(text, "깨지는 글");
            self.received.borrow_mut().push(text.to_owned());
        }

        fn close(&self) {
            self.closed.set(true);
        }
    }

    #[test]
    fn 흐름이_글_하나에서_패닉해도_뒤의_글과_닫힘을_받는다() {
        run(async {
            let server = start(vec![]);
            let session = Rc::new(Fragile::default());
            let own = session.clone();
            server.register_stream("screen", Rc::new(move |_, _| ready(Ok(own.clone() as Rc<dyn StreamSession>)))).unwrap();
            let client = Client::open(&format!("ws://127.0.0.1:{}/stream/screen?token=secret", server.port())).await;
            client.ws.send_text("깨지는 글");
            client.ws.send_text("다음 글");
            until(|| *session.received.borrow() == ["다음 글"]).await;
            client.close();
            until(|| session.closed.get()).await;
        });
    }
}

mod 들고_나는_접속 {
    use super::*;

    struct Dice(Cell<u64>);

    impl Dice {
        fn roll(&self, sides: u64) -> u64 {
            let mut next = self.0.get();
            next ^= next << 13;
            next ^= next >> 7;
            next ^= next << 17;
            self.0.set(next);
            next % sides
        }
    }

    const QUICK_VISITS: usize = 4000;

    fn given(name: &str, otherwise: u64) -> u64 {
        std::env::var(name).ok().and_then(|text| text.parse().ok()).unwrap_or(otherwise)
    }

    fn open_files() -> usize {
        std::fs::read_dir("/dev/fd").map_or(0, Iterator::count)
    }

    struct Streaming {
        _peer: Rc<dyn StreamPeer>,
        _held: Rc<()>,
    }

    impl StreamSession for Streaming {}

    fn slow(dice: &Rc<Dice>, held: &Rc<()>) -> IntentHandler {
        let (dice, held) = (dice.clone(), held.clone());
        answering(move |args, call| {
            let (wait, held) = (dice.roll(20), held.clone());
            async move {
                rt::sleep(wait).await;
                if let Some(call) = call {
                    (call.log)("반쯤 했습니다");
                    rt::sleep(wait).await;
                }
                drop(held);
                Ok(args.unwrap_or_default())
            }
        })
    }

    async fn screen(server: &DaemonServer, dice: &Dice) {
        let client = connect(server).await;
        let asked = dice.roll(6) as usize;
        for index in 0..asked {
            client.send(value!({ "type": "intent", "id": format!("{}-{index}", dice.roll(1 << 40)), "name": "slow", "args": { "index": index } }));
        }
        if dice.roll(2) == 0 {
            client.wait_kind("reply", asked).await;
        } else {
            rt::sleep(dice.roll(25)).await;
        }
        if dice.roll(2) == 0 { client.close() } else { client.ws.terminate() }
    }

    async fn command(server: &DaemonServer, dice: &Dice) {
        let request = FetchRequest::post(format!("http://127.0.0.1:{}/cli/slow", server.port()))
            .header("authorization", "Bearer cli-secret")
            .header("connection", "close")
            .header("accept", if dice.roll(2) == 0 { "application/json" } else { CLI_STREAM_TYPE })
            .body("{\"묻기\":1}");
        let reading = async { fetch(request).await.unwrap().text().await.unwrap() };
        if dice.roll(2) == 0 {
            rt::within(dice.roll(25), reading).await;
            return;
        }
        let text = rt::within(5000, reading).await.expect("CLI 답이 오지 않습니다");
        let reply: Value = serde_json::from_str(text.trim().lines().last().unwrap()).unwrap();
        assert_eq!(reply, value!({ "ok": true, "value": { "묻기": 1 } }));
    }

    async fn stream(server: &DaemonServer, dice: &Dice) {
        let client = Client::open(&format!("ws://127.0.0.1:{}/stream/screen?token=secret", server.port())).await;
        client.ws.send_text("하나");
        rt::sleep(dice.roll(25)).await;
        if dice.roll(2) == 0 { client.close() } else { client.ws.terminate() }
    }

    async fn half_a_request(server: &DaemonServer, dice: &Dice) {
        let mut socket = TcpStream::connect(("127.0.0.1", server.port())).await.unwrap();
        socket.write_all(b"POST /cli/slow HTTP/1.1\r\nhost: a\r\nauthorization: Bearer cli-secret\r\ncontent-length: 100\r\n\r\n{").await.unwrap();
        rt::sleep(dice.roll(10)).await;
    }

    #[test]
    fn 접속이_아무_때나_들고_나도_답과_파일과_메모리가_새지_않는다() {
        run(async {
            let dice = Rc::new(Dice(Cell::new(given("SOGUEM_STRESS_SEED", 0x9e37_79b9_7f4a_7c15))));
            let held = Rc::new(());
            let intents = vec![("slow", slow(&dice, &held)), ("cli:slow", slow(&dice, &held))];
            let server = Rc::new(open(DaemonServerOptions { cli_token: Some("cli-secret".to_owned()), ..options(intents) }));
            let own = held.clone();
            let streaming = move |_, peer: Rc<dyn StreamPeer>| {
                peer.send(Bytes::from(vec![7; 64 * 1024]));
                ready(Ok(Rc::new(Streaming { _peer: peer, _held: own.clone() }) as Rc<dyn StreamSession>))
            };
            server.register_stream("screen", Rc::new(streaming)).unwrap();
            let (handlers, files) = (Rc::strong_count(&held), open_files());
            let until_when = jskit::time::now_ms() + given("SOGUEM_STRESS_SECONDS", 2) as i64 * 1000;
            let visits = Rc::new(Cell::new(0));
            let visitors: Vec<rt::Deferred<()>> = (0..12)
                .map(|_| {
                    let (server, dice, visits) = (server.clone(), dice.clone(), visits.clone());
                    rt::start(async move {
                        while jskit::time::now_ms() < until_when {
                            match dice.roll(8) {
                                0..=3 => screen(&server, &dice).await,
                                4..=5 => command(&server, &dice).await,
                                6 => stream(&server, &dice).await,
                                _ => half_a_request(&server, &dice).await,
                            }
                            visits.set(visits.get() + 1);
                            if visits.get() > QUICK_VISITS {
                                rt::sleep(dice.roll(90)).await;
                            }
                        }
                    })
                })
                .collect();
            while !visitors.iter().all(rt::Deferred::settled) {
                server.publish("tick", &vec!["값"; dice.roll(500) as usize]);
                rt::sleep(dice.roll(6)).await;
                assert!(jskit::time::now_ms() < until_when + 10_000, "끝나지 않는 접속이 있습니다");
            }
            assert!(visitors.iter().all(|visitor| visitor.peek().is_some()), "깨진 접속이 있습니다");
            until(|| Rc::strong_count(&held) == handlers).await;
            until(|| open_files() <= files).await;
            eprintln!("접속 {}, 파일 {files} -> {}", visits.get(), open_files());
            let client = connect(&server).await;
            client.send(value!({ "type": "intent", "id": "last", "name": "slow", "args": {} }));
            client.wait_kind("reply", 1).await;
            client.close();
        });
    }
}
