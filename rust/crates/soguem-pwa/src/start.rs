use std::cell::{Cell, RefCell};
use std::rc::Rc;

use dioxus::web::Config;
use shared_protocol::REMOTE_SOCKET_PATH;
use ui_base::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{MessageEvent, ServiceWorkerContainer, Url};

use crate::components::app::App;
use crate::components::pair::Pair;
use crate::hooks::{Route, count_connection_from_here, navigate, watch_keyboard};
use crate::pair::{PairAttempt, pair, paired_state, take_pair_code};
use crate::presence::start_presence;
use crate::push::{refresh_push, register_service_worker};
use crate::storage::migrate_legacy_storage;

const PAIR_CHECK_MS: i64 = 10_000;

fn read(value: &JsValue, name: &str) -> JsValue {
    js_sys::Reflect::get(value, &name.into()).unwrap_or(JsValue::UNDEFINED)
}

fn reload() {
    let _ = window().location().reload();
}

fn connect() -> CoreClient {
    let location = window().location();
    let scheme = if location.protocol().is_ok_and(|protocol| protocol == "https:") { "wss" } else { "ws" };
    let endpoint = ClientEndpoint::Url(format!("{scheme}://{}{REMOTE_SOCKET_PATH}", location.host().unwrap_or_default()));
    let client = CoreClient::new();
    client.connect(endpoint.clone());
    start_presence(client.clone(), endpoint);
    client
}

fn refresh_push_once_open(client: &CoreClient, core: Core) {
    let (sender, registered) = futures::channel::oneshot::channel::<()>();
    wasm_bindgen_futures::spawn_local(async move {
        register_service_worker().await;
        let _ = sender.send(());
    });
    let waiting = Rc::new(RefCell::new(Some(registered)));
    let watched = client.clone();
    client
        .on_status(move || {
            if watched.status() != ConnectionStatus::Open {
                return;
            }
            let Some(registered) = waiting.take() else { return };
            wasm_bindgen_futures::spawn_local(async move {
                let _ = registered.await;
                refresh_push(core).await;
            });
        })
        .keep();
}

fn reload_when_unpaired(client: &CoreClient) {
    let checked_at = Cell::new(0);
    let watched = client.clone();
    client
        .on_status(move || {
            let now = jskit::time::now_ms();
            if watched.status() != ConnectionStatus::Down || now - checked_at.get() < PAIR_CHECK_MS {
                return;
            }
            checked_at.set(now);
            wasm_bindgen_futures::spawn_local(async {
                if paired_state().await == Some(false) {
                    reload();
                }
            });
        })
        .keep();
}

fn open_from_notifications() {
    let Ok(worker) = read(&window().navigator(), "serviceWorker").dyn_into::<ServiceWorkerContainer>() else { return };
    let listener = listen(&worker, "message", ListenerOptions::default(), |event| {
        let data = event.unchecked_ref::<MessageEvent>().data();
        if read(&data, "type").as_string().as_deref() != Some("navigate") {
            return;
        }
        let Some(url) = read(&data, "url").as_string() else { return };
        let origin = window().location().origin().unwrap_or_default();
        let Ok(url) = Url::new_with_base(&url, &origin) else { return };
        match url.hash() {
            hash if hash.is_empty() => navigate(&Route::List, false),
            hash => {
                let _ = window().location().set_hash(&hash);
            }
        }
    });
    std::mem::forget(listener);
}

#[component]
fn PairRoot(attempt: Option<PairAttempt>) -> Element {
    rsx! {
        Pair { initial_failure: attempt, on_paired: move |()| reload() }
    }
}

#[component]
fn AppRoot(core: Core) -> Element {
    let show_meeting = use_callback(|_: String| {});
    rsx! {
        UIHostProvider { host: UIHost { core, show_meeting },
            App {}
        }
    }
}

fn render(dom: VirtualDom) {
    dioxus::web::launch::launch_virtual_dom(dom, Config::new().rootname("root"));
}

fn start_app() {
    let client = connect();
    let core = Core::new(client.clone());
    refresh_push_once_open(&client, core);
    reload_when_unpaired(&client);
    open_from_notifications();
    render(VirtualDom::new_with_props(AppRoot, AppRootProps { core }));
}

async fn boot() {
    let attempt = match take_pair_code() {
        Some(code) => Some(pair(&code).await),
        None => None,
    };
    if attempt != Some(PairAttempt::Paired) && paired_state().await == Some(false) {
        render(VirtualDom::new_with_props(PairRoot, PairRootProps { attempt }));
        return;
    }
    start_app();
}

fn hold_transitions() {
    let document = document();
    let (Ok(style), Some(head)) = (document.create_element("style"), document.head()) else { return };
    style.set_text_content(Some("*,*::before,*::after{transition:none !important}"));
    let _ = head.append_child(&style);
    if let Some(body) = document.body() {
        let _ = body.offset_height();
    }
    frame(move || {
        frame(move || style.remove());
    });
}

fn watch_colour_scheme() {
    if let Ok(Some(dark)) = window().match_media("(prefers-color-scheme: dark)") {
        std::mem::forget(listen(&dark, "change", ListenerOptions::default(), |_| hold_transitions()));
    }
}

pub fn start() {
    count_connection_from_here();
    migrate_legacy_storage();
    watch_keyboard();
    watch_colour_scheme();
    wasm_bindgen_futures::spawn_local(boot());
}
