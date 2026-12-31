use std::cell::{Cell, RefCell};
use std::future::ready;
use std::rc::Rc;

use futures::FutureExt;
use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use jskit::{Value, json, num, time};
use shared_base::{MODULE_CATALOG, default_sidebar};
use shared_protocol::{
    AppModuleValue, AppSectionValue, AppStateValue, BROWSER_SCREEN_STREAM, BROWSER_STATUS_TOPIC, BrowserInput, BrowserPickedElement, BrowserReadiness,
    BrowserSessionValue, BrowserStatusValue, BrowserTabView, Intent, browser_frame, browser_open_topic, browser_session_topic, host_of, intents,
    is_trusted_url, parse_browser_input,
};
use shared_session::{PreviewServerState, PreviewServerStatus, PreviewState, preview_topic};
use ui_base::{ClaimedTopics, DaemonClient, Incoming, answer_intents, claim_topics, document, fixture_scene, later, sleep, window};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, CanvasRenderingContext2d, HtmlCanvasElement, WebSocket};

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

const SESSION_ID: &str = "fixture-session";

fn tab(id: &str, title: &str, url: &str, active: bool) -> BrowserTabView {
    BrowserTabView { id: id.to_owned(), title: title.to_owned(), url: url.to_owned(), active }
}

fn open_tabs() -> Vec<BrowserTabView> {
    vec![tab("T1", "soguem — 대시보드", "http://localhost:5173/", false), tab("T2", "Pull requests · soguem", "https://github.com/pulls", true)]
}

fn preview() -> PreviewState {
    PreviewState {
        configurations: ["client", "storybook"].map(str::to_owned).to_vec(),
        detected: false,
        servers: vec![PreviewServerState {
            name: "client".to_owned(),
            status: PreviewServerStatus::Running,
            url: Some("http://localhost:5173/".to_owned()),
            port: Some(5173),
            error: None,
        }],
        ..PreviewState::default()
    }
}

fn app_state() -> AppStateValue {
    let sections = MODULE_CATALOG.iter().flat_map(|spec| &spec.sections);
    AppStateValue {
        bootstrapped: true,
        sidebar: default_sidebar(),
        sections: sections.map(|section| AppSectionValue { id: section.id.clone(), group: section.group }).collect(),
        modules: MODULE_CATALOG
            .iter()
            .map(|spec| AppModuleValue {
                id: spec.id.clone(),
                title: spec.title(),
                description: spec.description(),
                requires: spec.requires.clone(),
                enabled: true,
            })
            .collect(),
        ..AppStateValue::default()
    }
}

fn status_of(scene: &str) -> BrowserStatusValue {
    if scene == "browser-missing" {
        return BrowserStatusValue {
            state: BrowserReadiness::Missing,
            title: Some("agent-browser 가 없습니다".to_owned()),
            detail: Some("설정의 준비 상태에서 내장 브라우저를 설치해 주십시오.".to_owned()),
            version: None,
        };
    }
    BrowserStatusValue { state: BrowserReadiness::Ready, title: None, detail: None, version: Some("0.45.0".to_owned()) }
}

async fn page_frame(tab: BrowserTabView, width: i64, height: i64) -> Result<Vec<u8>, JsValue> {
    let ratio = window().device_pixel_ratio();
    let scale = if ratio.is_nan() || ratio == 0.0 { 1.0 } else { ratio };
    let (wide, high) = (width as f64, height as f64);
    let canvas: HtmlCanvasElement = document().create_element("canvas")?.unchecked_into();
    canvas.set_width(num::round(wide * scale) as u32);
    canvas.set_height(num::round(high * scale) as u32);
    let pen: CanvasRenderingContext2d = canvas.get_context("2d")?.ok_or(JsValue::NULL)?.unchecked_into();
    pen.scale(scale, scale)?;
    pen.set_fill_style_str("#ffffff");
    pen.fill_rect(0.0, 0.0, wide, high);
    pen.set_fill_style_str("#f6f8fa");
    pen.fill_rect(0.0, 0.0, wide, 56.0);
    pen.set_fill_style_str("#1f2328");
    pen.set_font("600 16px -apple-system, sans-serif");
    pen.fill_text(&tab.title, 20.0, 34.0)?;
    pen.set_font("13px -apple-system, sans-serif");
    for row in 0..8 {
        let y = 96.0 + f64::from(row) * 52.0;
        if y > high - 20.0 {
            break;
        }
        pen.set_fill_style_str("#d1d9e0");
        pen.fill_rect(20.0, y - 18.0, wide - 40.0, 0.5);
        pen.set_fill_style_str(if row == 0 { "#0969da" } else { "#1f2328" });
        let line =
            if row == 0 { "브라우저 패널을 서버의 Chrome 으로 옮긴다".to_owned() } else { format!("항목 {} — 열린 변경", row + 1) };
        pen.fill_text(&line, 20.0, y + 6.0)?;
    }
    let encoded = Promise::new(&mut |resolve, _| {
        let _ = canvas.to_blob_with_type_and_encoder_options(&resolve, "image/jpeg", &0.8.into());
    });
    let blob: Blob = JsFuture::from(encoded).await?.dyn_into()?;
    let jpeg = Uint8Array::new(&JsFuture::from(blob.array_buffer()).await?);
    Ok(browser_frame(width, height, &jpeg.to_vec()))
}

