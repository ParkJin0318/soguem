use std::cell::{Cell, RefCell};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use feature_devices::{EmulatorAuth, EmulatorChannel, EmulatorMethod, GrpcError};
use h2::server::SendResponse;
use h2::{Reason, RecvStream};
use http::response::Builder;
use http::{HeaderMap, Request, Response};
use jskit::Error;
use jskit::rt::{self, Deferred, LocalFuture};
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::OwnedReadHalf;
use tokio::net::{TcpListener, TcpStream};

use crate::support::{PATIENCE_MS, failure, hex, path_of, run, temporary, text, until, wait};

#[derive(Clone, Debug)]
struct Seen {
    line: String,
    headers: Vec<(String, String)>,
    body: String,
}

type Requests = Rc<RefCell<Vec<Seen>>>;
type Act = Rc<dyn Fn(SendResponse<Bytes>, Deferred<()>) -> LocalFuture<()>>;

fn framed(payload: &[u8]) -> Bytes {
    let mut out = vec![0];
    out.extend((payload.len() as u32).to_be_bytes());
    out.extend_from_slice(payload);
    out.into()
}

fn head() -> Builder {
    Response::builder().header("content-type", "application/grpc")
}

fn act<F: Future<Output = ()> + 'static>(work: impl Fn(SendResponse<Bytes>, Deferred<()>) -> F + 'static) -> Act {
    Rc::new(move |respond, cut| rt::boxed(work(respond, cut)))
}

fn ended(reply: impl Fn() -> Response<()> + 'static) -> Act {
    act(move |mut respond, _| {
        respond.send_response(reply(), true).unwrap();
        async {}
    })
}

fn trailing(payload: &'static [u8], trailers: &'static [(&'static str, &'static str)]) -> Act {
    act(move |mut respond, _| async move {
        let mut body = respond.send_response(head().body(()).unwrap(), false).unwrap();
        body.send_data(framed(payload), trailers.is_empty()).unwrap();
        if !trailers.is_empty() {
            body.send_trailers(trailers.iter().map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap())).collect::<HeaderMap>()).unwrap();
        }
    })
}

fn reset(reason: Reason) -> Act {
    act(move |mut respond, _| async move {
        let mut body = respond.send_response(head().body(()).unwrap(), false).unwrap();
        body.send_data(framed(&[5]), false).unwrap();
        wait(50).await;
        body.send_reset(reason);
    })
}

async fn note(request: Request<RecvStream>, requests: &Requests) {
    let (parts, mut stream) = request.into_parts();
    let mut body = vec![];
    while let Some(chunk) = stream.data().await {
        let chunk = chunk.unwrap();
        let _ = stream.flow_control().release_capacity(chunk.len());
        body.extend_from_slice(&chunk);
    }
    let headers = parts.headers.iter().map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned())).collect();
    requests.borrow_mut().push(Seen { line: format!("{} {}", parts.method, parts.uri), headers, body: hex(&body) });
}

async fn serve(act: Act) -> (u16, Requests) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests = Requests::default();
    let seen = requests.clone();
    rt::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            let (act, seen) = (act.clone(), seen.clone());
            rt::spawn(async move {
                let cut = Deferred::new();
                let mut connection = h2::server::handshake(socket).await.unwrap();
                loop {
                    let request = tokio::select! {
                        biased;
                        () = cut.wait() => return,
                        request = connection.accept() => request,
                    };
                    let Some(Ok((request, respond))) = request else { return };
                    let (act, seen, cut) = (act.clone(), seen.clone(), cut.clone());
                    rt::spawn(async move {
                        note(request, &seen).await;
                        act(respond, cut).await;
                    });
                }
            });
        }
    });
    (port, requests)
}

fn channel(port: u16) -> Rc<EmulatorChannel> {
    EmulatorChannel::new(EmulatorAuth { port, token: Some("tok".into()), ..EmulatorAuth::default() })
}

fn told(error: Option<Error>) -> Option<(String, Option<i64>)> {
    error.map(|error| (error.to_string(), error.downcast_ref::<GrpcError>().map(|error| error.code)))
}

type Outcome = (Vec<Vec<u8>>, Option<(String, Option<i64>)>);

