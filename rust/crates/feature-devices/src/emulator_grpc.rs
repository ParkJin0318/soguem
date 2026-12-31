use std::cell::{Cell, RefCell};
use std::fmt;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::rc::Rc;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::{Buf, Bytes, BytesMut};
use futures::FutureExt;
use h2::Reason;
use h2::client::SendRequest;
use http::{HeaderMap, Request, StatusCode};
use jskit::rt::{self, Deferred, LocalFuture};
use jskit::{Error, Result, bail, json, num, time, value};
use p256::SecretKey;
use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::Generate;
use p256::elliptic_curve::sec1::ToSec1Point;
use percent_encoding::percent_decode_str;
use server_data::sys;
use shared_base::t;
use tokio::net::TcpStream;

const SERVICE: &str = "/android.emulation.control.EmulatorController";
const JWT_ISSUER: &str = "gradle-utp-emulator-control";
const JWT_LIFETIME_SECONDS: i64 = 3_600;
const JWK_PICKUP_MS: i64 = 5_000;
const UNARY_TIMEOUT_MS: u64 = 15_000;

jskit::string_enum! {
    pub enum EmulatorMethod {
        GetStatus = "getStatus",
        GetScreenshot = "getScreenshot",
        StreamScreenshot = "streamScreenshot",
        SendTouch = "sendTouch",
        SendKey = "sendKey",
        SendMouse = "sendMouse",
        SetClipboard = "setClipboard",
        GetDisplayConfigurations = "getDisplayConfigurations",
        SetPhysicalModel = "setPhysicalModel",
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EmulatorAuth {
    pub port: u16,
    pub token: Option<String>,
    pub jwks: Option<String>,
    pub jwk_active: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GrpcError {
    pub code: i64,
    pub message: String,
}

impl GrpcError {
    fn new(code: i64, message: String) -> Self {
        GrpcError { code, message }
    }

    fn lost(method: EmulatorMethod) -> Self {
        Self::new(1, t!("{method}: connection lost", method = method.as_str()))
    }
}

impl fmt::Display for GrpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for GrpcError {}

#[derive(Default)]
pub struct GrpcFrameReader {
    buffer: BytesMut,
}

impl GrpcFrameReader {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, chunk: &[u8], mut emit: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
        self.buffer.extend_from_slice(chunk);
        while self.buffer.len() >= 5 {
            let length = (&self.buffer[1..5]).get_u32() as usize;
            if self.buffer.len() < 5 + length {
                return Ok(());
            }
            let frame = self.buffer.split_to(5 + length);
            emit(&frame[5..])?;
        }
        Ok(())
    }
}

fn frame(message: &[u8]) -> Bytes {
    let mut out = Vec::with_capacity(message.len() + 5);
    out.push(0);
    out.extend((message.len() as u32).to_be_bytes());
    out.extend_from_slice(message);
    Bytes::from(out)
}

#[derive(Clone)]
pub struct ServerStream {
    cancelled: Deferred<()>,
}

impl ServerStream {
    pub fn cancel(&self) {
        self.cancelled.resolve(());
    }
}

struct Session {
    client: Deferred<Result<SendRequest<Bytes>>>,
    closed: Rc<Cell<bool>>,
}

impl Session {
    fn takes_calls(&self) -> bool {
        let turned_away = |client: SendRequest<Bytes>| matches!(client.ready().now_or_never(), Some(Err(_)));
        !self.closed.get() && self.client.peek().is_none_or(|client| client.is_ok_and(|client| !turned_away(client)))
    }
}

struct Jwt {
    value: String,
    expires: i64,
}

type OnEnd = Box<dyn FnOnce(Option<Error>)>;

struct Status {
    method: EmulatorMethod,
    done: RefCell<Option<OnEnd>>,
}

impl Status {
    fn finish(&self, error: Option<Error>) {
        if let Some(done) = self.done.take() {
            done(error);
        }
    }

    fn check(&self, headers: &HeaderMap) {
        let text = |name: &str| headers.get(name).map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned());
        let Some(status) = text("grpc-status") else { return };
        let code = num::parse(&status);
        if code == 0.0 {
            self.finish(None);
            return;
        }
        let message = text("grpc-message").unwrap_or_else(|| t!("gRPC status {code}", code = code));
        let message = percent_decode_str(&message).decode_utf8().map_or_else(|_| message.clone(), |plain| plain.into_owned());
        self.finish(Some(GrpcError::new(code as i64, format!("{}: {message}", self.method)).into()));
    }
}

pub struct EmulatorChannel {
    auth: EmulatorAuth,
    session: RefCell<Option<Session>>,
    jwt: RefCell<Option<Jwt>>,
    key: RefCell<Option<Deferred<Result<Rc<SigningKey>>>>>,
    streams: Rc<RefCell<Vec<ServerStream>>>,
}

impl EmulatorChannel {
    pub fn new(auth: EmulatorAuth) -> Rc<Self> {
        Rc::new(EmulatorChannel { auth, session: RefCell::default(), jwt: RefCell::default(), key: RefCell::default(), streams: Rc::default() })
    }

    pub fn unary(self: &Rc<Self>, method: EmulatorMethod, request: Vec<u8>) -> LocalFuture<Result<Vec<u8>>> {
        let channel = self.clone();
        rt::boxed(async move {
            let authorization = channel.authorization().await?;
            let reply = Rc::new(RefCell::new(Vec::new()));
            let ended = Deferred::new();
            let (last, end) = (reply.clone(), ended.clone());
            let keep = move |message: &[u8]| {
                last.replace(message.to_vec());
                Ok(())
            };
            let stream = channel.call(method, &authorization, &request, keep, move |error| {
                end.resolve(error);
            });
            match rt::within(UNARY_TIMEOUT_MS, ended.wait()).await {
                None => {
                    stream.cancel();
                    Err(GrpcError::new(4, t!("{method}: no response", method = method.as_str())).into())
                }
                Some(Some(error)) => Err(error),
                Some(None) => Ok(reply.take()),
            }
        })
    }

    pub fn server_stream(
        self: &Rc<Self>,
        method: EmulatorMethod,
        request: Vec<u8>,
        on_message: impl FnMut(&[u8]) -> Result<()> + 'static,
        on_end: impl FnOnce(Option<Error>) + 'static,
    ) -> LocalFuture<Result<ServerStream>> {
        let channel = self.clone();
        rt::boxed(async move {
            let authorization = channel.authorization().await?;
            Ok(channel.call(method, &authorization, &request, on_message, on_end))
        })
    }

    pub fn close(&self) {
        for stream in self.streams.take() {
            stream.cancel();
        }
        self.session.take();
    }

    fn call(
        &self,
        method: EmulatorMethod,
        authorization: &str,
        request: &[u8],
        on_message: impl FnMut(&[u8]) -> Result<()> + 'static,
        on_end: impl FnOnce(Option<Error>) + 'static,
    ) -> ServerStream {
        let stream = ServerStream { cancelled: Deferred::new() };
        self.streams.borrow_mut().push(stream.clone());
        let head = Request::post(format!("http://127.0.0.1:{}{SERVICE}/{method}", self.auth.port))
            .version(http::Version::HTTP_2)
            .header("content-type", "application/grpc")
            .header("te", "trailers")
            .header("authorization", authorization)
            .body(());
        let (client, streams, open) = (self.client(), self.streams.clone(), stream.clone());
        let body = frame(request);
        rt::spawn(async move {
            let status = Status { method, done: RefCell::new(Some(Box::new(on_end))) };
            let talked = match head {
                Ok(head) => rt::caught(talk(client, head, body, &open.cancelled, &status, on_message)).await.flatten(),
                Err(error) => Err(error.into()),
            };
            streams.borrow_mut().retain(|known| !known.cancelled.same(&open.cancelled));
            status.finish(Some(talked.err().unwrap_or_else(|| GrpcError::lost(method).into())));
        });
        stream
    }

    fn client(&self) -> Deferred<Result<SendRequest<Bytes>>> {
        let mut session = self.session.borrow_mut();
        if let Some(known) = session.as_ref().filter(|session| session.takes_calls()) {
            return known.client.clone();
        }
        let (client, closed) = (Deferred::new(), Rc::new(Cell::new(false)));
        *session = Some(Session { client: client.clone(), closed: closed.clone() });
        let (port, connected) = (self.auth.port, client.clone());
        rt::spawn(async move {
            match connect(port).await {
                Err(error) => {
                    connected.resolve(Err(error));
                }
                Ok((client, connection)) => {
                    connected.resolve(Ok(client));
                    drop(connected);
                    let _ = connection.await;
                }
            }
            closed.set(true);
        });
        client
    }

    async fn authorization(&self) -> Result<String> {
        Ok(format!("Bearer {}", self.credential().await?))
    }

    async fn credential(&self) -> Result<String> {
        if let Some(token) = &self.auth.token {
            return Ok(token.clone());
        }
        let now = time::now_ms().div_euclid(1000);
        if let Some(jwt) = self.jwt.borrow().as_ref().filter(|jwt| jwt.expires - 60 > now) {
            return Ok(jwt.value.clone());
        }
        let Some(jwks) = self.auth.jwks.clone() else {
            bail!("{}", t!("The emulator's gRPC credentials (token or JWK folder) are missing"));
        };
        let active = self.auth.jwk_active.clone();
        let key = self.key.borrow_mut().get_or_insert_with(|| rt::start(register_key(jwks, active))).clone();
        let key = key.wait().await?;
        let header = URL_SAFE_NO_PAD.encode(json::stringify(&value!({ "alg": "ES256", "kid": key_id() })));
        let methods: Vec<String> = EmulatorMethod::ALL.iter().map(|method| format!("{SERVICE}/{method}")).collect();
        let payload = URL_SAFE_NO_PAD.encode(json::stringify(&value!({
            "iss": JWT_ISSUER, "aud": methods, "iat": now - 5, "exp": now + JWT_LIFETIME_SECONDS,
        })));
        let signed = format!("{header}.{payload}");
        let signature: Signature = key.sign(signed.as_bytes());
        let value = format!("{signed}.{}", URL_SAFE_NO_PAD.encode(signature.to_bytes()));
        self.jwt.replace(Some(Jwt { value: value.clone(), expires: now + JWT_LIFETIME_SECONDS }));
        Ok(value)
    }
}

async fn connect(port: u16) -> Result<(SendRequest<Bytes>, h2::client::Connection<TcpStream, Bytes>)> {
    let socket = match TcpStream::connect(("127.0.0.1", port)).await {
        Ok(socket) => socket,
        Err(error) => {
            let code = match error.kind() {
                ErrorKind::ConnectionRefused => "ECONNREFUSED".to_owned(),
                _ => sys::system_error(&error, "connect", "").code,
            };
            bail!("The pending stream has been canceled (caused by: connect {code} 127.0.0.1:{port})");
        }
    };
    socket.set_nodelay(true)?;
    Ok(h2::client::handshake(socket).await?)
}

async fn talk(
    client: Deferred<Result<SendRequest<Bytes>>>,
    head: Request<()>,
    body: Bytes,
    cancelled: &Deferred<()>,
    status: &Status,
    on_message: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let lost = |_: h2::Error| Error::from(GrpcError::lost(status.method));
    let connected = async move { client.wait().await?.ready().await.map_err(lost) };
    let mut client = tokio::select! {
        biased;
        () = cancelled.wait() => return Ok(()),
        client = connected => client?,
    };
    let (response, mut sender) = client.send_request(head, false).map_err(lost)?;
    drop(client);
    sender.send_data(body, true).map_err(lost)?;
    let outcome = tokio::select! {
        biased;
        () = cancelled.wait() => Ok(()),
        outcome = receive(response, status, on_message) => match outcome {
            Ok(()) => return Ok(()),
            Err(error) => Err(error),
        },
    };
    sender.send_reset(Reason::NO_ERROR);
    outcome
}

async fn receive(response: h2::client::ResponseFuture, status: &Status, mut on_message: impl FnMut(&[u8]) -> Result<()>) -> Result<()> {
    let Ok(response) = response.await else { return Ok(()) };
    if response.status() == StatusCode::OK {
        status.check(response.headers());
    } else {
        status.finish(Some(GrpcError::new(14, format!("{}: HTTP {}", status.method, response.status().as_u16())).into()));
    }
    let mut body = response.into_body();
    let mut reader = GrpcFrameReader::new();
    while let Some(chunk) = body.data().await {
        let Ok(chunk) = chunk else { return Ok(()) };
        if body.flow_control().release_capacity(chunk.len()).is_err() {
            return Ok(());
        }
        reader.push(&chunk, &mut on_message)?;
    }
    if let Ok(Some(trailers)) = body.trailers().await {
        status.check(&trailers);
    }
    Ok(())
}

async fn register_key(directory: String, active: Option<String>) -> Result<Rc<SigningKey>> {
    let secret = SecretKey::generate();
    let point = secret.public_key().to_sec1_point(false);
    let point = point.as_bytes();
    let (x, y) = (URL_SAFE_NO_PAD.encode(&point[1..33]), URL_SAFE_NO_PAD.encode(&point[33..65]));
    let id = key_id();
    let keys = value!({ "keys": [{ "kty": "EC", "crv": "P-256", "x": x, "y": y, "kid": id, "alg": "ES256", "use": "sig" }] });
    let path = sys::join(&[&directory, &format!("{id}.jwk")]);
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)
        .and_then(|mut file| file.write_all(json::stringify(&keys).as_bytes()))
        .map_err(|error| sys::system_error(&error, "open", &format!("'{path}'")))?;
    if let Some(active) = active {
        let deadline = time::now_ms() + JWK_PICKUP_MS;
        while time::now_ms() < deadline {
            if sys::exists(&active) && sys::read_text(&active)?.contains(&id) {
                break;
            }
            rt::sleep(100).await;
        }
    }
    Ok(Rc::new(SigningKey::from(secret)))
}

fn key_id() -> String {
    format!("soguem-{}", std::process::id())
}
