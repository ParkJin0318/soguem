use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use httpkit::{
    Address, FetchRequest, HeaderMap, HeaderName, Message, Method, Request, Response, SocketHandler, SocketOptions, WebSocket, bind, body_channel,
    connect_socket, fetch, handler, header,
};
use jskit::rt::{Listeners, blocking, sleep};
use jskit::{Result, bail, err};

use crate::css::StyleSources;
use crate::graph::Graph;
use crate::page::{PWA, Page, UI, build, report};
use crate::tools::style_packages;
use crate::workspace::{WASM, files_under, read, repo_folder, rust_folder, short_hash};

const LOOK_EVERY_MS: u64 = 400;
const EVENTS: &str = "/__dev/events";
const RELOAD: &str = "/__dev/reload.js";
const RELOAD_SCRIPT: &str = r#"let shown = null;
const events = new EventSource("/__dev/events");
events.addEventListener("page", (event) => {
  if (shown !== null && shown !== event.data) location.reload();
  shown = event.data;
});
events.addEventListener("failure", (event) => console.error(event.data));
"#;
const NOT_BUILT: &str = "<!doctype html>\n<html>\n  <head>\n    <meta charset=\"utf-8\" />\n  </head>\n  <body>화면을 아직 빌드하지 못했습니다. 터미널을 봐 주십시오.</body>\n</html>\n";
const HOP: &[HeaderName] = &[header::CONNECTION, header::TRANSFER_ENCODING, header::CONTENT_LENGTH, header::UPGRADE, header::TE, header::TRAILER];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum News {
    Page,
    Failure,
}

struct Site {
    page: &'static Page,
    api: Option<String>,
    root: PathBuf,
    news: Listeners<News>,
    failed: Cell<bool>,
}

pub fn mime(path: &Path) -> &'static str {
    match path.extension().and_then(|extension| extension.to_str()).unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "wasm" => "application/wasm",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

pub fn page_file(root: &Path, path: &str) -> Option<PathBuf> {
    let relative = percent_decoded(path.trim_start_matches('/'))?;
    let relative = Path::new(&relative);
    if relative.components().any(|part| !matches!(part, Component::Normal(_))) {
        return None;
    }
    let file = root.join(relative);
    if file.is_file() {
        return Some(file);
    }
    relative.extension().is_none().then(|| root.join("index.html"))
}

fn percent_decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        if first == b'%' {
            let digits = std::str::from_utf8(after.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(digits, 16).ok()?);
            rest = &after[2..];
        } else {
            bytes.push(first);
            rest = after;
        }
    }
    String::from_utf8(bytes).ok()
}

pub fn with_reload(html: &str) -> String {
    html.replacen("</head>", &format!("  <script type=\"module\" src=\"{RELOAD}\"></script>\n  </head>"), 1)
}

impl Site {
    fn shown(&self) -> String {
        std::fs::read(self.root.join("index.html")).map(|index| short_hash(&index)).unwrap_or_default()
    }

    fn text_of(&self, news: News) -> String {
        match news {
            News::Page => format!("event: page\ndata: {}\n\n", self.shown()),
            News::Failure => "event: failure\ndata: 빌드가 실패했습니다. 터미널을 봐 주십시오.\n\n".to_owned(),
        }
    }

    fn events(self: &Rc<Self>) -> Response {
        let (sender, body) = body_channel();
        sender.send(self.text_of(News::Page));
        if self.failed.get() {
            sender.send(self.text_of(News::Failure));
        }
        let gone = sender.cancelled();
        let site = self.clone();
        let stop = self.news.add(move |news| {
            sender.send(site.text_of(*news));
        });
        gone.on_abort(move || stop());
        Response::stream(200, body).with(header::CONTENT_TYPE, "text/event-stream").with(header::CACHE_CONTROL, "no-cache")
    }

    fn file(&self, path: &str) -> Result<Response> {
        let Some(file) = page_file(&self.root, path) else { return Ok(Response::text(404, "없는 파일입니다")) };
        if !file.is_file() {
            return Ok(Response::text(503, with_reload(NOT_BUILT)).with(header::CONTENT_TYPE, "text/html; charset=utf-8"));
        }
        let content = read(&file)?;
        let content = if file.ends_with("index.html") { with_reload(&String::from_utf8(content)?).into_bytes() } else { content };
        Ok(Response::bytes(200, content).with(header::CONTENT_TYPE, mime(&file)).with(header::CACHE_CONTROL, "no-cache"))
    }

