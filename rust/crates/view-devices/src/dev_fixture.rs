use std::cell::{Cell, RefCell};
use std::future::ready;

use futures::FutureExt;
use js_sys::{Function, Object, Promise, Reflect, Uint8Array};
use jskit::{Value, json, time};
use shared_base::{MODULE_CATALOG, default_sidebar, to_iso};
use shared_protocol::devices::screen::{SCREEN_TAG, ScreenNotice, screen_frame};
use shared_protocol::{
    AppModuleValue, AppSectionValue, AppStateValue, DEVICE_SCREEN_STREAM, DEVICES_TOPIC, DeviceButton, DevicePlatform, DevicePower, DeviceRecordingView,
    DeviceSavedTone, DeviceSavedView, DeviceSessionStatus, DeviceSessionValue, DeviceView, DevicesValue, Intent, device_open_topic, device_session_topic,
    intents,
};
use ui_base::{DaemonClient, Incoming, answer_intents, claim_topics, document, fixture_scene, sleep};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Blob, CanvasRenderingContext2d, HtmlCanvasElement, WebSocket};

thread_local! {
    static INSTALLED: Cell<bool> = const { Cell::new(false) };
}

const SESSION_ID: &str = "fixture-session";
const SCREEN: (i64, i64) = (1080, 2340);
const DOWNLOADS: &str = "/Users/dev/Downloads";
const BUTTONS: [DeviceButton; 6] =
    [DeviceButton::Back, DeviceButton::Home, DeviceButton::AppSwitcher, DeviceButton::Lock, DeviceButton::VolumeUp, DeviceButton::VolumeDown];

fn device(id: &str, platform: DevicePlatform, name: &str, detail: &str, power: DevicePower) -> DeviceView {
    DeviceView { id: id.to_owned(), platform, name: name.to_owned(), detail: Some(detail.to_owned()), power, reason: None, physical: None }
}

fn galaxy() -> DeviceView {
    DeviceView { physical: Some(true), ..device("adb:R5CT1234ABC", DevicePlatform::Android, "Galaxy S24", "실기기 · Android 15", DevicePower::Booted) }
}

