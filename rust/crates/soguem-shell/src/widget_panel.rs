use std::sync::atomic::Ordering;

use objc2::runtime::AnyObject;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSFloatingWindowLevel, NSPanel, NSScreen, NSWindow, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use shared_protocol::{WIDGET_METRICS, WIDGET_ROUTE};
use tauri::utils::config::BackgroundThrottlingPolicy;
use tauri::{AppHandle, Manager, WebviewWindow};

use crate::native::native_window;
use crate::page_window::{PageWindow, build_page_window};
use crate::shell::{Shell, WIDGET_LABEL};

define_class!(
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "SoguemWidgetPanel"]
    struct WidgetPanel;

    impl WidgetPanel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            true
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }
    }
);

pub fn widget_frame(area: NSRect) -> NSRect {
    let metrics = &WIDGET_METRICS;
    let size = NSSize::new((metrics.width + metrics.inset * 2) as f64, (metrics.height + metrics.inset * 2) as f64);
    let margin = (metrics.edge - metrics.inset) as f64;
    NSRect::new(NSPoint::new(area.origin.x + area.size.width - size.width - margin, area.origin.y + margin), size)
}

pub fn open_widget(app: &AppHandle) -> tauri::Result<WebviewWindow> {
    let mtm = MainThreadMarker::new().ok_or(tauri::Error::FailedToReceiveMessage)?;
    let page = PageWindow { label: WIDGET_LABEL, crash_label: "미팅 위젯", route: Some(WIDGET_ROUTE) };
    let window = build_page_window(
        app,
        page,
        |builder| {
            builder
                .title("")
                .decorations(false)
                .transparent(true)
                .shadow(false)
                .resizable(false)
                .minimizable(false)
                .maximizable(false)
                .focused(false)
                .skip_taskbar(true)
                .accept_first_mouse(true)
                .background_throttling(BackgroundThrottlingPolicy::Disabled)
        },
        |_| {},
    )?;
    if let Some(native) = native_window(&window) {
        become_panel(&native);
        float_everywhere(&native);
        if let Some(screen) = NSScreen::screens(mtm).firstObject() {
            native.setFrame_display(widget_frame(screen.visibleFrame()), false);
        }
    }
    show_widget(app, app.state::<Shell>().widget_wanted.load(Ordering::Relaxed));
    Ok(window)
}

fn become_panel(window: &NSWindow) {
    if NSPanel::class().instance_size() != NSWindow::class().instance_size() {
        jskit::console_error!("위젯 창을 패널로 바꾸지 못했습니다");
        return;
    }
    let object: &AnyObject = window;
    unsafe { AnyObject::set_class(object, WidgetPanel::class()) };
    window.setStyleMask(window.styleMask() | NSWindowStyleMask::NonactivatingPanel);
    if object.class().responds_to(sel!(_setPreventsActivation:)) {
        let _: () = unsafe { msg_send![object, _setPreventsActivation: true] };
    }
    if let Some(panel) = window.downcast_ref::<NSPanel>() {
        panel.setBecomesKeyOnlyIfNeeded(false);
        panel.setFloatingPanel(true);
    }
}

fn float_everywhere(window: &NSWindow) {
    window.setLevel(NSFloatingWindowLevel);
    window.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary);
    window.setHidesOnDeactivate(false);
    window.setHasShadow(false);
    window.setAnimationBehavior(NSWindowAnimationBehavior::None);
}

pub fn show_widget(app: &AppHandle, visible: bool) {
    app.state::<Shell>().widget_wanted.store(visible, Ordering::Relaxed);
    let Some(native) = app.get_webview_window(WIDGET_LABEL).as_ref().and_then(native_window) else { return };
    if visible {
        native.orderFrontRegardless();
    } else {
        native.orderOut(None);
    }
}