    async fn serve(self: Rc<Self>, request: Request) -> Response {
        if let Some(api) = self.api.as_deref()
            && (request.path() == "/api" || request.path().starts_with("/api/"))
        {
            return forward(&request, api).await.unwrap_or_else(|error| Response::text(502, format!("서버({api})에 닿지 못했습니다: {}", error.message())));
        }
        if !matches!(request.method, Method::GET | Method::HEAD) {
            return Response::text(405, "GET only");
        }
        match request.path() {
            EVENTS => self.events(),
            RELOAD => Response::text(200, RELOAD_SCRIPT).with(header::CONTENT_TYPE, "text/javascript; charset=utf-8").with(header::CACHE_CONTROL, "no-cache"),
            path => self.file(path).unwrap_or_else(|error| Response::text(500, error.message())),
        }
    }
}

fn target(request: &Request) -> String {
    match request.url.query() {
        Some(query) => format!("{}?{query}", request.path()),
        None => request.path().to_owned(),
    }
}

pub async fn forward(request: &Request, api: &str) -> Result<Response> {
    if request.wants_upgrade() {
        return forward_socket(request, api).await;
    }
    let mut onward = FetchRequest::new(request.method.clone(), format!("http://{api}{}", target(request))).signal(request.signal.clone());
    onward.headers = passed(&request.headers);
    let body = request.bytes().await?;
    if !body.is_empty() {
        onward = onward.body(body);
    }
    let answer = fetch(onward).await?;
    let mut response = Response::stream(answer.status, answer.stream()?);
    response.headers = passed(&answer.headers);
    Ok(response)
}

fn passed(headers: &HeaderMap) -> HeaderMap {
    headers.iter().filter(|(name, _)| !HOP.contains(name)).map(|(name, value)| (name.clone(), value.clone())).collect()
}

#[derive(Default)]
struct End {
    socket: RefCell<Option<Rc<WebSocket>>>,
    waiting: RefCell<Vec<Message>>,
    closed: RefCell<Option<(u16, String)>>,
}

fn pass(socket: &WebSocket, message: Message) {
    match message {
        Message::Text(text) => socket.send_text(text),
        Message::Binary(bytes) => socket.send(bytes),
    };
}

pub fn sendable_code(code: u16) -> u16 {
    match code {
        1005 => 1000,
        1004 | 1006 | 1015 => 1011,
        code => code,
    }
}

impl End {
    fn attach(&self, socket: &Rc<WebSocket>) {
        for message in self.waiting.take() {
            pass(socket, message);
        }
        if let Some((code, reason)) = self.closed.take() {
            socket.close(code, &reason);
            return;
        }
        self.socket.replace(Some(socket.clone()));
    }

    fn send(&self, message: Message) {
        let socket = self.socket.borrow().clone();
        match socket {
            Some(socket) => pass(&socket, message),
            None => self.waiting.borrow_mut().push(message),
        }
    }

    fn close(&self, code: u16, reason: &str) {
        let socket = self.socket.borrow_mut().take();
        match socket {
            Some(socket) => socket.close(sendable_code(code), reason),
            None => {
                self.closed.replace(Some((sendable_code(code), reason.to_owned())));
            }
        }
    }
}

struct Relay {
    own: Rc<End>,
    other: Rc<End>,
}

impl SocketHandler for Relay {
    fn open(&self, socket: &Rc<WebSocket>) {
        self.own.attach(socket);
    }

    fn message(&self, _socket: &Rc<WebSocket>, message: Message) {
        self.other.send(message);
    }

    fn close(&self, _socket: &Rc<WebSocket>, code: u16, reason: &str) {
        self.own.socket.take();
        self.other.close(code, reason);
    }
}

