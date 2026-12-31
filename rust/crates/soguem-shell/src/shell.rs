use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

use serde::Serialize;
use tauri::{AppHandle, Manager, WebviewWindow};

use crate::capture::CaptureOptions;
use crate::core_link::CoreLink;
use crate::launch::ShellLaunch;
use crate::notifications::Notifications;
use crate::page_rules::event_script;
use crate::quit::Quit;
use crate::zoom::Zoom;

pub const MAIN_LABEL: &str = "main";
pub const WIDGET_LABEL: &str = "widget";
pub const WINDOW_TITLE: &str = "soguem";

pub struct Shell {
    pub launch: ShellLaunch,
    pub capture: Option<CaptureOptions>,
    pub captured: AtomicBool,
    pub self_test: bool,
    pub core: OnceLock<CoreLink>,
    pub notifications: Notifications,
    pub quit: Quit,
    pub widget_wanted: AtomicBool,
    pub zoom: Zoom,
}

impl Shell {
    pub fn new(launch: ShellLaunch, capture: Option<CaptureOptions>, self_test: bool) -> Self {
        Shell {
            zoom: Zoom::load(&launch.data_folder),
            launch,
            capture,
            captured: AtomicBool::new(false),
            self_test,
            core: OnceLock::new(),
            notifications: Notifications::default(),
            quit: Quit::default(),
            widget_wanted: AtomicBool::new(false),
        }
    }
}

pub fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(MAIN_LABEL)
}

pub fn send_to_page(app: &AppHandle, label: &str, channel: &str, value: &impl Serialize) {
    if let Some(window) = app.get_webview_window(label) {
        run_script(&window, event_script(channel, value));
    }
}

pub fn run_script(window: &WebviewWindow, script: String) {
    if let Err(error) = window.eval(script) {
        jskit::console_error!("{error}");
    }
}
