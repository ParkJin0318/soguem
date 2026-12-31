use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use block2::RcBlock;
use jskit::{Result, err, num};
use objc2::runtime::AnyObject;
use objc2::{msg_send, sel};
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_foundation::{NSDictionary, NSError, NSString};
use objc2_web_kit::WKWebView;
use tauri::{AppHandle, Manager, WebviewWindow};
use tokio::time::sleep;

use crate::native::native_window;
use crate::page_rules::hash_script;
use crate::quit::request_quit;
use crate::shell::{MAIN_LABEL, Shell, run_script};

const CAPTURE_DELAY_MS: f64 = 2500.0;
const SCRIPT_DELAY_MS: u64 = 2500;
const RESULT_TYPE_UNSUPPORTED: isize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct CaptureOptions {
    pub path: PathBuf,
    pub hash: Option<String>,
    pub script: Option<PathBuf>,
    pub script_delay_ms: u64,
    pub delay_ms: u64,
}

impl CaptureOptions {
    pub fn from_environment() -> Option<Self> {
        Self::from_variables(|name| env::var(name).ok())
    }

    pub fn from_variables(variable: impl Fn(&str) -> Option<String>) -> Option<Self> {
        let given = |name: &str| variable(name).filter(|value| !value.is_empty());
        let delay = variable("SOGUEM_CAPTURE_DELAY").map_or(CAPTURE_DELAY_MS, |delay| num::parse(&delay));
        Some(CaptureOptions {
            path: PathBuf::from(given("SOGUEM_CAPTURE")?),
            hash: given("SOGUEM_CAPTURE_HASH"),
            script: given("SOGUEM_CAPTURE_SCRIPT").map(PathBuf::from),
            script_delay_ms: SCRIPT_DELAY_MS,
            delay_ms: delay as u64,
        })
    }
}

pub fn capture_once(window: &WebviewWindow) {
    let app = window.app_handle();
    let shell = app.state::<Shell>();
    let Some(options) = shell.capture.clone() else { return };
    if shell.captured.swap(true, Ordering::Relaxed) {
        return;
    }
    if let Some(hash) = &options.hash {
        run_script(window, hash_script(hash));
    }
    if let Some(script) = options.script {
        let owner = app.clone();
        tauri::async_runtime::spawn(async move {
            sleep(Duration::from_millis(options.script_delay_ms)).await;
            match fs::read_to_string(&script) {
                Ok(text) => on_page(&owner, move |webview| run_logged(webview, &text)),
                Err(error) => jskit::console_error!("{}: {error}", script.display()),
            }
        });
    }
    let owner = app.clone();
    tauri::async_runtime::spawn(async move {
        sleep(Duration::from_millis(options.delay_ms)).await;
        let finished = owner.clone();
        on_page(&owner, move |webview| snapshot(webview, finished, options.path));
    });
}

fn on_page(app: &AppHandle, work: impl FnOnce(&WKWebView) + Send + 'static) {
    let Some(window) = app.get_webview_window(MAIN_LABEL) else { return };
    let started = window.with_webview(move |platform| work(unsafe { &*platform.inner().cast::<WKWebView>() }));
    if let Err(error) = started {
        jskit::console_error!("{error}");
    }
}

fn run_logged(webview: &WKWebView, script: &str) {
    let finished = RcBlock::new(|_value: *mut AnyObject, error: *mut NSError| {
        if let Some(error) = unsafe { error.as_ref() }
            && error.code() != RESULT_TYPE_UNSUPPORTED
        {
            let message = error.userInfo().objectForKey(&NSString::from_str("WKJavaScriptExceptionMessage"));
            match message.and_then(|message| message.downcast::<NSString>().ok()) {
                Some(message) => jskit::console_error!("{message}"),
                None => jskit::console_error!("{}", error.localizedDescription()),
            }
        }
    });
    unsafe { webview.evaluateJavaScript_completionHandler(&NSString::from_str(script), Some(&finished)) };
}

fn snapshot(webview: &WKWebView, app: AppHandle, path: PathBuf) {
    let finished = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
        let written = match unsafe { (image.as_ref(), error.as_ref()) } {
            (Some(image), _) => write_png(image, &path),
            (None, Some(error)) => Err(err!("{}", error.localizedDescription())),
            (None, None) => Err(err!("화면을 찍지 못했습니다")),
        };
        if let Err(error) = written {
            jskit::console_error!("{}", error.message());
        }
        request_quit(&app, false);
    });
    unsafe { webview.takeSnapshotWithConfiguration_completionHandler(None, &finished) };
}

fn write_png(image: &NSImage, path: &Path) -> Result<()> {
    let bitmap = image.TIFFRepresentation().and_then(|data| NSBitmapImageRep::imageRepWithData(&data)).ok_or_else(|| err!("화면을 찍지 못했습니다"))?;
    let png = unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) };
    let png = png.ok_or_else(|| err!("화면을 찍지 못했습니다"))?;
    fs::write(path, png.to_vec())?;
    Ok(())
}

pub fn draw_unseen(window: &WebviewWindow) {
    let Some(native) = native_window(window) else { return };
    native.setAlphaValue(0.0);
    native.setIgnoresMouseEvents(true);
    let started = window.with_webview(|platform| {
        let webview = unsafe { &*platform.inner().cast::<AnyObject>() };
        if webview.class().responds_to(sel!(_setWindowOcclusionDetectionEnabled:)) {
            let _: () = unsafe { msg_send![webview, _setWindowOcclusionDetectionEnabled: false] };
        }
    });
    if let Err(error) = started {
        jskit::console_error!("{error}");
    }
    native.orderFrontRegardless();
}
