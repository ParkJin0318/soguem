use std::cell::RefCell;

use ui_base::prelude::*;
use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::storage::storage_key;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(extends = web_sys::Touch)]
    type ExactTouch;
    #[wasm_bindgen(method, getter, js_name = clientX)]
    fn exact_client_x(this: &ExactTouch) -> f64;
    #[wasm_bindgen(method, getter, js_name = clientY)]
    fn exact_client_y(this: &ExactTouch) -> f64;
}

thread_local! {
    static DEVICE_ID: RefCell<Option<String>> = const { RefCell::new(None) };
}

pub fn is_device_id(value: &str) -> bool {
    (8..=100).contains(&value.len()) && value.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

pub fn device_id() -> String {
    if let Some(id) = DEVICE_ID.with_borrow(Clone::clone) {
        return id;
    }
    let key = storage_key("deviceId");
    let id = storage::get(&key).filter(|id| is_device_id(id)).unwrap_or_else(|| {
        let id = shared_base::new_id().to_lowercase().replace('-', "");
        storage::set(&key, &id);
        id
    });
    DEVICE_ID.set(Some(id.clone()));
    id
}

pub fn touch_point(touch: &web_sys::Touch) -> (f64, f64) {
    let touch: &ExactTouch = touch.unchecked_ref();
    (touch.exact_client_x(), touch.exact_client_y())
}

pub fn write_clipboard(text: &str) -> impl Future<Output = Result<(), JsValue>> + 'static {
    let navigator = window().navigator();
    let has_clipboard = js_sys::Reflect::get(&navigator, &"clipboard".into()).is_ok_and(|clipboard| clipboard.is_object());
    let writing = has_clipboard.then(|| JsFuture::from(navigator.clipboard().write_text(text)));
    async move {
        match writing {
            Some(writing) => writing.await.map(drop),
            None => Err(js_sys::TypeError::new("navigator.clipboard is undefined").into()),
        }
    }
}

pub fn is_apple_mobile(user_agent: &str, touch_points: i32) -> bool {
    ["iPad", "iPhone", "iPod"].iter().any(|name| user_agent.contains(name)) || is_touch_mac(user_agent, touch_points)
}

fn is_touch_mac(user_agent: &str, touch_points: i32) -> bool {
    user_agent.contains("Macintosh") && touch_points > 1
}

pub fn label_of(user_agent: &str, touch_points: i32) -> String {
    if user_agent.contains("iPhone") {
        "iPhone".to_owned()
    } else if user_agent.contains("iPad") || is_touch_mac(user_agent, touch_points) {
        "iPad".to_owned()
    } else if user_agent.contains("Macintosh") {
        t!("Mac browser")
    } else {
        t!("Browser")
    }
}

pub(crate) fn browser() -> (String, i32) {
    let navigator = window().navigator();
    (navigator.user_agent().unwrap_or_default(), navigator.max_touch_points())
}

pub fn device_label() -> String {
    let (user_agent, touch_points) = browser();
    label_of(&user_agent, touch_points)
}

pub fn is_standalone() -> bool {
    let installed = window().match_media("(display-mode: standalone)").ok().flatten().is_some_and(|media| media.matches());
    installed || js_sys::Reflect::get(&window().navigator(), &"standalone".into()).is_ok_and(|value| value == JsValue::TRUE)
}