fn devices() -> DevicesValue {
    DevicesValue {
        devices: vec![
            galaxy(),
            device("android:Pixel_9a", DevicePlatform::Android, "Pixel 9a", "API 36", DevicePower::Booted),
            device("ios:4F1C", DevicePlatform::Ios, "iPhone 17 Pro", "iOS 26.5", DevicePower::Shutdown),
            DeviceView {
                reason: Some("USB 디버깅을 허용하지 않았습니다. 기기에 뜬 창에서 이 Mac 을 허용해 주십시오.".to_owned()),
                physical: Some(true),
                ..device("adb:0123456789ABCDEF", DevicePlatform::Android, "Pixel 7", "실기기", DevicePower::Blocked)
            },
        ],
        unavailable: Vec::new(),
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

fn recording(seconds_ago: i64) -> DeviceRecordingView {
    DeviceRecordingView { started_at: to_iso(time::now_ms() - seconds_ago * 1000), saving: false }
}

fn saved(id: &str, tone: DeviceSavedTone, title: &str, note: &str, file: &str) -> DeviceSavedView {
    DeviceSavedView {
        id: id.to_owned(),
        tone,
        title: title.to_owned(),
        path: Some(format!("{DOWNLOADS}/{file}")),
        detail: Some(format!("{note}다운로드 폴더 · {file}")),
    }
}

fn session_of(scene: &str) -> DeviceSessionValue {
    let mut session = DeviceSessionValue {
        status: DeviceSessionStatus::Ready,
        device: Some(galaxy()),
        error_title: None,
        error: None,
        buttons: BUTTONS.to_vec(),
        recording: None,
        capturing: None,
        saved: None,
    };
    match scene {
        "devices" => session.recording = Some(recording(83)),
        "devices-saved" => {
            let note = "패널을 닫아 녹화를 멈췄습니다 · ";
            session.saved = Some(saved("fixture-saved", DeviceSavedTone::Warning, "녹화를 저장했습니다", note, "Galaxy S24-20261123-143905.mp4"));
        }
        "devices-lost" => {
            session.status = DeviceSessionStatus::Failed;
            session.error_title = Some("기기와 연결이 끊겼습니다".to_owned());
            session.error = Some("기기가 목록에서 사라졌습니다. 다시 꽂거나 무선 디버깅을 켜면 이어서 보입니다.".to_owned());
        }
        _ => {}
    }
    session
}

fn act(session: &mut DeviceSessionValue, name: &str, args: &Value) {
    let id = format!("fixture-{}", time::now_ms());
    match (name, args["action"].as_str()) {
        (intents::DevicesRecord::NAME, Some("start")) => session.recording = Some(recording(0)),
        (intents::DevicesRecord::NAME, Some("stop")) if session.recording.is_some() => {
            session.recording = None;
            session.saved = Some(saved(&id, DeviceSavedTone::Success, "녹화를 저장했습니다", "", "Galaxy S24-20261123-150212.mp4"));
        }
        (intents::DevicesScreenshot::NAME, _) => {
            session.saved = Some(saved(&id, DeviceSavedTone::Success, "스크린샷을 저장했습니다", "", "Galaxy S24-20261123-150301.png"));
        }
        (intents::DevicesDismiss::NAME, _) => session.saved = session.saved.take().filter(|saved| args["notice"] != saved.id.as_str()),
        _ => {}
    }
}

async fn phone_screen() -> Result<Vec<u8>, JsValue> {
    let canvas: HtmlCanvasElement = document().create_element("canvas")?.unchecked_into();
    canvas.set_width(SCREEN.0 as u32 / 2);
    canvas.set_height(SCREEN.1 as u32 / 2);
    let (width, height) = (f64::from(canvas.width()), f64::from(canvas.height()));
    let pen: CanvasRenderingContext2d = canvas.get_context("2d")?.ok_or(JsValue::NULL)?.unchecked_into();
    let unit = width / 360.0;
    let fill = |color: &str, x: f64, y: f64, wide: f64, high: f64| {
        pen.set_fill_style_str(color);
        pen.fill_rect(x, y, wide, high);
    };
    let write = |weight: &str, size: f64, color: &str, line: &str, x: f64, y: f64| {
        pen.set_fill_style_str(color);
        pen.set_font(&format!("{weight}{}px -apple-system, sans-serif", unit * size));
        pen.fill_text(line, x, y)
    };
    fill("#f4f5f7", 0.0, 0.0, width, height);
    write("600 ", 18.0, "#1c1c1e", "연락처", unit * 20.0, unit * 70.0)?;
    for row in 0..7 {
        let down = f64::from(row) * 72.0;
        fill("#ffffff", unit * 16.0, unit * (96.0 + down), width - unit * 32.0, unit * 60.0);
        fill("#c8ccd2", unit * 28.0, unit * (110.0 + down), unit * 32.0, unit * 32.0);
        write("", 12.0, "#1c1c1e", &format!("김지수 {} · 제품팀", row + 1), unit * 72.0, unit * (124.0 + down))?;
    }
    fill("rgba(0, 0, 0, 0.45)", 0.0, 0.0, width, height);
    fill("#ffffff", unit * 32.0, unit * 250.0, width - unit * 64.0, unit * 180.0);
    write("600 ", 15.0, "#1c1c1e", "새 버전이 나왔습니다", unit * 52.0, unit * 290.0)?;
    write("", 11.0, "#1c1c1e", "더 안전한 로그인을 위해 업데이트해 주세요.", unit * 52.0, unit * 318.0)?;
    fill("#2f6fed", unit * 52.0, unit * 370.0, width - unit * 104.0, unit * 40.0);
    write("600 ", 12.0, "#ffffff", "업데이트", width / 2.0 - unit * 22.0, unit * 395.0)?;
    let encoded = Promise::new(&mut |resolve, _| {
        let _ = canvas.to_blob_with_type(&resolve, "image/png");
    });
    let blob: Blob = JsFuture::from(encoded).await?.dyn_into()?;
    Ok(screen_frame(SCREEN_TAG.png, &Uint8Array::new(&JsFuture::from(blob.array_buffer()).await?).to_vec()))
}

fn fake_screen_socket() -> WebSocket {
    let socket = Object::new();
    let idle = Closure::<dyn Fn()>::new(|| {}).into_js_value();
    let members: [(&str, JsValue); 6] = [
        ("readyState", 1.into()),
        ("binaryType", "arraybuffer".into()),
        ("onmessage", JsValue::NULL),
        ("onclose", JsValue::NULL),
        ("send", idle.clone()),
        ("close", idle),
    ];
    for (name, value) in members {
        let _ = Reflect::set(&socket, &name.into(), &value);
    }
    let opened: WebSocket = socket.clone().unchecked_into();
    spawn_local(async move {
        let deliver = |data: JsValue| {
            let listener = Reflect::get(&socket, &"onmessage".into()).ok().and_then(|listener| listener.dyn_into::<Function>().ok());
            if let Some(listener) = listener {
                let event = Object::new();
                let _ = Reflect::set(&event, &"data".into(), &data);
                let _ = listener.call1(&socket, &event);
            }
        };
        sleep(60).await;
        let (width, height) = SCREEN;
        deliver(json::stringify(&ScreenNotice::Screen { width, height }).into());
        if let Ok(frame) = phone_screen().await {
            deliver(Uint8Array::from(&frame[..]).buffer().into());
        }
    });
    opened
}

pub fn install(client: &DaemonClient) {
    if INSTALLED.replace(true) {
        return;
    }
    let scene = fixture_scene("devices");
    let owned = ["app".to_owned(), DEVICES_TOPIC.to_owned(), device_session_topic(SESSION_ID)];
    let topics = claim_topics(client, move |topic| owned.iter().any(|own| own == topic));
    let session = RefCell::new(session_of(&scene));
    topics.state("app", app_state());
    topics.state(DEVICES_TOPIC, devices());
    topics.state(&device_session_topic(SESSION_ID), &*session.borrow());

    client.answer_streams_with(|name, _| (name == DEVICE_SCREEN_STREAM).then(fake_screen_socket));

    let shown = topics.clone();
    answer_intents(client, move |name, args| {
        if !name.starts_with("devices.") {
            return None;
        }
        act(&mut session.borrow_mut(), name, args);
        shown.state(&device_session_topic(SESSION_ID), &*session.borrow());
        Some(ready(Ok(Value::Null)).boxed_local())
    });

    for delay in [400, 1200, 2500] {
        let topics = topics.clone();
        spawn_local(async move {
            sleep(delay).await;
            topics.receive(Incoming::Event { topic: device_open_topic(SESSION_ID), value: Value::Null.into() });
        });
    }
}
