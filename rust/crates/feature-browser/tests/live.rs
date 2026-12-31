mod support;

use std::cell::RefCell;
use std::env;
use std::rc::Rc;

use feature_browser::{
    BrowserCenter, BrowserCenterInit, BrowserCli, BrowserCliInit, BrowserDomains, BrowserOpenOptions, BrowserParts, BrowserScreenshotOptions, BrowserTimeouts,
};
use httpkit::{Address, Bytes, Response, bind, handler};
use indexmap::{IndexMap, IndexSet};
use jskit::{json, rt, time};
use serde_json::{Value, json as value};
use server_data::ShellProcessRunner;
use server_host::StreamPeer;
use shared_protocol::decode_browser_frame;
use support::{call_tool, run};

const ONE: &str = "LIVE0001-SESSION";
const TWO: &str = "LIVE0002-SESSION";

const PAGE: &str = r#"<!doctype html><title>Live</title><style>body{margin:0}#name{position:absolute;left:20px;top:20px;width:200px;height:30px}#go{position:absolute;left:20px;top:80px;width:120px;height:40px}</style>
<input id="name"><button id="go" onclick="document.title='clicked'">Go</button>"#;

#[derive(Default)]
struct Peer {
    frames: RefCell<Vec<Bytes>>,
}

impl StreamPeer for Peer {
    fn send(&self, data: Bytes) {
        self.frames.borrow_mut().push(data);
    }

    fn send_text(&self, _text: &str) {}

    fn buffered(&self) -> usize {
        0
    }

    fn close(&self, _reason: Option<&str>) {}
}

async fn until<T>(mut read: impl AsyncFnMut() -> T, done: impl Fn(&T) -> bool) -> T {
    let deadline = time::now_ms() + 10_000;
    loop {
        let value = read().await;
        if done(&value) || time::now_ms() > deadline {
            return value;
        }
        rt::sleep(100).await;
    }
}

#[test]
#[ignore = "진짜 agent-browser 와 Chrome 이 있어야 한다: AGENT_BROWSER_BIN, AGENT_BROWSER_CHROME"]
fn 두_세션이_한_chrome_에서_제_탭을_쥐고_패널의_입력과_프레임이_오간다() {
    let binary = env::var("AGENT_BROWSER_BIN").expect("AGENT_BROWSER_BIN");
    let chrome = env::var("AGENT_BROWSER_CHROME").expect("AGENT_BROWSER_CHROME");
    run(async move {
        let http = bind(Address::loopback(0), handler(|_| async { Response::text(200, PAGE).with("content-type", "text/html; charset=utf-8") })).unwrap();
        let url = format!("http://localhost:{}/", http.port());
        let root = tempfile::Builder::new().prefix("soguem-browser-live-").tempdir().unwrap();
        let at = |name: &str| root.path().join(name).to_string_lossy().into_owned();
        let sockets = format!("/tmp/soguem-ab-live-{}", std::process::id());
        let center = BrowserCenter::new(BrowserCenterInit {
            cli: BrowserCli::new(BrowserCliInit {
                binary: Rc::new(move || Some(binary.clone())),
                chrome: Rc::new(move || Some(chrome.clone())),
                home: at("home"),
                cwd: root.path().to_string_lossy().into_owned(),
                socket_directory: sockets.clone(),
                runner: Rc::new(ShellProcessRunner),
            }),
            publish: Rc::new(|_, _| {}),
            emit: Rc::new(|_, _| {}),
            readiness: Rc::new(|| BrowserParts { binary: true, chrome: true }),
            profile: at("profile"),
            shots: at("shots"),
            socket_directory: sockets,
            domains: BrowserDomains { load: Rc::new(|| Ok(Vec::new())), save: Rc::new(|_| Ok(())) },
            connect: None,
            timeouts: BrowserTimeouts::default(),
        })
        .unwrap();
        let work = rt::start(drive(center.clone(), url));
        let finished = rt::within(110_000, work.wait()).await;
        center.close().await.unwrap();
        http.stop(true);
        assert!(finished.is_some(), "끝까지 돌지 않았다");
    });
}

async fn drive(center: Rc<BrowserCenter>, url: String) {
    let call = |name: &'static str, args: Value| {
        let center = center.clone();
        async move { call_tool(&center, ONE, name, args).await }
    };
    let urls = |session: &str| center.tabs(session).into_iter().map(|tab| tab.url).collect::<Vec<_>>();
    assert!(!call("browser_open", value!({ "url": url })).await.is_error);
    center.open(TWO, "about:blank", BrowserOpenOptions::default()).await.unwrap();
    assert_eq!(urls(ONE), [url]);
    assert_eq!(urls(TWO), ["about:blank"]);

    assert!(call("browser_snapshot", value!({})).await.text.contains("button \"Go\""));
    assert!(!call("browser_fill", value!({ "target": "#name", "text": "--dash" })).await.is_error);
    assert_eq!(call("browser_get", value!({ "what": "value", "target": "#name" })).await.text, "--dash");

    let peer = Rc::new(Peer::default());
    let stream = center.open_screen(&IndexMap::from([("session".to_owned(), ONE.to_owned())]), peer.clone()).unwrap();
    let send = |message: Value| stream.message(&json::stringify(&message));
    until(async || peer.frames.borrow().len(), |count| *count > 0).await;
    send(value!({ "type": "viewport", "width": 600, "height": 400, "scale": 1 }));
    let size = async || {
        let frames = peer.frames.borrow();
        frames.last().and_then(|frame| decode_browser_frame(frame).map(|frame| (frame.width, frame.height)))
    };
    assert_eq!(until(size, |size| *size == Some((600, 400))).await, Some((600, 400)));
    call("browser_fill", value!({ "target": "#name", "text": "" })).await;
    send(value!({ "type": "mouse", "event": "mousePressed", "x": 60, "y": 35, "button": "left", "buttons": 1, "clickCount": 1 }));
    send(value!({ "type": "mouse", "event": "mouseReleased", "x": 60, "y": 35, "button": "left", "buttons": 0, "clickCount": 1 }));
    rt::sleep(200).await;
    send(value!({ "type": "text", "text": "한글" }));
    send(value!({ "type": "key", "event": "keyDown", "key": "a", "code": "KeyA", "text": "a", "keyCode": 65 }));
    send(value!({ "type": "key", "event": "keyUp", "key": "a", "code": "KeyA", "keyCode": 65 }));
    let typed = until(async || call("browser_get", value!({ "what": "value", "target": "#name" })).await.text, |text| text == "한글a").await;
    assert_eq!(typed, "한글a");

    let picked = rt::start(center.pick(ONE));
    rt::sleep(500).await;
    send(value!({ "type": "mouse", "event": "mouseMoved", "x": 70, "y": 100 }));
    send(value!({ "type": "mouse", "event": "mousePressed", "x": 70, "y": 100, "button": "left", "buttons": 1, "clickCount": 1 }));
    send(value!({ "type": "mouse", "event": "mouseReleased", "x": 70, "y": 100, "button": "left", "buttons": 0, "clickCount": 1 }));
    let picked = picked.wait().await.unwrap().unwrap();
    assert_eq!((picked.selector.as_str(), picked.text.as_str()), ("#go", "Go"));
    assert_eq!(call("browser_get", value!({ "what": "title" })).await.text, "Live");
    stream.close();

    let shot = center.screenshot(ONE, BrowserScreenshotOptions::default()).await.unwrap();
    assert!(shot.image.map_or(0, |image| image.len()) > 100);
    center.retain(&IndexSet::from([TWO.to_owned()]));
    until(async || center.tabs(ONE).len(), |count| *count == 0).await;
}