async fn streamed(channel: &Rc<EmulatorChannel>) -> Outcome {
    let (messages, done) = (Rc::new(RefCell::new(vec![])), Deferred::new());
    let (log, end) = (messages.clone(), done.clone());
    let opened = channel.server_stream(
        EmulatorMethod::StreamScreenshot,
        vec![8, 2],
        move |message| {
            log.borrow_mut().push(message.to_vec());
            Ok(())
        },
        move |error| {
            end.resolve(told(error));
        },
    );
    let _stream = opened.await.unwrap();
    let error = rt::within(PATIENCE_MS, done.wait()).await.expect("흐름이 끝나지 않았다");
    (messages.take(), error)
}

fn fault(message: &str, code: i64) -> Option<(String, Option<i64>)> {
    Some((message.to_owned(), Some(code)))
}

#[test]
fn 요청의_머리와_본문이_원본과_같고_끝과_실패를_원본과_같은_글과_코드로_알린다() {
    let lost = "연결이 끊겼습니다";
    let cases: Vec<(&str, Act, Vec<Vec<u8>>, Option<(&str, i64)>)> = vec![
        ("ok", trailing(&[1, 2, 3], &[("grpc-status", "0")]), vec![vec![1, 2, 3]], None),
        ("trailersError", trailing(&[1], &[("grpc-status", "3"), ("grpc-message", "bad%20thing%3A%20%ED%95%9C")]), vec![vec![1]], Some(("bad thing: 한", 3))),
        ("trailersOnly", ended(|| head().header("grpc-status", "16").header("grpc-message", "no%20auth").body(()).unwrap()), vec![], Some(("no auth", 16))),
        ("noMessage", ended(|| head().header("grpc-status", "7").body(()).unwrap()), vec![], Some(("gRPC 상태 7", 7))),
        ("http404", ended(|| Response::builder().status(404).body(()).unwrap()), vec![], Some(("HTTP 404", 14))),
        ("noStatus", trailing(&[4], &[]), vec![vec![4]], Some((lost, 1))),
        ("resetInternal", reset(Reason::INTERNAL_ERROR), vec![vec![5]], Some((lost, 1))),
        ("resetCancel", reset(Reason::CANCEL), vec![vec![5]], Some((lost, 1))),
        ("resetNone", reset(Reason::NO_ERROR), vec![vec![5]], Some((lost, 1))),
        (
            "resetRefusedBeforeHeaders",
            act(|mut respond, _| {
                respond.send_reset(Reason::REFUSED_STREAM);
                async {}
            }),
            vec![],
            Some((lost, 1)),
        ),
        (
            "cutMidStream",
            act(|mut respond, cut| async move {
                let mut body = respond.send_response(head().body(()).unwrap(), false).unwrap();
                body.send_data(framed(&[6]), false).unwrap();
                wait(50).await;
                cut.resolve(());
            }),
            vec![vec![6]],
            Some((lost, 1)),
        ),
        (
            "cutBeforeHeaders",
            act(|respond, cut| async move {
                wait(50).await;
                cut.resolve(());
                drop(respond);
            }),
            vec![],
            Some((lost, 1)),
        ),
    ];
    run(async {
        for (name, act, messages, error) in cases {
            let (port, requests) = serve(act).await;
            let channel = channel(port);
            let expected = |method: &str| error.and_then(|(message, code)| fault(&format!("{method}: {message}"), code));
            assert_eq!(streamed(&channel).await, (messages.clone(), expected("streamScreenshot")), "{name}");
            let unary = rt::within(PATIENCE_MS, channel.unary(EmulatorMethod::GetStatus, vec![])).await.expect(name);
            match unary {
                Ok(reply) => assert_eq!((Some(&reply), None), (messages.last(), expected("getStatus")), "{name}"),
                Err(error) => assert_eq!(told(Some(error)), expected("getStatus"), "{name}"),
            }
            let service = format!("http://127.0.0.1:{port}/android.emulation.control.EmulatorController");
            let headers = [("content-type", "application/grpc"), ("te", "trailers"), ("authorization", "Bearer tok")]
                .map(|(name, value)| (name.to_owned(), value.to_owned()));
            let seen = requests.borrow();
            assert_eq!(seen.len(), 2, "{name}");
            for (request, (method, body)) in seen.iter().zip([("streamScreenshot", "00000000020802"), ("getStatus", "0000000000")]) {
                assert_eq!((&request.line, request.body.as_str()), (&format!("POST {service}/{method}"), body), "{name}");
                assert_eq!(request.headers, headers, "{name}");
            }
            channel.close();
        }
    });
}

