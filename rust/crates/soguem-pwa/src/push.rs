use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

use base64::Engine;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use futures::future::{Either, select};
use serde::Deserialize;
use shared_protocol::{
    REMOTE_INTENTS, RemoteDeviceArgs, RemotePushKeyReply, RemotePushKeys, RemotePushSubscribeArgs, RemotePushSubscription, RemotePushTestReply,
};
use ui_base::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Notification, NotificationPermission, PushSubscription, PushSubscriptionOptionsInit, RegistrationOptions, ServiceWorkerRegistration};

use crate::device::{browser, device_id, device_label, is_apple_mobile, is_standalone};

const SUBSCRIBE_TIMEOUT_MS: u32 = 20_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushSupport {
    Unsupported,
    NeedsInstall,
    Default,
    Granted,
    Denied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PushFacts {
    pub service_worker: bool,
    pub push_api: bool,
    pub apple_mobile: bool,
    pub standalone: bool,
}

pub fn support_of(facts: PushFacts, permission: impl FnOnce() -> PushSupport) -> PushSupport {
    let needs_install = facts.apple_mobile && !facts.standalone;
    if !facts.service_worker {
        PushSupport::Unsupported
    } else if needs_install {
        PushSupport::NeedsInstall
    } else if !facts.push_api {
        PushSupport::Unsupported
    } else {
        permission()
    }
}

fn has(target: &JsValue, name: &str) -> bool {
    js_sys::Reflect::has(target, &name.into()).unwrap_or(false)
}

fn permission_of(permission: NotificationPermission) -> PushSupport {
    match permission {
        NotificationPermission::Granted => PushSupport::Granted,
        NotificationPermission::Denied => PushSupport::Denied,
        _ => PushSupport::Default,
    }
}

pub fn push_support() -> PushSupport {
    let (user_agent, touch_points) = browser();
    let window = window();
    let facts = PushFacts {
        service_worker: has(&window.navigator(), "serviceWorker"),
        push_api: has(&window, "PushManager") && has(&window, "Notification"),
        apple_mobile: is_apple_mobile(&user_agent, touch_points),
        standalone: is_standalone(),
    };
    support_of(facts, || permission_of(Notification::permission()))
}

fn plain_base64(base64url: &str) -> String {
    base64url.replace('-', "+").replace('_', "/")
}

pub fn key_bytes(base64url: &str) -> Result<Vec<u8>> {
    let config = GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true);
    GeneralPurpose::new(&base64::alphabet::STANDARD, config)
        .decode(plain_base64(base64url))
        .map_err(|error| JsFailure { name: "InvalidCharacterError".to_owned(), message: error.to_string() }.into())
}