async fn forward_socket(request: &Request, api: &str) -> Result<Response> {
    let mut headers = passed(&request.headers);
    for name in [header::SEC_WEBSOCKET_KEY, header::SEC_WEBSOCKET_VERSION, header::SEC_WEBSOCKET_EXTENSIONS] {
        headers.remove(name);
    }
    let (browser, server) = (Rc::new(End::default()), Rc::new(End::default()));
    let to_server = Rc::new(Relay { own: server.clone(), other: browser.clone() });
    connect_socket(&format!("ws://{api}{}", target(request)), to_server, SocketOptions { headers, ..SocketOptions::default() }).await?;
    let to_browser = Rc::new(Relay { own: browser, other: server.clone() });
    request.upgrade(to_browser, SocketOptions::default()).ok_or_else(|| {
        server.close(1011, "");
        err!("WebSocket 으로 바꾸지 못했습니다")
    })
}

async fn watched(page: &Page) -> Result<Vec<PathBuf>> {
    let graph = Graph::load(WASM).await?;
    let local = graph.behind(&[page.package])?.into_iter().filter(|package| package.local);
    let mut places: Vec<PathBuf> = local.flat_map(|package| [package.folder.join("src"), package.folder.join("Cargo.toml")]).collect();
    places.extend([page.folder(), repo_folder().join(page.public)]);
    let sheets = StyleSources::of(&page.folder().join("styles.css"), &style_packages().await?)?;
    places.extend(sheets.sheets);
    places.extend(sheets.files.into_values());
    Ok(places)
}

pub fn fingerprint(places: &[PathBuf]) -> u64 {
    let mut hasher = DefaultHasher::new();
    for place in places {
        let files = if place.is_dir() { files_under(place).unwrap_or_default() } else { vec![place.clone()] };
        for file in files {
            file.hash(&mut hasher);
            if let Ok(about) = file.metadata() {
                (about.len(), about.modified().ok()).hash(&mut hasher);
            }
        }
    }
    hasher.finish()
}

async fn look(places: &[PathBuf]) -> Result<u64> {
    let places = places.to_vec();
    blocking(move || fingerprint(&places)).await
}

async fn rebuild(site: &Site) {
    let started = std::time::Instant::now();
    println!("▸ 빌드 중 …");
    match build(site.page, true, &site.root).await {
        Ok(assets) => {
            report(&site.root, &assets);
            println!("▸ {:.1}초 걸렸습니다", started.elapsed().as_secs_f64());
            site.failed.set(false);
            site.news.emit(&News::Page);
        }
        Err(error) => {
            eprintln!("{}\n▸ 고치면 다시 빌드합니다", error.message());
            site.failed.set(true);
            site.news.emit(&News::Failure);
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Options {
    pub page: &'static str,
    pub port: u16,
    pub api: Option<String>,
}

fn page_named(name: &str) -> &'static Page {
    if name == PWA.name { &PWA } else { &UI }
}

pub fn options(args: Vec<String>) -> Result<Options> {
    let mut page = &UI;
    let mut port = None;
    let mut api = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "ui" => page = &UI,
            "pwa" => page = &PWA,
            "--port" => port = Some(args.next().and_then(|port| port.parse().ok()).ok_or_else(|| err!("--port 뒤에 포트 번호를 적어 주십시오"))?),
            "--api" => api = Some(args.next().filter(|api| api.contains(':')).ok_or_else(|| err!("--api 뒤에 서버 주소(호스트:포트)를 적어 주십시오"))?),
            other => bail!("모르는 옵션입니다: {other}"),
        }
    }
    if api.is_some() && page.api.is_none() {
        bail!("--api 는 pwa 에서만 씁니다");
    }
    let api = page.api.map(|known| api.unwrap_or_else(|| known.to_owned()));
    Ok(Options { page: page.name, port: port.unwrap_or(page.port), api })
}

pub async fn command(args: Vec<String>) -> Result<i32> {
    let options = options(args)?;
    let page = page_named(options.page);
    let site = Rc::new(Site { page, api: options.api, root: page.output(), news: Listeners::new(), failed: Cell::new(false) });
    let serving = site.clone();
    let server = bind(Address::loopback(options.port), handler(move |request| serving.clone().serve(request)))?;
    println!("▸ http://127.0.0.1:{} — 파일을 고치면 다시 빌드하고 화면을 새로 부릅니다", server.port());
    loop {
        let places = watched(page).await.unwrap_or_else(|error| {
            eprintln!("{}", error.message());
            vec![rust_folder().join("crates"), page.folder()]
        });
        let before = look(&places).await?;
        rebuild(&site).await;
        while look(&places).await? == before {
            sleep(LOOK_EVERY_MS).await;
        }
    }
}