#[test]
fn 이을_수_없으면_원본과_같은_글로_던진다() {
    run(async {
        let error = channel(1).unary(EmulatorMethod::GetStatus, vec![]).await.unwrap_err();
        let message = "The pending stream has been canceled (caused by: connect ECONNREFUSED 127.0.0.1:1)";
        assert_eq!(told(Some(error)), Some((message.to_owned(), None)));
        let bare = EmulatorChannel::new(EmulatorAuth { port: 1, ..EmulatorAuth::default() });
        assert_eq!(failure(bare.unary(EmulatorMethod::GetStatus, vec![]).await), "에뮬레이터의 gRPC 인증 정보(토큰·JWK 폴더)가 없습니다");
    });
}

#[test]
fn 우리가_그만두거나_닫아도_끊겼다고_한_번_알린다() {
    run(async {
        let open = act(|mut respond, _| async move {
            let mut body = respond.send_response(head().body(()).unwrap(), false).unwrap();
            body.send_data(framed(&[9]), false).unwrap();
            wait(PATIENCE_MS).await;
        });
        let (port, _) = serve(open).await;
        for closing in [false, true] {
            let channel = channel(port);
            let (first, ends, done) = (Deferred::new(), Rc::new(RefCell::new(vec![])), Deferred::new());
            let (came, log, end) = (first.clone(), ends.clone(), done.clone());
            let stream = channel
                .server_stream(
                    EmulatorMethod::StreamScreenshot,
                    vec![],
                    move |_| {
                        came.resolve(());
                        Ok(())
                    },
                    move |error| {
                        log.borrow_mut().push(told(error));
                        end.resolve(());
                    },
                )
                .await
                .unwrap();
            rt::within(PATIENCE_MS, first.wait()).await.unwrap();
            if closing {
                channel.close();
            } else {
                stream.cancel();
            }
            rt::within(PATIENCE_MS, done.wait()).await.unwrap();
            assert_eq!(*ends.borrow(), [fault("streamScreenshot: 연결이 끊겼습니다", 1)]);
            channel.close();
        }
    });
}

const FRAMES: &[&str] = &["DATA", "HEADERS", "PRIORITY", "RST_STREAM", "SETTINGS", "PUSH_PROMISE", "PING", "GOAWAY", "WINDOW_UPDATE", "CONTINUATION"];

async fn frame_of(socket: &mut OwnedReadHalf) -> Option<(String, u8, u8)> {
    let mut head = [0; 9];
    socket.read_exact(&mut head).await.ok()?;
    let length = u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize;
    let mut payload = vec![0; length];
    socket.read_exact(&mut payload).await.ok()?;
    let stream = u32::from_be_bytes([head[5], head[6], head[7], head[8]]);
    let body = if head[3] == 1 { "…".to_owned() } else { hex(&payload) };
    Some((format!("{} {:x} {stream} {body}", FRAMES[usize::from(head[3])], head[4]), head[3], head[4]))
}

async fn raw_server(reply: impl Fn(&str) -> Vec<u8> + 'static) -> (u16, Rc<RefCell<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let log = Rc::new(RefCell::new(vec![]));
    let lines = log.clone();
    rt::spawn(async move {
        let socket: TcpStream = listener.accept().await.unwrap().0;
        let (mut from, mut to) = socket.into_split();
        let mut preface = [0; 24];
        from.read_exact(&mut preface).await.unwrap();
        lines.borrow_mut().push(String::from_utf8_lossy(&preface).into_owned());
        to.write_all(&[0, 0, 0, 4, 0, 0, 0, 0, 0]).await.unwrap();
        while let Some((line, kind, flags)) = frame_of(&mut from).await {
            if kind == 4 && flags & 1 == 0 {
                to.write_all(&[0, 0, 0, 4, 1, 0, 0, 0, 0]).await.unwrap();
            }
            let answer = reply(&line);
            lines.borrow_mut().push(line);
            if !answer.is_empty() {
                to.write_all(&answer).await.unwrap();
            }
        }
        lines.borrow_mut().push("closed".into());
    });
    (port, log)
}

async fn settled(log: &RefCell<Vec<String>>, lines: usize) {
    until(|| log.borrow().len() >= lines).await.unwrap();
    wait(50).await;
}

