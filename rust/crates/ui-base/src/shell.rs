use js_sys::{Function, Promise, Reflect};
use jskit::Result;
use serde::{Deserialize, Serialize};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;

use crate::data::Subscription;
use crate::scope::ScopeHandle;

pub const WIDGET_ROUTE: &str = "widget";

pub struct WidgetMetrics {
    pub width: i64,
    pub height: i64,
    pub inset: i64,
    pub edge: i64,
}

pub const WIDGET_METRICS: WidgetMetrics = WidgetMetrics { width: 380, height: 130, inset: 20, edge: 24 };

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonEndpoint {
    pub port: u16,
    pub token: String,
}

pub struct ShellNotice<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub body: &'a str,
    pub group: Option<&'a str>,
}

#[derive(Clone)]
pub struct ShellBridge(JsValue);

pub fn bridge() -> Option<ShellBridge> {
    let value = Reflect::get(web_sys::window()?.as_ref(), &"soguemShell".into()).ok()?;
    value.is_object().then_some(ShellBridge(value))
}

pub fn js_message(error: &JsValue) -> String {
    let message = Reflect::get(error, &"message".into()).ok().and_then(|message| message.as_string());
    message.or_else(|| error.as_string()).unwrap_or_else(|| String::from(js_sys::Object::from(error.clone()).to_string()))
}

fn js_error(error: JsValue) -> jskit::Error {
    jskit::Error::msg(js_message(&error))
}

impl ShellBridge {
    fn method(&self, name: &str) -> Option<Function> {
        Reflect::get(&self.0, &name.into()).ok()?.dyn_into().ok()
    }

    fn call(&self, name: &str, args: &[JsValue]) -> Result<JsValue> {
        let method = self.method(name).ok_or_else(|| jskit::Error::msg(format!("soguemShell.{name} is not a function")))?;
        method.apply(&self.0, &args.iter().collect()).map_err(js_error)
    }

    async fn ask(&self, name: &str, args: &[JsValue]) -> Result<JsValue> {
        let answer = self.call(name, args)?;
        JsFuture::from(Promise::resolve(&answer)).await.map_err(js_error)
    }

    pub async fn open_path(&self, path: &str) -> Result<String> {
        Ok(self.ask("openPath", &[path.into()]).await?.as_string().unwrap_or_default())
    }

    pub fn reveal_path(&self, path: &str) -> Result<()> {
        self.call("revealPath", &[path.into()]).map(|_| ())
    }

    pub async fn choose_directory(&self, initial: Option<&str>) -> Result<Option<String>> {
        Ok(self.ask("chooseDirectory", &optional(initial)).await?.as_string())
    }

    pub async fn choose_file(&self, initial: Option<&str>) -> Result<Option<String>> {
        Ok(self.ask("chooseFile", &optional(initial)).await?.as_string())
    }

    pub fn set_widget_visible(&self, visible: bool) -> Result<()> {
        self.call("setWidgetVisible", &[visible.into()]).map(|_| ())
    }

    pub fn has_path_for_file(&self) -> bool {
        self.method("pathForFile").is_some()
    }

    pub fn path_for_file(&self, file: &web_sys::File) -> Option<String> {
        self.method("pathForFile")?.call1(&self.0, file).ok()?.as_string()
    }

    pub async fn core_endpoint(&self) -> Result<Option<DaemonEndpoint>> {
        Ok(endpoint_of(&self.ask("coreEndpoint", &[]).await?))
    }

    pub fn on_core_up(&self, listener: impl Fn(DaemonEndpoint) + 'static) -> Result<()> {
        self.listen_forever("onCoreUp", move |value| {
            if let Some(endpoint) = endpoint_of(&value) {
                listener(endpoint);
            }
        })
    }

    pub fn on_core_down(&self, listener: impl Fn(Option<i64>, bool) + 'static) -> Result<()> {
        self.listen_forever("onCoreDown", move |info| {
            let read = |name: &str| Reflect::get(&info, &name.into()).unwrap_or(JsValue::UNDEFINED);
            listener(read("code").as_f64().map(|code| code as i64), read("restarting").is_truthy());
        })
    }

    pub fn notify(&self, notice: &ShellNotice<'_>) -> Result<()> {
        let payload = js_sys::Object::new();
        let fields = [("id", Some(notice.id)), ("title", Some(notice.title)), ("body", Some(notice.body)), ("group", notice.group)];
        for (name, value) in fields {
            if let Some(value) = value {
                Reflect::set(&payload, &name.into(), &value.into()).map_err(js_error)?;
            }
        }
        self.call("notify", &[payload.into()]).map(|_| ())
    }

    pub fn close_notifications(&self, group: &str) {
        self.call_if_known("closeNotifications", &[group.into()]);
    }

    pub fn on_notification_clicked(&self, listener: impl Fn(String) + 'static) -> Result<()> {
        self.listen_forever("onNotificationClicked", move |id| {
            if let Some(id) = id.as_string() {
                listener(id);
            }
        })
    }

    pub fn set_dock_badge(&self, text: &str) -> Result<()> {
        self.call("setDockBadge", &[text.into()]).map(|_| ())
    }

    pub fn open_section(&self, hash: &str) -> Result<()> {
        self.call("openSection", &[hash.into()]).map(|_| ())
    }

    pub fn quit_app(&self) {
        self.call_if_known("quitApp", &[]);
    }

    fn call_if_known(&self, name: &str, args: &[JsValue]) {
        if let Some(method) = self.method(name) {
            let _ = method.apply(&self.0, &args.iter().collect());
        }
    }

    fn listen_forever(&self, name: &str, listener: impl Fn(JsValue) + 'static) -> Result<()> {
        let scope = ScopeHandle::current();
        let closure = Closure::<dyn Fn(JsValue)>::new(move |value: JsValue| scope.run(|| listener(value)));
        self.call(name, &[closure.as_ref().clone()])?;
        closure.forget();
        Ok(())
    }

    pub fn on_window_front(&self, listener: impl Fn(bool) + 'static) -> Option<Subscription> {
        let method = self.method("onWindowFront")?;
        let scope = ScopeHandle::current();
        let closure = Closure::<dyn Fn(JsValue)>::new(move |front: JsValue| scope.run(|| listener(front.is_truthy())));
        let off = method.call1(&self.0, closure.as_ref()).ok()?;
        Some(Subscription::new(move || {
            if let Some(off) = off.dyn_ref::<Function>() {
                let _ = off.call0(&JsValue::UNDEFINED);
            }
            drop(closure);
        }))
    }

    pub fn set_theme_mode(&self, mode: &str) {
        if let Some(method) = self.method("setThemeMode") {
            let _ = method.call1(&self.0, &mode.into());
        }
    }
}

fn endpoint_of(value: &JsValue) -> Option<DaemonEndpoint> {
    let port = Reflect::get(value, &"port".into()).ok()?.as_f64()?;
    let token = Reflect::get(value, &"token".into()).ok()?.as_string()?;
    Some(DaemonEndpoint { port: port as u16, token })
}

fn optional(value: Option<&str>) -> Vec<JsValue> {
    value.map(JsValue::from).into_iter().collect()
}
