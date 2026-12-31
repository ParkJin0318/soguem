use std::ptr::NonNull;

use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSApplication, NSWindow};
use tauri::{AppHandle, WebviewWindow};
use tokio::sync::oneshot;

pub fn native_window(window: &WebviewWindow) -> Option<Retained<NSWindow>> {
    MainThreadMarker::new()?;
    let pointer = NonNull::new(window.ns_window().ok()?.cast::<NSWindow>())?;
    unsafe { Retained::retain(pointer.as_ptr()) }
}

pub fn application(mtm: MainThreadMarker) -> Retained<NSApplication> {
    NSApplication::sharedApplication(mtm)
}

pub async fn on_main_thread<T: Send + 'static>(app: &AppHandle, work: impl FnOnce(MainThreadMarker, oneshot::Sender<T>) + Send + 'static) -> Option<T> {
    let (reply, answer) = oneshot::channel();
    let started = app.run_on_main_thread(move || {
        if let Some(mtm) = MainThreadMarker::new() {
            work(mtm, reply);
        }
    });
    if let Err(error) = started {
        jskit::console_error!("{error}");
        return None;
    }
    answer.await.ok()
}