#[derive(Clone)]
struct FakeSocket(Object);

impl FakeSocket {
    fn new(sent: impl Fn(String) + 'static, closed: impl Fn() + 'static) -> Self {
        let socket = Object::new();
        let members: [(&str, JsValue); 6] = [
            ("readyState", 1.into()),
            ("binaryType", "arraybuffer".into()),
            ("onmessage", JsValue::NULL),
            ("onclose", JsValue::NULL),
            ("send", Closure::<dyn Fn(String)>::new(sent).into_js_value()),
            ("close", Closure::<dyn Fn()>::new(closed).into_js_value()),
        ];
        for (name, value) in members {
            let _ = Reflect::set(&socket, &name.into(), &value);
        }
        FakeSocket(socket)
    }

    fn deliver(&self, data: &JsValue) {
        let listener = Reflect::get(&self.0, &"onmessage".into()).ok().and_then(|listener| listener.dyn_into::<Function>().ok());
        if let Some(listener) = listener {
            let event = Object::new();
            let _ = Reflect::set(&event, &"data".into(), data);
            let _ = listener.call1(&self.0, &event);
        }
    }
}

struct Stage {
    topics: ClaimedTopics,
    tabs: RefCell<Vec<BrowserTabView>>,
    allowed: RefCell<Vec<String>>,
    size: Cell<(i64, i64)>,
    sockets: RefCell<Vec<(u64, FakeSocket)>>,
    opened: Cell<u64>,
}

impl Stage {
    fn active(&self) -> Option<BrowserTabView> {
        self.tabs.borrow().iter().find(|tab| tab.active).cloned()
    }

    fn session(&self) -> BrowserSessionValue {
        let active = self.active();
        BrowserSessionValue {
            tabs: self.tabs.borrow().clone(),
            trusted: active.as_ref().is_none_or(|tab| is_trusted_url(&tab.url, &self.allowed.borrow())),
            host: active.and_then(|tab| host_of(&tab.url)).filter(|host| host != "localhost"),
            ..BrowserSessionValue::default()
        }
    }

    fn paint(self: &Rc<Self>) {
        let Some(tab) = self.active() else { return };
        let ((width, height), stage) = (self.size.get(), self.clone());
        spawn_local(async move {
            let Ok(frame) = page_frame(tab, width, height).await else { return };
            let sockets = stage.sockets.borrow().clone();
            for (_, socket) in sockets {
                socket.deliver(&Uint8Array::from(&frame[..]).buffer());
            }
        });
    }

    fn publish(self: &Rc<Self>) {
        self.topics.state(&browser_session_topic(SESSION_ID), self.session());
        self.paint();
    }

    fn open_socket(self: &Rc<Self>) -> WebSocket {
        let id = self.opened.replace(self.opened.get() + 1);
        let (sent, closed, shown) = (self.clone(), self.clone(), self.clone());
        let socket = FakeSocket::new(
            move |text| {
                if let Some(BrowserInput::Viewport { width, height, .. }) = parse_browser_input(&text) {
                    sent.size.set((width, height));
                    sent.paint();
                }
            },
            move || closed.sockets.borrow_mut().retain(|(open, _)| *open != id),
        );
        self.sockets.borrow_mut().push((id, socket.clone()));
        spawn_local(async move {
            sleep(60).await;
            shown.paint();
        });
        socket.0.unchecked_into()
    }

