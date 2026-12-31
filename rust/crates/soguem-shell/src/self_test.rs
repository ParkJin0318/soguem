use std::time::Duration;

use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, msg_send};
use objc2_app_kit::{NSWindow, NSWindowButton, NSWindowStyleMask};
use objc2_foundation::NSRect;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager, WebviewWindow};
use tokio::time::sleep;

use crate::native::{application, native_window};
use crate::shell::{MAIN_LABEL, Shell, WIDGET_LABEL};

const SETTLE_MS: u64 = 1500;
const PAGE_REPORT: &str = "({ url: location.href, bridge: Object.keys(window.soguemShell ?? {}), frozen: Object.isFrozen(window.soguemShell) })";

pub fn report_and_quit(app: &AppHandle) {
    let owner = app.clone();
    tauri::async_runtime::spawn(async move {
        sleep(Duration::from_millis(SETTLE_MS)).await;
        let reporter = owner.clone();
        if let Err(error) = owner.run_on_main_thread(move || report(&reporter)) {
            jskit::console_error!("{error}");
        }
    });
}

fn report(app: &AppHandle) {
    let Some(main) = app.get_webview_window(MAIN_LABEL) else { return quit() };
    let shell = app.state::<Shell>();
    let windows = json!({
        "dataFolder": shell.launch.data_folder,
        "home": shell.launch.server.home,
        "ui": shell.launch.ui.folder,
        "main": describe(&main),
        "widget": app.get_webview_window(WIDGET_LABEL).as_ref().map(describe),
    });
    let finished = app.clone();
    let asked = main.eval_with_callback(PAGE_REPORT, move |page| {
        let mut windows = windows.clone();
        windows["page"] = jskit::json::parse(&page).unwrap_or(Value::Null);
        jskit::console_log!("{}", jskit::json::pretty(&windows));
        if let Err(error) = finished.run_on_main_thread(quit) {
            jskit::console_error!("{error}");
        }
    });
    if let Err(error) = asked {
        jskit::console_error!("{error}");
        quit();
    }
}

fn quit() {
    if let Some(mtm) = MainThreadMarker::new() {
        application(mtm).terminate(None);
    }
}

fn rectangle(rect: NSRect) -> Value {
    json!([rect.origin.x, rect.origin.y, rect.size.width, rect.size.height])
}

fn describe(window: &WebviewWindow) -> Value {
    let Some(native) = native_window(window) else { return Value::Null };
    let object: &AnyObject = &native;
    let delegate = |selector_owner: &AnyObject| selector_owner.class().name().to_string_lossy().into_owned();
    let content = native.contentView();
    json!({
        "label": window.label(),
        "class": delegate(object),
        "frame": rectangle(native.frame()),
        "content": content.map(|content| rectangle(content.frame())),
        "minSize": [native.contentMinSize().width, native.contentMinSize().height],
        "styleMask": native.styleMask().0,
        "nonactivating": native.styleMask().contains(NSWindowStyleMask::NonactivatingPanel),
        "level": native.level(),
        "collectionBehavior": native.collectionBehavior().0,
        "opaque": native.isOpaque(),
        "shadow": native.hasShadow(),
        "visible": native.isVisible(),
        "canBecomeKey": native.canBecomeKeyWindow(),
        "canBecomeMain": native.canBecomeMainWindow(),
        "titleHidden": native.titleVisibility().0 == 1,
        "trafficLights": traffic_lights(&native),
    })
}

fn traffic_lights(window: &NSWindow) -> Vec<Value> {
    let height = window.frame().size.height;
    [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton]
        .into_iter()
        .filter_map(|button| window.standardWindowButton(button))
        .map(|button| {
            let frame: NSRect = unsafe { msg_send![&*button, convertRect: button.bounds(), toView: std::ptr::null::<AnyObject>()] };
            json!({ "left": frame.origin.x, "top": height - frame.origin.y - frame.size.height, "width": frame.size.width, "height": frame.size.height })
        })
        .collect()
}
