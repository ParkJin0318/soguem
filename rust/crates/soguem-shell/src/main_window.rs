use std::sync::atomic::Ordering;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBackingStoreType, NSWindow, NSWindowButton, NSWindowStyleMask};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize};
use shared_protocol::SHELL_CHANNELS;
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::window::Color;
use tauri::{AppHandle, LogicalPosition, Manager, TitleBarStyle, WebviewWindow, WindowEvent};

use crate::capture::{capture_once, draw_unseen};
use crate::native::{application, native_window};
use crate::page_window::{PageWindow, build_page_window};
use crate::quit::request_quit;
use crate::shell::{MAIN_LABEL, Shell, WINDOW_TITLE, main_window, send_to_page};
use crate::webview_hooks::show_window_colour;

pub const WIDTH: f64 = 1280.0;
pub const HEIGHT: f64 = 820.0;
pub const MIN_WIDTH: f64 = 960.0;
pub const MIN_HEIGHT: f64 = 600.0;
pub const TRAFFIC_LIGHTS: f64 = 16.0;

const DARK: Color = Color(0x1b, 0x1b, 0x1b, 0xff);
const LIGHT: Color = Color(0xf1, 0xf1, 0xf1, 0xff);

fn uses_dark_colours(mtm: MainThreadMarker) -> bool {
    let (dark, light) = unsafe { (NSAppearanceNameDarkAqua, NSAppearanceNameAqua) };
    let best = application(mtm).effectiveAppearance().bestMatchFromAppearancesWithNames(&NSArray::from_slice(&[dark, light]));
    best.is_some_and(|name| &*name == dark)
}

fn button_offset(mtm: MainThreadMarker) -> f64 {
    let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(MIN_WIDTH, MIN_HEIGHT));
    let mask = NSWindowStyleMask::Titled
        | NSWindowStyleMask::Closable
        | NSWindowStyleMask::Miniaturizable
        | NSWindowStyleMask::Resizable
        | NSWindowStyleMask::FullSizeContentView;
    let window: Retained<NSWindow> =
        unsafe { NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, mask, NSBackingStoreType::Buffered, true) };
    unsafe { window.setReleasedWhenClosed(false) };
    window.standardWindowButton(NSWindowButton::CloseButton).map_or(0.0, |button| button.frame().origin.y)
}

pub fn create_main_window(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let mtm = MainThreadMarker::new().ok_or(tauri::Error::FailedToReceiveMessage)?;
    let shell = app.state::<Shell>();
    let throttling = if shell.capture.is_some() { BackgroundThrottlingPolicy::Disabled } else { BackgroundThrottlingPolicy::Throttle };
    let page = PageWindow { label: MAIN_LABEL, crash_label: "메인 창", route: None };
    let window = build_page_window(
        app,
        page,
        |builder| {
            builder
                .title(WINDOW_TITLE)
                .inner_size(WIDTH, HEIGHT)
                .min_inner_size(MIN_WIDTH, MIN_HEIGHT)
                .center()
                .title_bar_style(TitleBarStyle::Overlay)
                .hidden_title(true)
                .traffic_light_position(LogicalPosition::new(TRAFFIC_LIGHTS, TRAFFIC_LIGHTS + button_offset(mtm)))
                .background_color(if uses_dark_colours(mtm) { DARK } else { LIGHT })
                .background_throttling(throttling)
        },
        |window| {
            tell_front(window.app_handle(), window.is_focused().unwrap_or(false));
            capture_once(window);
        },
    )?;
    show_window_colour(&window)?;
    window.set_zoom(shell.zoom.factor())?;
    let owner = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Focused(front) => tell_front(&owner, *front),
        WindowEvent::Destroyed if !owner.state::<Shell>().widget_wanted.load(Ordering::Relaxed) => request_quit(&owner, false),
        _ => {}
    });
    if shell.capture.is_some() {
        draw_unseen(&window);
    } else if !shell.self_test {
        bring_forward(&window);
    }
    Ok(window)
}

fn tell_front(app: &AppHandle, front: bool) {
    send_to_page(app, MAIN_LABEL, SHELL_CHANNELS.window_front, &front);
}

pub fn bring_forward(window: &WebviewWindow) {
    let Some(native) = native_window(window) else { return };
    if native.isMiniaturized() {
        native.deminiaturize(None);
    }
    native.makeKeyAndOrderFront(None);
    #[allow(deprecated)]
    application(native.mtm()).activateIgnoringOtherApps(true);
}

pub fn show_main_window(app: &AppHandle) -> Option<WebviewWindow> {
    let window = match main_window(app) {
        Some(window) => window,
        None => match create_main_window(app) {
            Ok(window) => window,
            Err(error) => {
                jskit::console_error!("{error}");
                return None;
            }
        },
    };
    bring_forward(&window);
    Some(window)
}