fn server_key(base64url: &str) -> Result<Vec<u8>> {
    key_bytes(base64url).map_err(|error| window().atob(&plain_base64(base64url)).err().map_or(error, js_failure))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsFailure {
    pub name: String,
    pub message: String,
}

impl std::fmt::Display for JsFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for JsFailure {}

pub fn js_failure(error: JsValue) -> jskit::Error {
    match error.dyn_ref::<js_sys::Error>() {
        Some(error) => JsFailure { name: error.name().into(), message: error.message().into() }.into(),
        None => JsFailure { name: String::new(), message: shell::js_message(&error) }.into(),
    }
}

pub fn describe_error(error: &jskit::Error) -> String {
    let text = match error.find::<JsFailure>() {
        Some(JsFailure { name, message }) if name.is_empty() => message.clone(),
        Some(JsFailure { name, message }) => format!("{name}: {message}"),
        None => format!("Error: {error}"),
    };
    let trimmed = jskit::text::trim_end(&text);
    trimmed.strip_suffix(['.', '。']).map_or_else(|| text.clone(), str::to_owned)
}

pub async fn register_service_worker() -> Option<ServiceWorkerRegistration> {
    let navigator = window().navigator();
    if !has(&navigator, "serviceWorker") {
        return None;
    }
    let options = RegistrationOptions::new();
    options.set_scope("/");
    let registration = JsFuture::from(navigator.service_worker().register_with_options("/sw.js", &options)).await.ok()?;
    Some(registration.unchecked_into())
}

pub fn enable_push(core: Core) -> impl Future<Output = Result<PushSupport>> {
    let asked = Notification::request_permission();
    async move {
        match settled(asked).await?.as_string().as_deref() {
            Some("granted") => {
                subscribe(core).await?;
                set_push_error(None);
                Ok(PushSupport::Granted)
            }
            Some("denied") => Ok(PushSupport::Denied),
            _ => Ok(PushSupport::Default),
        }
    }
}

pub async fn refresh_push(core: Core) {
    if push_support() == PushSupport::Granted {
        set_push_error(subscribe(core).await.err().map(|error| describe_error(&error)));
    }
}

pub async fn test_push(core: Core) -> Result<RemotePushTestReply> {
    core.intents().call(REMOTE_INTENTS.push_test, RemoteDeviceArgs { device_id: device_id() }).await
}

async fn with_timeout<T>(work: impl Future<Output = Result<T>>, what: String) -> Result<T> {
    let (work, timer) = (std::pin::pin!(work), std::pin::pin!(sleep(SUBSCRIBE_TIMEOUT_MS)));
    match select(work, timer).await {
        Either::Left((result, _)) => result,
        Either::Right(_) => {
            bail!("{}", t!("{what} didn't finish within {SUBSCRIBE_TIMEOUT_MS} seconds", what = what, SUBSCRIBE_TIMEOUT_MS = SUBSCRIBE_TIMEOUT_MS / 1000))
        }
    }
}

async fn settled(promise: Result<js_sys::Promise, JsValue>) -> Result<JsValue> {
    JsFuture::from(promise.map_err(js_failure)?).await.map_err(js_failure)
}

#[derive(Default, Deserialize)]
struct SubscriptionKeys {
    p256dh: Option<String>,
    auth: Option<String>,
}

#[derive(Default, Deserialize)]
struct SubscriptionJson {
    endpoint: Option<String>,
    keys: Option<SubscriptionKeys>,
}

pub fn subscription_of(json: &str) -> Result<RemotePushSubscription> {
    let SubscriptionJson { endpoint, keys } = serde_json::from_str(json).unwrap_or_default();
    let SubscriptionKeys { p256dh, auth } = keys.unwrap_or_default();
    match (endpoint, p256dh, auth) {
        (Some(endpoint), Some(p256dh), Some(auth)) => Ok(RemotePushSubscription { endpoint, keys: RemotePushKeys { p256dh, auth } }),
        _ => bail!("{}", t!("The browser didn't provide the subscription keys")),
    }
}

async fn subscribe(core: Core) -> Result<()> {
    let ready = async { settled(window().navigator().service_worker().ready()).await };
    let registration: ServiceWorkerRegistration = with_timeout(ready, t!("Preparing the service worker")).await?.unchecked_into();
    let asked = core.intents().call::<RemotePushKeyReply>(REMOTE_INTENTS.push_key, json!({}));
    let key = server_key(&with_timeout(asked, t!("Getting the public key")).await?.public_key)?;
    let manager = registration.push_manager().map_err(js_failure)?;
    let found = with_timeout(settled(manager.get_subscription()), t!("Looking up the subscription")).await?;
    let mut subscription = found.dyn_into::<PushSubscription>().ok();
    if let Some(known) = &subscription {
        let current = known.options().application_server_key().ok().flatten();
        if current.is_some_and(|current| js_sys::Uint8Array::new(&current).to_vec() != key) {
            settled(known.unsubscribe()).await?;
            subscription = None;
        }
    }
    let subscription = match subscription {
        Some(subscription) => subscription,
        None => {
            let options = PushSubscriptionOptionsInit::new();
            options.set_user_visible_only(true);
            options.set_application_server_key(&js_sys::Uint8Array::from(key.as_slice()));
            with_timeout(settled(manager.subscribe_with_options(&options)), t!("Subscribing to push")).await?.unchecked_into()
        }
    };
    let text = js_sys::JSON::stringify(&subscription).map_err(js_failure)?;
    let args = RemotePushSubscribeArgs { device_id: device_id(), label: Some(device_label()), subscription: subscription_of(&String::from(text))? };
    let sent = core.intent(REMOTE_INTENTS.push_subscribe, args, None);
    with_timeout(sent, t!("Uploading the subscription")).await.map(drop)
}

thread_local! {
    static PUSH_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
    static CHANGES: Rc<Listeners<()>> = Rc::default();
}

fn set_push_error(next: Option<String>) {
    let changed = PUSH_ERROR.with_borrow_mut(|error| std::mem::replace(error, next.clone()) != next);
    if changed {
        CHANGES.with(Rc::clone).emit(&());
    }
}

pub fn use_push_error() -> ReadSignal<Option<String>> {
    use_external_store(|changed: Notify| CHANGES.with(|changes| changes.add(move |()| changed())), || PUSH_ERROR.with_borrow(Clone::clone))
}