#[test]
fn 보내는_프레임이_원본과_같고_닫을_때만_goaway_가_뒤에_온다() {
    run(async {
        let (port, log) = raw_server(|_| vec![]).await;
        let channel = channel(port);
        let stream = channel.server_stream(EmulatorMethod::StreamScreenshot, vec![8, 2], |_| Ok(()), |_| {}).await.unwrap();
        settled(&log, 5).await;
        let mut opening = log.take();
        assert_eq!(opening.remove(0), "PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n");
        assert_eq!(opening, ["SETTINGS 0 0 ", "HEADERS 4 1 …", "DATA 1 1 00000000020802", "SETTINGS 1 0 "]);
        stream.cancel();
        settled(&log, 1).await;
        assert_eq!(log.take(), ["RST_STREAM 0 1 00000000"]);
        let asking = rt::start({
            let unary = channel.unary(EmulatorMethod::GetStatus, vec![]);
            async move { told(unary.await.err()) }
        });
        settled(&log, 2).await;
        assert_eq!(log.take(), ["HEADERS 4 3 …", "DATA 1 3 0000000000"]);
        channel.close();
        settled(&log, 3).await;
        assert_eq!(log.take(), ["RST_STREAM 0 3 00000000", "GOAWAY 0 0 0000000000000000", "closed"]);
        assert_eq!(asking.wait().await, fault("getStatus: 연결이 끊겼습니다", 1));
    });
}

#[test]
fn 서버가_goaway_로_물리면_받은_것까지_넘기고_끊겼다고_알린다() {
    run(async {
        let (port, _) = raw_server(|line| {
            if !line.starts_with("DATA") {
                return vec![];
            }
            let mut out = vec![0, 0, 1, 1, 4, 0, 0, 0, 1, 0x88];
            out.extend([0, 0, 6, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 6]);
            out.extend([0, 0, 8, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            out
        })
        .await;
        let channel = channel(port);
        assert_eq!(streamed(&channel).await, (vec![vec![6]], fault("streamScreenshot: 연결이 끊겼습니다", 1)));
    });
}

#[test]
fn 서버가_goaway_를_보내도_열린_흐름은_두고_다음_부름은_새로_잇는다() {
    run(async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (connections, more) = (Rc::new(Cell::new(0)), Deferred::new());
        let (count, asked) = (connections.clone(), more.clone());
        rt::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                count.set(count.get() + 1);
                let (first, asked) = (count.get() == 1, asked.clone());
                rt::spawn(async move {
                    let mut connection = h2::server::handshake(socket).await.unwrap();
                    while let Some(Ok((_, mut respond))) = connection.accept().await {
                        let mut body = respond.send_response(head().body(()).unwrap(), false).unwrap();
                        body.send_data(framed(&[7]), false).unwrap();
                        if !first {
                            body.send_trailers(HeaderMap::from_iter([("grpc-status".parse().unwrap(), "0".parse().unwrap())])).unwrap();
                            continue;
                        }
                        connection.graceful_shutdown();
                        let asked = asked.clone();
                        rt::spawn(async move {
                            asked.wait().await;
                            body.send_data(framed(&[8]), false).unwrap();
                            wait(PATIENCE_MS).await;
                        });
                    }
                });
            }
        });
        let channel = channel(port);
        let (messages, ends) = (Rc::new(RefCell::new(vec![])), Rc::new(RefCell::new(vec![])));
        let (log, end) = (messages.clone(), ends.clone());
        let keep = move |message: &[u8]| {
            log.borrow_mut().push(message.to_vec());
            Ok(())
        };
        channel.server_stream(EmulatorMethod::StreamScreenshot, vec![], keep, move |error| end.borrow_mut().push(told(error))).await.unwrap();
        until(|| !messages.borrow().is_empty()).await.unwrap();
        wait(50).await;
        for _ in 0..2 {
            assert_eq!(channel.unary(EmulatorMethod::GetStatus, vec![]).await.unwrap(), [7]);
        }
        assert_eq!(connections.get(), 2);
        more.resolve(());
        until(|| messages.borrow().len() == 2).await.unwrap();
        assert_eq!((messages.take(), ends.borrow().len()), (vec![vec![7], vec![8]], 0));
        channel.close();
        until(|| !ends.borrow().is_empty()).await.unwrap();
        assert_eq!(*ends.borrow(), [fault("streamScreenshot: 연결이 끊겼습니다", 1)]);
    });
}

