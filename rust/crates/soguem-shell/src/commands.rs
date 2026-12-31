use objc2::MainThreadMarker;
use objc2_app_kit::{NSAppearance, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSEvent};
use objc2_foundation::{NSString, NSUserDefaults, ns_string};
use shared_protocol::DaemonEndpoint;
use tauri::{AppHandle, State, WebviewWindow};

use crate::files::{self, Choice};
use crate::main_window::show_main_window;
use crate::native::{application, native_window};
use crate::notifications::{self, NotificationPayload};
use crate::page_rules::hash_script;
use crate::quit::request_quit;
use crate::shell::{Shell, run_script};
use crate::widget_panel::show_widget;

const LEFT_BUTTON: usize = 1;

#[tauri::command]
pub async fn open_path(app: AppHandle, path: String) -> String {
    files::open_path(&app, path).await
}

#[tauri::command]
pub fn reveal_path(path: String) {
    files::reveal_path(&path);
}

#[tauri::command]
pub async fn choose_directory(app: AppHandle, initial: Option<String>) -> Option<String> {
    files::choose(&app, Choice::Directory, initial).await
}

#[tauri::command]
pub async fn choose_file(app: AppHandle, initial: Option<String>) -> Option<String> {
    files::choose(&app, Choice::File, initial).await
}

#[tauri::command]
pub fn widget_visible(app: AppHandle, visible: bool) {
    show_widget(&app, visible);
}

#[tauri::command]
pub async fn core_endpoint(shell: State<'_, Shell>) -> Result<DaemonEndpoint, String> {
    let core = shell.core.get().ok_or("서버 연결이 없습니다")?;
    core.endpoint().await.map_err(|error| error.message())
}

#[tauri::command]
pub fn notify(app: AppHandle, payload: NotificationPayload) {
    notifications::notify(&app, &payload);
}

#[tauri::command]
pub fn notify_close(app: AppHandle, group: String) {
    notifications::close_notifications(&app, &group);
}

#[tauri::command]
pub fn open_section(app: AppHandle, hash: String) {
    if let Some(window) = show_main_window(&app) {
        run_script(&window, hash_script(&hash));
    }
}

#[tauri::command]
pub fn dock_badge(text: String) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let label = NSString::from_str(&text);
    application(mtm).dockTile().setBadgeLabel(if text.is_empty() { None } else { Some(&label) });
}

#[tauri::command]
pub fn theme_mode(mode: String) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let appearance = match mode.as_str() {
        "system" => None,
        "light" => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameAqua }),
        "dark" => NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }),
        _ => return,
    };
    application(mtm).setAppearance(appearance.as_deref());
}

#[tauri::command]
pub fn quit_app(app: AppHandle) {
    request_quit(&app, true);
}

#[tauri::command]
pub fn drag_window(window: WebviewWindow) -> Result<(), String> {
    if NSEvent::pressedMouseButtons() & LEFT_BUTTON == 0 {
        return Ok(());
    }
    window.start_dragging().map_err(|error| error.to_string())
}

#[tauri::command]
pub fn title_bar_double_click(window: WebviewWindow) {
    let Some(native) = native_window(&window) else { return };
    let action = NSUserDefaults::standardUserDefaults().stringForKey(ns_string!("AppleActionOnDoubleClick"));
    match action.map(|action| action.to_string()).as_deref() {
        Some("Minimize") => native.performMiniaturize(None),
        Some("None") => {}
        _ => native.performZoom(None),
    }
}