    fn select(&self, id: &str) {
        for tab in self.tabs.borrow_mut().iter_mut() {
            tab.active = tab.id == id;
        }
    }

    fn open_tab(&self, title: &str, url: &str) {
        let mut tabs = self.tabs.borrow_mut();
        tabs.iter_mut().for_each(|tab| tab.active = false);
        tabs.push(tab(&format!("T{}", time::now_ms()), title, url, true));
    }

    fn close(&self, id: &str) {
        let was_active = self.active().is_some_and(|tab| tab.id == id);
        self.tabs.borrow_mut().retain(|tab| tab.id != id);
        let last = self.tabs.borrow().last().map(|tab| tab.id.clone());
        if let Some(last) = last.filter(|_| was_active) {
            self.select(&last);
        }
    }

    fn navigate(&self, url: &str) {
        if self.active().is_none() {
            *self.tabs.borrow_mut() = vec![tab(&format!("T{}", time::now_ms()), url, url, true)];
            return;
        }
        for tab in self.tabs.borrow_mut().iter_mut().filter(|tab| tab.active) {
            (tab.url, tab.title) = (url.to_owned(), url.to_owned());
        }
    }

    fn act(&self, name: &str, args: &Value) {
        let text = |key: &str| args[key].as_str().unwrap_or_default();
        match name {
            intents::BrowserTabSelect::NAME => self.select(text("tab")),
            intents::BrowserTabClose::NAME => self.close(text("tab")),
            intents::BrowserTabNew::NAME => self.open_tab("", args["url"].as_str().unwrap_or("about:blank")),
            intents::BrowserNavigate::NAME => self.navigate(text("url")),
            intents::BrowserAllowDomain::NAME => {
                let mut allowed = self.allowed.borrow_mut();
                if args["allow"] == true {
                    allowed.push(text("host").to_owned());
                } else {
                    allowed.retain(|host| host != text("host"));
                }
            }
            intents::BrowserViewport::NAME => {
                if let Some(size) = args["width"].as_i64().zip(args["height"].as_i64()) {
                    self.size.set(size);
                }
            }
            _ => {}
        }
    }

    fn picked(&self) -> BrowserPickedElement {
        BrowserPickedElement {
            url: self.active().map(|tab| tab.url).unwrap_or_default(),
            selector: "#save".to_owned(),
            html: "<button id=\"save\">저장</button>".to_owned(),
            text: "저장".to_owned(),
        }
    }
}

pub fn install(client: &DaemonClient) {
    if INSTALLED.replace(true) {
        return;
    }
    let scene = fixture_scene("browser");
    let owned = ["app".to_owned(), BROWSER_STATUS_TOPIC.to_owned(), browser_session_topic(SESSION_ID), preview_topic(SESSION_ID)];
    let topics = claim_topics(client, move |topic| owned.iter().any(|own| own == topic));
    let status = status_of(&scene);
    topics.state("app", app_state());
    topics.state(BROWSER_STATUS_TOPIC, &status);
    topics.state(&preview_topic(SESSION_ID), preview());
    let stage = Rc::new(Stage {
        topics: topics.clone(),
        tabs: RefCell::new(if scene == "browser" { open_tabs() } else { Vec::new() }),
        allowed: RefCell::default(),
        size: Cell::new((460, 640)),
        sockets: RefCell::default(),
        opened: Cell::new(0),
    });
    stage.publish();

    let screens = stage.clone();
    client.answer_streams_with(move |name, _| (name == BROWSER_SCREEN_STREAM).then(|| screens.open_socket()));

    answer_intents(client, move |name, args| {
        if !name.starts_with("browser.") {
            return None;
        }
        Some(match name {
            intents::BrowserRefresh::NAME => ready(Ok(json::to_value(&status))).boxed_local(),
            intents::BrowserPick::NAME => later(Ok(json::to_value(stage.picked())), 900).boxed_local(),
            _ => {
                stage.act(name, args);
                stage.publish();
                ready(Ok(Value::Null)).boxed_local()
            }
        })
    });

    for delay in [400, 1200, 2500] {
        let topics = topics.clone();
        spawn_local(async move {
            sleep(delay).await;
            topics.receive(Incoming::Event { topic: browser_open_topic(SESSION_ID), value: Value::Null.into() });
        });
    }
}