#[test]
fn 창보다_큰_화면도_막히지_않고_한_덩이로_온다() {
    const SIZE: usize = 3 * 1024 * 1024 + 7;
    let picture = |seed: usize| (0..SIZE).map(|at| (at * 31 + seed) as u8).collect::<Vec<u8>>();
    run(async move {
        let pictures = act(move |mut respond, _| async move {
            let mut body = respond.send_response(head().body(()).unwrap(), false).unwrap();
            for seed in 0..4 {
                body.send_data(framed(&picture(seed)), false).unwrap();
            }
            body.send_trailers(HeaderMap::from_iter([("grpc-status".parse().unwrap(), "0".parse().unwrap())])).unwrap();
        });
        let (port, _) = serve(pictures).await;
        let (messages, error) = streamed(&channel(port)).await;
        assert_eq!((messages.len(), error), (4, None));
        for (seed, message) in messages.iter().enumerate() {
            assert!(*message == picture(seed), "{seed}");
        }
    });
}

#[test]
fn 토큰이_없으면_jwk_를_남기고_에뮬레이터가_읽은_뒤_서명한_jwt_로_부른다() {
    run(async {
        let folder = temporary("soguem-jwks-");
        let (jwks, id) = (path_of(&folder), format!("soguem-{}", std::process::id()));
        let active = format!("{jwks}/active.jwk");
        let (port, requests) = serve(trailing(&[1], &[("grpc-status", "0")])).await;
        let channel = EmulatorChannel::new(EmulatorAuth { port, token: None, jwks: Some(jwks.clone()), jwk_active: Some(active.clone()) });
        let asking = rt::start({
            let unary = channel.unary(EmulatorMethod::GetStatus, vec![]);
            async move { unary.await.unwrap() }
        });
        let file = folder.path().join(format!("{id}.jwk"));
        until(|| fs::read_to_string(&file).is_ok_and(|text| text.ends_with('}'))).await.unwrap();
        wait(250).await;
        assert!(requests.borrow().is_empty());
        let written = fs::read_to_string(&file).unwrap();
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        fs::write(&active, &written).unwrap();
        assert_eq!(asking.wait().await, [1]);
        channel.unary(EmulatorMethod::GetStatus, vec![]).await.unwrap();

        let keys: Value = serde_json::from_str(&written).unwrap();
        let key = &keys["keys"][0];
        let expected = json!({ "keys": [{
            "kty": "EC", "crv": "P-256", "x": key["x"], "y": key["y"], "kid": id, "alg": "ES256", "use": "sig",
        }] });
        assert_eq!(written, expected.to_string());

        let tokens: Vec<String> = requests.borrow().iter().map(|request| request.headers[2].1.clone()).collect();
        assert_eq!(tokens[0], tokens[1]);
        let token = tokens[0].strip_prefix("Bearer ").unwrap();
        let (signed, signature) = token.rsplit_once('.').unwrap();
        let (header, payload) = signed.split_once('.').unwrap();
        let plain = |part: &str| String::from_utf8(URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap();
        assert_eq!(plain(header), format!(r#"{{"alg":"ES256","kid":"{id}"}}"#));
        let claims: Value = serde_json::from_str(&plain(payload)).unwrap();
        let methods = [
            "getStatus",
            "getScreenshot",
            "streamScreenshot",
            "sendTouch",
            "sendKey",
            "sendMouse",
            "setClipboard",
            "getDisplayConfigurations",
            "setPhysicalModel",
        ];
        let issued = claims["iat"].as_i64().unwrap();
        let expected = json!({
            "iss": "gradle-utp-emulator-control",
            "aud": methods.map(|method| format!("/android.emulation.control.EmulatorController/{method}")),
            "iat": issued,
            "exp": issued + 3605,
        });
        assert_eq!(plain(payload), expected.to_string());
        assert!((jskit::time::now_ms() / 1000 - 5 - issued).abs() < 10);

        let point = [vec![4], URL_SAFE_NO_PAD.decode(text(&key["x"])).unwrap(), URL_SAFE_NO_PAD.decode(text(&key["y"])).unwrap()].concat();
        let signature = Signature::from_slice(&URL_SAFE_NO_PAD.decode(signature).unwrap()).unwrap();
        VerifyingKey::from_sec1_bytes(&point).unwrap().verify(signed.as_bytes(), &signature).unwrap();
    });
}
